//! A clipboard for secrets, which Windows keeps out of its history and other computers.

use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::core::{HSTRING, Result as WinResult, w};

use crate::error::{Error, Result};
use crate::system::{CopyId, is_test};

const TEXT: u32 = 13;
/// Other programs can hold the clipboard for a moment.
const TRIES: usize = 25;
const PAUSE: Duration = Duration::from_millis(20);

/// The last copy.
static OURS: Mutex<Option<CopyId>> = Mutex::new(None);
/// Stands in for the real clipboard during tests.
static TEST_CLIPBOARD: Mutex<Option<String>> = Mutex::new(None);

/// Copies a secret, and asks clipboard managers not to keep it. Returns the copy's number, to clear
/// it with later.
pub fn copy_secret(value: &str) -> Result<CopyId> {
    let mut ours = OURS.lock().unwrap_or_else(|e| e.into_inner());
    let mut id = [0; size_of::<CopyId>()];
    getrandom::fill(&mut id).map_err(|_| Error::Random)?;
    let id = CopyId::from_ne_bytes(id);
    if is_test() {
        *TEST_CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner()) = Some(value.into());
    } else {
        write_secret(value, id).map_err(|_| Error::Clipboard)?;
    }
    *ours = Some(id);
    Ok(id)
}

/// Clears one copy, or the last one with `None`, unless something else was copied since.
pub fn clear_copied_secret(copy: Option<CopyId>) {
    let mut ours = OURS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(id) = *ours
        && copy.is_none_or(|copy| copy == id)
    {
        if is_test() {
            *TEST_CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner()) = None;
        } else {
            let _ = clear_if_unchanged(id);
        }
        *ours = None;
    }
}

/// The clipboard, held by this app until it is dropped. Nothing can change in between.
struct Clipboard(windows::Win32::Foundation::HWND);

impl Clipboard {
    fn open() -> WinResult<Self> {
        // The clipboard wants to belong to a window. This one is never seen.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )?
        };
        let mut opened = unsafe { OpenClipboard(Some(window)) };
        for _ in 1..TRIES {
            if opened.is_ok() {
                break;
            }
            thread::sleep(PAUSE);
            opened = unsafe { OpenClipboard(Some(window)) };
        }
        if let Err(e) = opened {
            let _ = unsafe { DestroyWindow(window) };
            return Err(e);
        }
        Ok(Clipboard(window))
    }

    fn put(&self, format: u32, bytes: &[u8]) -> WinResult<()> {
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            let place = GlobalLock(memory).cast::<u8>();
            if place.is_null() {
                let _ = GlobalFree(Some(memory));
                return Err(windows::core::Error::from_thread());
            }
            place.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            // Reports an error for “no longer locked”, which is the point.
            let _ = GlobalUnlock(memory);
            // From here on the memory belongs to the clipboard, unless it refuses.
            if let Err(e) = SetClipboardData(format, Some(HANDLE(memory.0))) {
                let _ = GlobalFree(Some(memory));
                return Err(e);
            }
        }
        Ok(())
    }

    fn get(&self, format: u32) -> Option<Vec<u8>> {
        unsafe {
            let memory = HGLOBAL(GetClipboardData(format).ok()?.0);
            let place = GlobalLock(memory).cast::<u8>();
            if place.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(place, GlobalSize(memory)).to_vec();
            let _ = GlobalUnlock(memory);
            Some(bytes)
        }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
            let _ = DestroyWindow(self.0);
        }
    }
}

fn format(name: &str) -> u32 {
    unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) }
}

/// A mark next to the text, that goes away with it. It says which of our copies this is.
fn mark() -> u32 {
    format("com.bhagaskuro.envmanager.copy")
}

fn write_secret(value: &str, id: CopyId) -> WinResult<()> {
    let text: Vec<u8> = value
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_ne_bytes)
        .collect();
    let text = zeroize::Zeroizing::new(text);
    let clipboard = Clipboard::open()?;
    unsafe { EmptyClipboard()? };
    let no = 0u32.to_ne_bytes();
    clipboard.put(mark(), &id.to_ne_bytes())?;
    clipboard.put(format("ExcludeClipboardContentFromMonitorProcessing"), &no)?;
    clipboard.put(format("CanIncludeInClipboardHistory"), &no)?;
    clipboard.put(format("CanUploadToCloudClipboard"), &no)?;
    clipboard.put(TEXT, &text)
}

fn clear_if_unchanged(id: CopyId) -> WinResult<()> {
    let clipboard = Clipboard::open()?;
    // The system may give more memory than was asked for.
    let is_ours = clipboard
        .get(mark())
        .is_some_and(|found| found.starts_with(&id.to_ne_bytes()));
    match is_ours {
        true => unsafe { EmptyClipboard() },
        false => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text() -> Option<String> {
        let bytes = Clipboard::open().unwrap().get(TEXT)?;
        let units = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_ne_bytes(*pair));
        let units: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
        Some(String::from_utf16(&units).unwrap())
    }

    /// `cargo test clipboard -- --ignored`
    #[test]
    #[ignore = "replaces what is on your clipboard"]
    fn clears_a_secret_but_never_someone_elses_copy() {
        write_secret("s3cret ☕", 1).unwrap();
        assert_eq!(text().as_deref(), Some("s3cret ☕"));
        clear_if_unchanged(2).unwrap();
        assert_eq!(text().as_deref(), Some("s3cret ☕"));
        clear_if_unchanged(1).unwrap();
        assert_eq!(text(), None);

        write_secret("s3cret", 3).unwrap();
        let mine: Vec<u8> = "mine\0".encode_utf16().flat_map(u16::to_ne_bytes).collect();
        let other = Clipboard::open().unwrap();
        unsafe { EmptyClipboard().unwrap() };
        other.put(TEXT, &mine).unwrap();
        drop(other);
        clear_if_unchanged(3).unwrap();
        assert_eq!(text().as_deref(), Some("mine"));
    }
}
