//! The connection to editors: a named pipe with a new, random name each time the app starts. The
//! extension finds the name in the app's data folder, where other users can't look.

use std::fs;
use std::io::{self, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::Duration;

use serde::Serialize;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_CONNECTED,
    ERROR_PIPE_NOT_CONNECTED, HANDLE, WAIT_TIMEOUT, WIN32_ERROR,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows::Win32::System::IO::{
    CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
};
use windows::Win32::System::Threading::{
    CreateEventW, INFINITE, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::core::{Error, HSTRING, PWSTR, Result};

use super::security::{OnlyMe, create_private};
use super::to_io;

const PREFIX: &str = r"\\.\pipe\com.bhagaskuro.envmanager.";
const BUFFER: u32 = 64 * 1024;

/// What the extension needs to know. `findApp` in `extension/src/app.ts` reads it.
#[derive(Serialize)]
struct Address<'a> {
    pipe: &'a str,
    app: PathBuf,
}

/// Waits for editors.
pub struct Listener {
    name: String,
    rules: OnlyMe,
    /// The end that the next editor connects to.
    waiting: Option<OwnedHandle>,
}

impl Listener {
    pub fn bind(data_dir: &Path) -> io::Result<Self> {
        let listener = Listener::start()?;
        let address = Address {
            pipe: &listener.name,
            app: std::env::current_exe()?,
        };
        // In one step, so an editor never reads half of it.
        let path = data_dir.join("editor.json");
        let unfinished = data_dir.join("editor.json.new");
        create_private(&unfinished, true)?.write_all(&serde_json::to_vec(&address)?)?;
        fs::rename(&unfinished, &path)?;
        Ok(listener)
    }

    fn start() -> io::Result<Self> {
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).map_err(io::Error::other)?;
        let random: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let mut listener = Listener {
            name: format!("{PREFIX}{random}"),
            rules: OnlyMe::new().map_err(to_io)?,
            waiting: None,
        };
        listener.waiting = Some(listener.open(true).map_err(to_io)?);
        Ok(listener)
    }

    pub fn accept(&mut self) -> io::Result<Stream> {
        let waiting = match self.waiting.take() {
            Some(waiting) => waiting,
            None => self.open(false).map_err(to_io)?,
        };
        let stream = Stream::new(waiting);
        let connected = stream.0.run(INFINITE, |pipe, state| {
            // SAFETY: `run` keeps `state` alive until this is done.
            unsafe { ConnectNamedPipe(pipe, Some(state)) }
        });
        // The next editor may already be at the door.
        self.waiting = self.open(false).ok();
        // An editor that was faster than this, and one that has already left again.
        let is_early = |e: &Error| {
            [ERROR_PIPE_CONNECTED, ERROR_NO_DATA]
                .map(|early| early.to_hresult())
                .contains(&e.code())
        };
        match connected {
            Err(e) if !is_early(&e) => Err(to_io(e)),
            _ => Ok(stream),
        }
    }

    fn open(&self, is_first: bool) -> Result<OwnedHandle> {
        let mut mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
        if is_first {
            // Fails when another program already has a pipe with this name.
            mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
        }
        let rules = self.rules.attributes();
        unsafe {
            let pipe = CreateNamedPipeW(
                &HSTRING::from(&self.name),
                mode,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                BUFFER,
                BUFFER,
                0,
                Some(&rules),
            );
            if pipe.is_invalid() {
                return Err(Error::from_thread());
            }
            Ok(OwnedHandle::from_raw_handle(pipe.0))
        }
    }
}

/// One connection to an editor window. Copies share the connection and its time limits.
#[derive(Clone)]
pub struct Stream(Arc<Pipe>);

/// A plain pipe lets nobody write while someone waits to read, so this one works in the background
/// of the system (“overlapped”). That is also what makes time limits possible.
struct Pipe {
    handle: OwnedHandle,
    read_limit: AtomicU32,
    write_limit: AtomicU32,
}

struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Pipe {
    /// Starts something and waits until it is done. Returns the number of bytes.
    fn run(
        &self,
        limit: u32,
        start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> Result<()>,
    ) -> Result<usize> {
        let pipe = HANDLE(self.handle.as_raw_handle());
        let done = Event(unsafe { CreateEventW(None, true, false, None)? });
        let mut state = OVERLAPPED {
            hEvent: done.0,
            ..Default::default()
        };
        if let Err(e) = start(pipe, &mut state)
            && e.code() != ERROR_IO_PENDING.to_hresult()
        {
            return Err(e);
        }
        let mut bytes = 0;
        // SAFETY: the system writes to `state` and to the caller's buffer until this is done or
        // cancelled, and every way out of here waits for that.
        unsafe {
            match GetOverlappedResultEx(pipe, &state, &mut bytes, limit, false) {
                Err(e) if e.code() == WIN32_ERROR(WAIT_TIMEOUT.0).to_hresult() => {
                    let _ = CancelIoEx(pipe, Some(&state));
                    // It may still have finished just in time.
                    GetOverlappedResult(pipe, &state, &mut bytes, true).map_err(|_| e)?;
                }
                result => result?,
            }
        }
        Ok(bytes as usize)
    }
}

