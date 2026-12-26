//! Talks to the editor extension over a socket that only the user can open.
//!
//! Paths, file names and counts go through it. Values never do: the app itself reads and writes
//! the env files.

use std::fs::{self, Permissions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::commands::{Vault, project_name, restore_for_outside};
use crate::editors::{Access, Token};
use crate::error::Result;
use crate::mac;
use crate::notifications;
use crate::restore::Offer;

const MAX_LINE: u64 = 64 * 1024;
/// After a clone, how long an editor gets to open the folder before a notification does the job.
const TIME_TO_OPEN: Duration = Duration::from_secs(15);
/// For the first message to arrive, and for a window to take ours.
const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Request {
    /// Always comes first.
    Hello {
        token: Token,
    },
    /// All folders that are open in the editor window.
    Folders {
        folders: Vec<PathBuf>,
    },
    Restore {
        folder: PathBuf,
    },
}

#[derive(Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Reply<'a> {
    Access {
        access: Access,
    },
    Offer {
        folder: &'a Path,
        name: String,
        files: &'a [String],
        values: usize,
        updated_at: i64,
        /// The same moment for people: `today at 14:32`.
        changed: String,
    },
    Restored {
        folder: &'a Path,
        files: Vec<String>,
    },
    Failed {
        folder: &'a Path,
        message: String,
    },
}

/// One editor window.
struct Session {
    id: u64,
    app: String,
    token: Token,
    access: Access,
    folders: Vec<OpenFolder>,
    stream: UnixStream,
}

struct OpenFolder {
    /// As the editor calls it.
    opened: PathBuf,
    project: PathBuf,
}

#[derive(Default)]
pub struct Sessions {
    all: Mutex<Vec<Session>>,
}

impl Session {
    fn send(&self, reply: &Reply) {
        let Ok(mut line) = serde_json::to_vec(reply) else {
            return;
        };
        line.push(b'\n');
        // A window that is gone is cleaned up by its own thread.
        let _ = (&self.stream).write_all(&line);
    }

    fn send_offer(&self, offer: &Offer) {
        for folder in self.folders.iter().filter(|f| f.project == offer.folder) {
            self.send(&Reply::Offer {
                folder: &folder.opened,
                name: project_name(&offer.folder),
                files: &offer.files,
                values: offer.values,
                updated_at: offer.updated_at,
                changed: mac::friendly_date(offer.updated_at),
            });
        }
    }
}

impl Sessions {
    /// `refresh_access` asks the store while it holds this, so nothing that holds the store may come
    /// here. The two would wait for each other forever.
    fn all(&self) -> MutexGuard<'_, Vec<Session>> {
        self.all.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Apps with a window that is connected right now.
    pub fn connected(&self) -> Vec<String> {
        let sessions = self.all();
        let allowed = sessions.iter().filter(|s| s.access == Access::Allowed);
        allowed.map(|s| s.app.clone()).collect()
    }

    /// Tells every window what the user decided about its editor.
    pub fn refresh_access(&self, check: impl Fn(&str, &str) -> Result<Access>) {
        for session in self.all().iter_mut() {
            let access = check(&session.app, &session.token).unwrap_or(Access::Refused);
            if access != session.access {
                session.access = access;
                session.folders.clear();
                session.send(&Reply::Access { access });
            }
        }
    }

    /// Returns false when no connected window has the folder open.
    fn send_offer(&self, offer: &Offer) -> bool {
        let sessions = self.all();
        let has_it = |s: &&Session| s.folders.iter().any(|f| f.project == offer.folder);
        let mut windows = sessions.iter().filter(has_it).peekable();
        let is_open = windows.peek().is_some();
        windows.for_each(|window| window.send_offer(offer));
        is_open
    }

    fn has_open(&self, project: &Path) -> bool {
        let sessions = self.all();
        let mut folders = sessions.iter().flat_map(|s| &s.folders);
        folders.any(|f| f.project == project)
    }
}

