//! The parts of macOS that Tauri doesn't cover: Touch ID, screen locking, opening at login, and who
//! is at the other end of a socket.

mod clipboard;
pub mod editors;
pub mod key_store;
pub mod notifications;

use std::ffi::c_void;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_foundation::{
    NSActivityOptions, NSAppleEventManager, NSBundle, NSDate, NSDateFormatter,
    NSDateFormatterStyle, NSDistributedNotificationCenter, NSError, NSLocale, NSNotification,
    NSProcessInfo, NSString, NSUserDefaults, ns_string,
};
use objc2_local_authentication::{LAContext, LAPolicy};
use objc2_service_management::{SMAppService, SMAppServiceStatus};
use tauri::{App, AppHandle, Builder, Wry};

use super::{LoginItem, Stream, is_test};
use crate::error::{Error, Result};

pub use clipboard::{clear_copied_secret, copy_secret};

/// How the app talks about this system.
pub const SYSTEM: &str = "macOS";
pub const COMPUTER: &str = "Mac";
pub const KEY_STORE: &str = "this Mac’s Keychain";

/// What has to be in place before the app is built.
pub fn prepare(builder: Builder<Wry>) -> Builder<Wry> {
    leave_typing_alone();
    builder
}

/// macOS brings its own ways to come back to an app without a window: the Dock and the menu bar.
pub fn setup(_app: &App) -> tauri::Result<()> {
    Ok(())
}

/// Touch ID or the Mac password. macOS puts “Environment Manager is trying to” before the reason.
pub fn confirm_identity(_app: &AppHandle, reason: &str) -> Result<bool> {
    const PASSCODE_NOT_SET: isize = -5;
    const CANCELLED: [isize; 5] = [-1, -2, -3, -4, -9];
    let policy = LAPolicy::DeviceOwnerAuthentication;

    let context = unsafe { LAContext::new() };
    if let Err(error) = unsafe { context.canEvaluatePolicy_error(policy) } {
        // Without a Mac password there is nothing to check against.
        return if error.code() == PASSCODE_NOT_SET {
            Ok(true)
        } else {
            Err(Error::Identity(error.localizedDescription().to_string()))
        };
    }

    let (answer, answered) = channel();
    let reply = RcBlock::new(move |confirmed: Bool, error: *mut NSError| {
        let error = unsafe { error.as_ref() };
        let _ = answer.send(match error {
            _ if confirmed.as_bool() => Ok(true),
            Some(error) if !CANCELLED.contains(&error.code()) => {
                Err(Error::Identity(error.localizedDescription().to_string()))
            }
            _ => Ok(false),
        });
    });
    let reason = NSString::from_str(reason);
    unsafe { context.evaluatePolicy_localizedReason_reply(policy, &reason, &reply) };
    answered.recv().unwrap_or(Ok(false))
}

pub fn on_screen_lock(callback: impl Fn() + Send + 'static) {
    let block = RcBlock::new(move |_: std::ptr::NonNull<NSNotification>| callback());
    let name = NSString::from_str(if is_test() {
        "env-manager-test.screenIsLocked"
    } else {
        "com.apple.screenIsLocked"
    });
    let center = NSDistributedNotificationCenter::defaultCenter();
    let observer = unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(&name), None, None, &block)
    };
    std::mem::forget(observer);
}

pub fn login_item() -> LoginItem {
    if NSBundle::mainBundle().bundleIdentifier().is_none() {
        return LoginItem::Unavailable;
    }
    match unsafe { SMAppService::mainAppService().status() } {
        SMAppServiceStatus::Enabled => LoginItem::On,
        SMAppServiceStatus::RequiresApproval => LoginItem::Blocked,
        // An app that never asked before is “not found”.
        _ => LoginItem::Off,
    }
}

pub fn set_login_item(on: bool) -> Result<LoginItem> {
    let service = unsafe { SMAppService::mainAppService() };
    let done = match on {
        true => unsafe { service.registerAndReturnError() },
        false => unsafe { service.unregisterAndReturnError() },
    };
    let now = login_item();
    if on && now == LoginItem::Blocked {
        unsafe { SMAppService::openSystemSettingsLoginItems() };
        return Ok(now);
    }
    if (now == LoginItem::On) != on
        && let Err(error) = done
    {
        return Err(Error::LoginItem(error.localizedDescription().to_string()));
    }
    Ok(now)
}

