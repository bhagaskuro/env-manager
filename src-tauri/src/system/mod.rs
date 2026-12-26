//! Everything that differs between operating systems. Each one brings the same functions, so the
//! rest of the app doesn't have to know where it runs.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

use serde::Serialize;
use tauri::AppHandle;

use crate::error::Result;

#[cfg(target_os = "macos")]
use self::macos as this;
#[cfg(windows)]
use self::windows as this;
#[cfg(not(any(target_os = "macos", windows)))]
compile_error!("Environment Manager runs on macOS and Windows so far.");

pub use this::{
    COMPUTER, KEY_STORE, SYSTEM, clear_copied_secret, connected_app, copy_secret, editors,
    friendly_date, key_store, notifications, on_screen_lock, opened_at_login, prepare, setup,
    sleep_on_time,
};
#[cfg(unix)]
pub use unix::{Listener, Stream, create_private, create_private_dir};
#[cfg(windows)]
pub use windows::{Listener, Stream, create_private, create_private_dir};

/// Debug builds started with `ENV_MANAGER_TEST` don't ask who is there, and leave the real clipboard
/// and what opens at login alone. They also print their notifications.
/// Release builds don't contain this.
pub fn is_test() -> bool {
    cfg!(debug_assertions) && std::env::var_os("ENV_MANAGER_TEST").is_some()
}

/// Asks for a fingerprint, a face or the password of the computer. `reason` completes “Environment
/// Manager wants to …”. Returns false when the person cancels.
pub fn confirm_identity(app: &AppHandle, reason: &str) -> Result<bool> {
    match is_test() {
        true => Ok(true),
        false => this::confirm_identity(app, reason),
    }
}

/// Tells one copied secret from the next.
pub type CopyId = isize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LoginItem {
    On,
    Off,
    /// Switched off in the system's settings, and only switched on again there.
    Blocked,
    /// This isn't an installed app, but a program on its own.
    Unavailable,
}

/// Stands in for the real login item during tests.
static TEST_LOGIN_ITEM: AtomicBool = AtomicBool::new(false);

/// Whether the system opens this app when the user logs in.
pub fn login_item() -> LoginItem {
    match (is_test(), TEST_LOGIN_ITEM.load(SeqCst)) {
        (false, _) => this::login_item(),
        (true, true) => LoginItem::On,
        (true, false) => LoginItem::Off,
    }
}

/// Returns what it is afterwards. If only the user can switch it on, this opens the right settings.
pub fn set_login_item(on: bool) -> Result<LoginItem> {
    if is_test() {
        TEST_LOGIN_ITEM.store(on, SeqCst);
        return Ok(login_item());
    }
    this::set_login_item(on)
}

/// What the user did with a notification.
pub enum Click {
    Open,
    Restore,
}

/// Gets the folder that the notification was about.
pub type OnClick = fn(Click, &Path);
