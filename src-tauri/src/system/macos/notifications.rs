//! Notifications with a Restore button.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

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

use crate::system::{Click, OnClick};

const RESTORE: &str = "restore";

static ON_CLICK: OnceLock<OnClick> = OnceLock::new();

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
            let click = if action.to_string() == RESTORE {
                Some(Click::Restore)
            } else {
                let opened = &*action == unsafe { UNNotificationDefaultActionIdentifier };
                opened.then_some(Click::Open)
            };
            if let (Some(click), Some(on_click)) = (click, ON_CLICK.get()) {
                on_click(click, Path::new(&folder));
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

pub fn start(on_click: OnClick) {
    let _ = ON_CLICK.set(on_click);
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

/// Takes back an offer that was answered somewhere else.
pub fn withdraw(folder: &Path) {
    if let Some(center) = center() {
        let id = NSString::from_str(&folder.to_string_lossy());
        center.removeDeliveredNotificationsWithIdentifiers(&NSArray::from_retained_slice(&[id]));
    }
}

/// Those that are left still work: a click on one starts the app.
pub fn stop() {}

pub fn show(folder: &Path, title: &str, body: &str, can_restore: bool) {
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