impl Stream {
    fn new(handle: OwnedHandle) -> Self {
        Stream(Arc::new(Pipe {
            handle,
            read_limit: AtomicU32::new(INFINITE),
            write_limit: AtomicU32::new(INFINITE),
        }))
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(self.clone())
    }

    pub fn set_read_timeout(&self, limit: Option<Duration>) -> io::Result<()> {
        self.0.read_limit.store(milliseconds(limit), SeqCst);
        Ok(())
    }

    pub fn set_write_timeout(&self, limit: Option<Duration>) -> io::Result<()> {
        self.0.write_limit.store(milliseconds(limit), SeqCst);
        Ok(())
    }

    /// The program at the other end, as the system knows it.
    pub fn program(&self) -> Option<PathBuf> {
        let mut id = 0;
        let mut path = [0u16; 32 * 1024];
        let mut length = path.len() as u32;
        unsafe {
            GetNamedPipeClientProcessId(HANDLE(self.0.handle.as_raw_handle()), &mut id).ok()?;
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
            let text = PWSTR(path.as_mut_ptr());
            let found = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, text, &mut length);
            let _ = CloseHandle(process);
            found.ok()?;
        }
        let path = String::from_utf16(&path[..length as usize]).ok()?;
        dunce::canonicalize(path).ok()
    }

    /// Both ends of a new connection, the editor's first.
    #[cfg(test)]
    pub fn pair() -> io::Result<(Stream, Stream)> {
        use std::os::windows::fs::OpenOptionsExt;
        let mut listener = Listener::start()?;
        let editor = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(FILE_FLAG_OVERLAPPED.0)
            .open(&listener.name)?;
        Ok((Stream::new(editor.into()), listener.accept()?))
    }
}

fn milliseconds(limit: Option<Duration>) -> u32 {
    limit.map_or(INFINITE, |limit| limit.as_millis() as u32)
}

impl Read for &Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let limit = self.0.read_limit.load(SeqCst);
        let result = self.0.run(limit, |pipe, state| {
            // SAFETY: `run` waits until the system is done with both.
            unsafe { ReadFile(pipe, Some(buffer), None, Some(state)) }
        });
        let is_end = |e: &Error| {
            [ERROR_BROKEN_PIPE, ERROR_PIPE_NOT_CONNECTED]
                .map(|end| end.to_hresult())
                .contains(&e.code())
        };
        match result {
            Err(e) if is_end(&e) => Ok(0),
            result => result.map_err(to_io),
        }
    }
}

impl Write for &Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let limit = self.0.write_limit.load(SeqCst);
        let result = self.0.run(limit, |pipe, state| {
            // SAFETY: `run` waits until the system is done with both.
            unsafe { WriteFile(pipe, Some(bytes), None, Some(state)) }
        });
        result.map_err(to_io)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        (&*self).read(buffer)
    }
}

impl Write for Stream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        (&*self).write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Instant;

    #[test]
    fn writes_while_someone_waits_to_read() {
        let (mut editor, ours) = Stream::pair().unwrap();
        let mut reading = ours.try_clone().unwrap();
        let reader = thread::spawn(move || {
            let mut bytes = [0; 5];
            reading.read_exact(&mut bytes).map(|()| bytes)
        });
        // Long enough for the other thread to be waiting.
        thread::sleep(Duration::from_millis(200));
        (&ours).write_all(b"offer").unwrap();
        let mut bytes = [0; 5];
        editor.read_exact(&mut bytes).unwrap();
        assert_eq!(&bytes, b"offer");
        editor.write_all(b"hello").unwrap();
        assert_eq!(&reader.join().unwrap().unwrap(), b"hello");

        drop(editor);
        assert_eq!((&ours).read(&mut bytes).unwrap(), 0);
        assert!((&ours).write_all(b"gone").is_err());
    }

    #[test]
    fn gives_up_when_the_other_side_does_nothing() {
        let (_editor, ours) = Stream::pair().unwrap();
        ours.set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        ours.set_write_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let started = Instant::now();
        assert!((&ours).read(&mut [0; 1]).is_err());
        assert!((&ours).write_all(&vec![0; 4 * BUFFER as usize]).is_err());
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn tells_the_extension_where_to_connect() {
        let dir = tempfile::tempdir().unwrap();
        let mut listener = Listener::bind(dir.path()).unwrap();
        let text = fs::read(dir.path().join("editor.json")).unwrap();
        let address: serde_json::Value = serde_json::from_slice(&text).unwrap();
        let pipe = address["pipe"].as_str().unwrap().to_string();
        assert!(Path::new(address["app"].as_str().unwrap()).is_file());
        for _ in 0..3 {
            let pipe = pipe.clone();
            let editor = thread::spawn(move || {
                let mut end = fs::OpenOptions::new().write(true).open(pipe).unwrap();
                end.write_all(b"hi").unwrap();
            });
            let mut text = String::new();
            listener
                .accept()
                .unwrap()
                .read_to_string(&mut text)
                .unwrap();
            assert_eq!(text, "hi");
            editor.join().unwrap();
        }
        // Another start gets another name.
        let again = Listener::bind(dir.path()).unwrap();
        assert_ne!(again.name, pipe);
    }
}
