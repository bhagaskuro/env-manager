//! Offers to restore env files through the system's notifications, for folders that aren't open in a
//! connected editor.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::thread;

use tauri::AppHandle;

use crate::commands::{project_name, restore_for_outside, show_project};
use crate::restore::Offer;
use crate::system::{self, Click};

pub use crate::system::notifications::{ask_permission, stop, withdraw};

static APP: OnceLock<AppHandle> = OnceLock::new();

/// Call while the app starts, so it also gets the click that started it.
pub fn start(app: &AppHandle) {
    let _ = APP.set(app.clone());
    system::notifications::start(|click, folder| {
        let folder = PathBuf::from(folder);
        thread::spawn(move || {
            let Some(app) = APP.get() else { return };
            match click {
                Click::Open => show_project(app, &folder),
                Click::Restore => restore(app, &folder),
            }
        });
    });
}

pub fn offer_restore(offer: &Offer) {
    let title = format!("{} has {}", project_name(&offer.folder), saved_files(offer));
    let values = match offer.values {
        1 => "1 value".to_string(),
        count => format!("{count} values"),
    };
    let changed = system::friendly_date(offer.updated_at);
    let body = format!("{values}, last changed {changed}");
    post(&offer.folder, &title, &body, true);
}

fn saved_files(offer: &Offer) -> String {
    match offer.files.as_slice() {
        [file] => format!("a saved {file}"),
        files => format!("{} saved env files", files.len()),
    }
}

fn restore(app: &AppHandle, folder: &Path) {
    let name = project_name(folder);
    match restore_for_outside(app, folder) {
        Ok(Some(files)) => post(
            folder,
            &format!("Restored {}", files.join(", ")),
            &name,
            false,
        ),
        Ok(None) => {}
        Err(e) => post(
            folder,
            &format!("{name} wasn’t restored"),
            &e.to_string(),
            false,
        ),
    }
}

/// The folder is the notification's name, so a newer one about the same folder replaces it.
fn post(folder: &Path, title: &str, body: &str, can_restore: bool) {
    if system::is_test() {
        eprintln!("notification: {title} | {body}");
    }
    system::notifications::show(folder, title, body, can_restore);
}