/// Passes an offer on where the user is most likely to see it: the editor that has the folder
/// open, or else a notification.
pub fn deliver(app: &AppHandle, offer: Offer) {
    let sessions = app.state::<Sessions>();
    if sessions.send_offer(&offer) {
        return;
    }
    if sessions.connected().is_empty() {
        return notifications::offer_restore(&offer);
    }
    let app = app.clone();
    thread::spawn(move || {
        thread::sleep(TIME_TO_OPEN);
        let vault = app.state::<Vault>();
        let Ok(engine) = vault.engine() else { return };
        let still_due = engine.store().offer_for_folder(&offer.folder);
        // The editor showed the offer itself if it opened the folder by now.
        if let Ok(Some(offer)) = still_due
            && !app.state::<Sessions>().has_open(&offer.folder)
        {
            notifications::offer_restore(&offer);
        }
    });
}

/// Starts listening. The app works without this, so a failure is only logged.
pub fn listen(app: AppHandle, path: &Path) {
    let listener = match bind(path) {
        Ok(listener) => listener,
        Err(e) => return eprintln!("editors can’t connect: {e}"),
    };
    thread::spawn(move || {
        for (id, stream) in (0..).zip(listener.incoming()) {
            let Ok(stream) = stream else { continue };
            let app = app.clone();
            thread::spawn(move || {
                let known = serve(&app, id, stream);
                app.state::<Sessions>().all().retain(|s| s.id != id);
                if known.is_some() {
                    let _ = app.emit("editors-changed", ());
                }
            });
        }
    });
}

