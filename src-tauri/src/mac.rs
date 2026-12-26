//! The parts of macOS that Tauri doesn't cover: Touch ID, screen locking, opening at login, a
//! private clipboard, and who is at the other end of a socket.

use std::ffi::c_void;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2_app_kit::{NSPasteboard, NSPasteboardContentsOptions, NSPasteboardTypeString};
use objc2_foundation::{
    NSActivityOptions, NSAppleEventManager, NSBundle, NSDate, NSDateFormatter,
    NSDateFormatterStyle, NSDistributedNotificationCenter, NSError, NSLocale, NSNotification,
    NSProcessInfo, NSString, NSUserDefaults, ns_string,
};
use objc2_local_authentication::{LAContext, LAPolicy};
use objc2_service_management::{SMAppService, SMAppServiceStatus};
use serde::Serialize;

use crate::error::{Error, Result};

/// Debug builds started with `ENV_MANAGER_TEST` skip Touch ID, leave the real clipboard and the
/// login items alone, and listen for a screen lock signal of their own. They also print their
/// notifications.
/// Release builds don't contain this.
pub fn is_test() -> bool {
    cfg!(debug_assertions) && std::env::var_os("ENV_MANAGER_TEST").is_some()
}

/// Asks for Touch ID or the Mac password. `reason` completes “Environment Manager is trying to …”.
/// Returns false when the person cancels.
pub fn confirm_identity(reason: &str) -> Result<bool> {
    if is_test() {
        return Ok(true);
    }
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

/// Calls back each time the screen locks, for as long as the app runs.
pub fn on_screen_lock(callback: impl Fn() + 'static) {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LoginItem {
    On,
    Off,
    /// Switched off in System Settings, and only switched on again there.
    Blocked,
    /// This isn't an app that macOS could open, but a program on its own.
    Unavailable,
}

/// Stands in for the real login item during tests.
static TEST_LOGIN_ITEM: AtomicBool = AtomicBool::new(false);

/// Whether macOS opens this app when the user logs in.
pub fn login_item() -> LoginItem {
    if is_test() {
        return match TEST_LOGIN_ITEM.load(SeqCst) {
            true => LoginItem::On,
            false => LoginItem::Off,
        };
    }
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

/// Returns what it is afterwards. If only the user can switch it on, this opens System Settings.
pub fn set_login_item(on: bool) -> Result<LoginItem> {
    if is_test() {
        TEST_LOGIN_ITEM.store(on, SeqCst);
        return Ok(login_item());
    }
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

/// Whether macOS opened the app at login, instead of a person. Only known while the app starts.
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
pub fn leave_typing_alone() {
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

/// For sentences: `today at 14:32`, `on 18 Dec 2024 at 14:32`.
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

/// The app at the other end of a socket, as the system knows it, or the bare program when it isn't
/// part of an app. `None` for other users.
pub fn connected_app(stream: &UnixStream) -> Option<PathBuf> {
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

/// The clipboard's change count right after our last copy.
static OURS: Mutex<Option<isize>> = Mutex::new(None);

fn clipboard() -> Retained<NSPasteboard> {
    if is_test() {
        return NSPasteboard::pasteboardWithName(&NSString::from_str("env-manager-test"));
    }
    NSPasteboard::generalPasteboard()
}

/// Copies a secret. It stays on this Mac, and clipboard managers are asked not to keep it.
/// Returns the copy's number, to clear it with later.
pub fn copy_secret(value: &str) -> Result<isize> {
    let mut ours = OURS.lock().unwrap_or_else(|e| e.into_inner());
    let count = write_secret(&clipboard(), value)?;
    *ours = Some(count);
    Ok(count)
}

/// Clears one copy, or the last one with `None`, unless something else was copied since.
pub fn clear_copied_secret(copy: Option<isize>) {
    let mut ours = OURS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(count) = *ours
        && copy.is_none_or(|copy| copy == count)
    {
        clear_if_unchanged(&clipboard(), count);
        *ours = None;
    }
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

fn write_secret(clipboard: &NSPasteboard, value: &str) -> Result<isize> {
    clipboard.prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
    let concealed = NSString::from_str("org.nspasteboard.ConcealedType");
    let written = clipboard.setString_forType(&NSString::from_str(value), unsafe {
        NSPasteboardTypeString
    }) && clipboard.setString_forType(&NSString::new(), &concealed);
    if !written {
        return Err(Error::Clipboard);
    }
    Ok(clipboard.changeCount())
}

fn clear_if_unchanged(clipboard: &NSPasteboard, count: isize) {
    if clipboard.changeCount() == count {
        clipboard.clearContents();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(clipboard: &NSPasteboard) -> Option<String> {
        let text = clipboard.stringForType(unsafe { NSPasteboardTypeString });
        text.map(|t| t.to_string())
    }

    #[test]
    fn dates_read_well_in_a_sentence() {
        let now = crate::engine::now_ms();
        assert!(friendly_date(now).starts_with("today at "));
        assert!(friendly_date(now - 24 * 3_600_000).starts_with("yesterday at "));
        assert!(friendly_date(1_734_500_000_000).starts_with("on 18 Dec 2024"));
    }

    #[test]
    fn sees_which_program_is_on_the_other_end() {
        let (ours, _theirs) = UnixStream::pair().unwrap();
        let this_program = std::env::current_exe().unwrap();
        assert_eq!(connected_app(&ours), Some(this_program));
    }

    #[test]
    fn clears_a_secret_but_never_someone_elses_copy() {
        let clipboard = NSPasteboard::pasteboardWithUniqueName();
        let count = write_secret(&clipboard, "s3cret ☕").unwrap();
        assert_eq!(text(&clipboard).as_deref(), Some("s3cret ☕"));
        let types = clipboard.types().unwrap();
        assert!(types.iter().any(|t| t.to_string().contains("Concealed")));

        clear_if_unchanged(&clipboard, count);
        assert_eq!(text(&clipboard), None);

        let count = write_secret(&clipboard, "s3cret").unwrap();
        clipboard.clearContents();
        clipboard.setString_forType(&NSString::from_str("mine"), unsafe {
            NSPasteboardTypeString
        });
        clear_if_unchanged(&clipboard, count);
        assert_eq!(text(&clipboard).as_deref(), Some("mine"));
        clipboard.clearContents();
    }
}