/// Only known while the app starts.
pub fn opened_at_login() -> bool {
    const OPEN: u32 = u32::from_be_bytes(*b"oapp");
    const DETAILS: u32 = u32::from_be_bytes(*b"prdt");
    const AS_LOGIN_ITEM: u32 = u32::from_be_bytes(*b"lgit");
    let event = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent();
    event.is_some_and(|event| {
        let details = event.paramDescriptorForKeyword(DETAILS);
        event.eventID() == OPEN && details.is_some_and(|d| d.enumCodeValue() == AS_LOGIN_ITEM)
    })
}

/// Turns off curly quotes, long dashes and corrections while typing. They would break an env file.
fn leave_typing_alone() {
    let defaults = NSUserDefaults::standardUserDefaults();
    for change in [
        "QuoteSubstitution",
        "DashSubstitution",
        "TextReplacement",
        "SpellingCorrection",
    ] {
        for prefix in ["NS", "Web"] {
            let key = format!("{prefix}Automatic{change}Enabled");
            defaults.setBool_forKey(false, &NSString::from_str(&key));
        }
    }
}

pub fn friendly_date(ms: i64) -> String {
    let formatter = NSDateFormatter::new();
    formatter.setLocale(Some(&NSLocale::localeWithLocaleIdentifier(ns_string!(
        "en_GB"
    ))));
    formatter.setDateStyle(NSDateFormatterStyle::MediumStyle);
    formatter.setTimeStyle(NSDateFormatterStyle::ShortStyle);
    formatter.setDoesRelativeDateFormatting(true);
    let date = NSDate::dateWithTimeIntervalSince1970(ms as f64 / 1000.0);
    let text = formatter.stringFromDate(&date).to_string();
    if text.starts_with(|c: char| c.is_ascii_digit()) {
        format!("on {text}")
    } else {
        text.to_lowercase()
    }
}

/// The app that a helper belongs to, or the bare program when it isn't part of an app.
pub fn connected_app(stream: &Stream) -> Option<PathBuf> {
    let socket = stream.as_raw_fd();
    let (mut user, mut group) = (0, 0);
    let mut pid: libc::pid_t = 0;
    let mut size = size_of::<libc::pid_t>() as libc::socklen_t;
    let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let length = unsafe {
        if libc::getpeereid(socket, &mut user, &mut group) != 0 || user != libc::geteuid() {
            return None;
        }
        let pid_at = (&raw mut pid).cast::<c_void>();
        if libc::getsockopt(
            socket,
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            pid_at,
            &mut size,
        ) != 0
        {
            return None;
        }
        libc::proc_pidpath(pid, path.as_mut_ptr().cast(), path.len() as u32)
    };
    let length = usize::try_from(length).ok().filter(|&length| length > 0)?;
    let program = Path::new(std::str::from_utf8(&path[..length]).ok()?);
    // Editors run extensions in a helper app inside the main one.
    let mut around: Vec<&Path> = program.ancestors().collect();
    around.reverse();
    let app = around
        .iter()
        .find(|p| p.extension().is_some_and(|e| e == "app"));
    Some(app.copied().unwrap_or(program).to_path_buf())
}

/// Sleeps without macOS stretching the time, which it does for apps in the background. That is
/// where this app is while someone pastes.
pub fn sleep_on_time(time: Duration) {
    let process = NSProcessInfo::processInfo();
    let activity = process.beginActivityWithOptions_reason(
        NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
        ns_string!("Clearing the clipboard on time"),
    );
    thread::sleep(time);
    // SAFETY: this is the activity that began above.
    unsafe { process.endActivity(&activity) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_read_well_in_a_sentence() {
        let now = crate::engine::now_ms();
        assert!(friendly_date(now).starts_with("today at "));
        assert!(friendly_date(now - 24 * 3_600_000).starts_with("yesterday at "));
        assert!(friendly_date(1_734_500_000_000).starts_with("on 18 Dec 2024"));
    }

    #[test]
    fn sees_which_program_is_on_the_other_end() {
        let (ours, _theirs) = Stream::pair().unwrap();
        let this_program = std::env::current_exe().unwrap();
        assert_eq!(connected_app(&ours), Some(this_program));
    }
}