fn bind(path: &Path) -> std::io::Result<UnixListener> {
    if UnixStream::connect(path).is_ok() {
        return Err(std::io::Error::other("the app is already running"));
    }
    let _ = fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    fs::set_permissions(path, Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// Runs until the window closes. Returns `None` when it never introduced itself properly.
fn serve(app: &AppHandle, id: u64, stream: UnixStream) -> Option<()> {
    let editor = mac::connected_app(&stream)?.to_string_lossy().into_owned();
    stream.set_write_timeout(Some(PATIENCE)).ok()?;
    stream.set_read_timeout(Some(PATIENCE)).ok()?;
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let Request::Hello { token } = read(&mut reader)? else {
        return None;
    };
    stream.set_read_timeout(None).ok()?;
    let vault = app.state::<Vault>();
    let sessions = app.state::<Sessions>();
    let access = vault.engine().ok()?.store().editor_access(&editor, &token);
    let access = access.ok()?;
    let session = Session {
        id,
        app: editor,
        token,
        access,
        folders: Vec::new(),
        stream,
    };
    session.send(&Reply::Access { access });
    sessions.all().push(session);
    let _ = app.emit("editors-changed", ());

    while let Some(request) = read(&mut reader) {
        let is_allowed = |s: &&Session| s.id == id && s.access == Access::Allowed;
        if !sessions.all().iter().any(|s| is_allowed(&s)) {
            continue;
        }
        match request {
            Request::Hello { .. } => {}
            Request::Folders { folders } => open_folders(app, id, folders),
            Request::Restore { folder } => restore(app, id, &folder),
        }
    }
    Some(())
}

/// `None` at the end of the connection, and for anything that isn't one of our messages.
fn read(reader: &mut BufReader<UnixStream>) -> Option<Request> {
    let mut line = Token::default();
    reader.by_ref().take(MAX_LINE).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

fn open_folders(app: &AppHandle, id: u64, opened: Vec<PathBuf>) {
    let vault = app.state::<Vault>();
    let sessions = app.state::<Sessions>();
    let Ok(engine) = vault.engine() else { return };
    let mut folders = Vec::new();
    for opened in opened {
        match engine.open_project(&opened) {
            Ok(Some(project)) => folders.push(OpenFolder { opened, project }),
            Ok(None) => {}
            Err(e) => eprintln!("not collecting from an opened folder: {e}"),
        }
    }
    let offers: Vec<Offer> = {
        let store = engine.store();
        let offers = folders.iter().map(|f| store.offer_for_folder(&f.project));
        offers.filter_map(|offer| offer.ok().flatten()).collect()
    };
    if let Some(session) = sessions.all().iter_mut().find(|s| s.id == id) {
        session.folders = folders;
        for offer in &offers {
            notifications::withdraw(&offer.folder);
            session.send_offer(offer);
        }
    }
    let _ = app.emit("projects-changed", ());
}

fn restore(app: &AppHandle, id: u64, folder: &Path) {
    let sessions = app.state::<Sessions>();
    let project = sessions.all().iter().find(|s| s.id == id).and_then(|s| {
        let open = s.folders.iter().find(|f| f.opened == folder)?;
        Some(open.project.clone())
    });
    let Some(project) = project else { return };
    let result = restore_for_outside(app, &project);
    let sessions = sessions.all();
    let Some(session) = sessions.iter().find(|s| s.id == id) else {
        return;
    };
    match result {
        Ok(Some(files)) => session.send(&Reply::Restored { folder, files }),
        Ok(None) => {}
        Err(e) => session.send(&Reply::Failed {
            folder,
            message: e.to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc::channel;

    use super::*;
    use crate::commands::list_projects;
    use crate::engine::Engine;

    /// The other half of this is `Message` and `Request` in `extension/src/connection.ts`.
    #[test]
    fn speaks_the_language_of_the_extension() {
        let (mut editor, ours) = UnixStream::pair().unwrap();
        editor
            .write_all(
                b"{\"type\":\"hello\",\"token\":\"t\"}\n\
                  {\"type\":\"folders\",\"folders\":[\"/a\"]}\n\
                  {\"type\":\"restore\",\"folder\":\"/a\"}\nnonsense\n",
            )
            .unwrap();
        let mut reader = BufReader::new(ours);
        assert!(matches!(read(&mut reader), Some(Request::Hello { token }) if *token == "t"));
        assert!(
            matches!(read(&mut reader), Some(Request::Folders { folders }) if folders.len() == 1)
        );
        assert!(
            matches!(read(&mut reader), Some(Request::Restore { folder }) if folder == Path::new("/a"))
        );
        assert!(read(&mut reader).is_none());

        let offer = Reply::Offer {
            folder: Path::new("/a"),
            name: "a".into(),
            files: &[".env".into()],
            values: 1,
            updated_at: 2,
            changed: "today at 14:32".into(),
        };
        assert_eq!(
            serde_json::to_string(&offer).unwrap(),
            r#"{"type":"offer","folder":"/a","name":"a","files":[".env"],"values":1,"updatedAt":2,"changed":"today at 14:32"}"#
        );
        let access = Reply::Access {
            access: Access::Allowed,
        };
        let access = serde_json::to_string(&access).unwrap();
        assert_eq!(access, r#"{"type":"access","access":"allowed"}"#);
    }

    #[test]
    fn listing_projects_while_editors_connect_never_gets_stuck() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::open(dir.path(), Box::new(|_| {})).unwrap();
        let shared = Arc::new((Vault::new(Ok(engine)), Sessions::default()));
        let (stream, _editor) = UnixStream::pair().unwrap();
        shared.1.all().push(Session {
            id: 0,
            app: "/Applications/Cursor.app".into(),
            token: "t".to_string().into(),
            access: Access::Waiting,
            folders: Vec::new(),
            stream,
        });

        let (done, finished) = channel();
        thread::spawn(move || {
            shared.1.refresh_access(|app, token| {
                let listing = shared.clone();
                thread::spawn(move || list_projects(&listing.0, &listing.1).map(drop));
                // Long enough for the listing to take what it needs first.
                thread::sleep(Duration::from_millis(300));
                let store = shared.0.engine()?.store();
                store.allow_editor(app)?;
                store.editor_access(app, token)
            });
            let _ = done.send(shared.1.connected());
        });
        let connected = finished.recv_timeout(Duration::from_secs(10));
        assert_eq!(connected.expect("stuck"), ["/Applications/Cursor.app"]);
    }

    #[test]
    fn stops_reading_an_endless_line() {
        let (mut editor, ours) = UnixStream::pair().unwrap();
        let sending = thread::spawn(move || editor.write_all(&vec![b'x'; 4 * MAX_LINE as usize]));
        assert!(read(&mut BufReader::new(ours)).is_none());
        // Hung up on, instead of read to the end.
        assert!(sending.join().unwrap().is_err());
    }
}
