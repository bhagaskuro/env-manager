//! Offers to restore env files through macOS notifications, for folders that aren't open in a
//! connected editor.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::thread;

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, define_class, msg_send};
use objc2_foundation::{NSArray, NSBundle, NSError, NSSet, NSString, ns_string};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification, UNNotificationAction,
    UNNotificationActionOptions, UNNotificationCategory, UNNotificationCategoryOptions,
    UNNotificationDefaultActionIdentifier, UNNotificationPresentationOptions,
    UNNotificationRequest, UNNotificationResponse, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};
use tauri::AppHandle;

use crate::commands::{project_name, restore_for_outside, show_project};
use crate::mac;
use crate::restore::Offer;

const RESTORE: &str = "restore";

static APP: OnceLock<AppHandle> = OnceLock::new();

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "EnvManagerNotifications"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        /// Without this, nothing shows up while the app is in front.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            present: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            let options = UNNotificationPresentationOptions::Banner;
            present.call((options | UNNotificationPresentationOptions::List,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            done: &DynBlock<dyn Fn()>,
        ) {
            let action = response.actionIdentifier();
            let folder = response.notification().request().identifier().to_string();
            if action.to_string() == RESTORE {
                thread::spawn(move || restore(Path::new(&folder)));
            } else if &*action == unsafe { UNNotificationDefaultActionIdentifier } {
                thread::spawn(move || APP.get().map(|app| show_project(app, Path::new(&folder))));
            }
            done.call(());
        }
    }
);

/// The system's notification center. It only exists for a real app bundle, which leaves out
/// `tauri dev` and tests. macOS also turns away apps without a signature, or in a temporary folder.
fn center() -> Option<Retained<UNUserNotificationCenter>> {
    let is_app = NSBundle::mainBundle()
        .bundlePath()
        .to_string()
        .ends_with(".app");
    is_app.then(UNUserNotificationCenter::currentNotificationCenter)
}

/// Call while the app starts, so it also gets the click that started it.
pub fn start(app: &AppHandle) {
    let _ = APP.set(app.clone());
    let Some(center) = center() else { return };

    let action = UNNotificationAction::actionWithIdentifier_title_options(
        &NSString::from_str(RESTORE),
        ns_string!("Restore"),
        UNNotificationActionOptions::empty(),
    );
    let category = UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
        &NSString::from_str(RESTORE),
        &NSArray::from_retained_slice(&[action]),
        &NSArray::new(),
        UNNotificationCategoryOptions::empty(),
    );
    center.setNotificationCategories(&NSSet::from_retained_slice(&[category]));

    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(), init] };
    center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // The center doesn't keep its delegate alive.
    std::mem::forget(delegate);
}

/// The system asks the user only the first time.
pub fn ask_permission() {
    if let Some(center) = center() {
        let answered = RcBlock::new(|_: Bool, _: *mut NSError| {});
        center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert,
            &answered,
        );
    }
}

pub fn offer_restore(offer: &Offer) {
    let title = format!("{} has {}", project_name(&offer.folder), saved_files(offer));
    let values = match offer.values {
        1 => "1 value".to_string(),
        count => format!("{count} values"),
    };
    let changed = mac::friendly_date(offer.updated_at);
    let body = format!("{values}, last changed {changed}");
    post(&offer.folder, &title, &body, true);
}

fn saved_files(offer: &Offer) -> String {
    match offer.files.as_slice() {
        [file] => format!("a saved {file}"),
        files => format!("{} saved env files", files.len()),
    }
}

/// Takes back an offer that was answered somewhere else.
pub fn withdraw(folder: &Path) {
    if let Some(center) = center() {
        let id = NSString::from_str(&folder.to_string_lossy());
        center.removeDeliveredNotificationsWithIdentifiers(&NSArray::from_retained_slice(&[id]));
    }
}

fn restore(folder: &Path) {
    let Some(app) = APP.get() else { return };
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
    if mac::is_test() {
        eprintln!("notification: {title} | {body}");
    }
    let Some(center) = center() else { return };
    let folder: PathBuf = folder.into();
    let (title, body) = (title.to_string(), body.to_string());
    // Asks at the first offer if it hasn't been asked before, and waits for the answer.
    let answered = RcBlock::new(move |allowed: Bool, error: *mut NSError| {
        if !allowed.as_bool() {
            let reason = unsafe { error.as_ref() }.map(NSError::localizedDescription);
            return eprintln!("notifications are off: {reason:?}");
        }
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&title));
        content.setBody(&NSString::from_str(&body));
        if can_restore {
            content.setCategoryIdentifier(&NSString::from_str(RESTORE));
        }
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(&folder.to_string_lossy()),
            &content,
            None,
        );
        UNUserNotificationCenter::currentNotificationCenter()
            .addNotificationRequest_withCompletionHandler(&request, None);
    });
    center.requestAuthorizationWithOptions_completionHandler(
        UNAuthorizationOptions::Alert,
        &answered,
    );
}
