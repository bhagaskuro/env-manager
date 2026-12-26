//! Notifications with a Restore button.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{
    ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
};
use windows::core::{HSTRING, Interface, Result};

use super::APP_ID;
use crate::system::{Click, OnClick};

const RESTORE: &str = "restore";
const GROUP: &str = "folders";

static ON_CLICK: OnceLock<OnClick> = OnceLock::new();
/// Windows only tells about clicks on notifications that the app still holds.
static SHOWN: Mutex<Option<HashMap<PathBuf, ToastNotification>>> = Mutex::new(None);

fn shown() -> MutexGuard<'static, Option<HashMap<PathBuf, ToastNotification>>> {
    SHOWN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Only the installed app gets to show notifications, because Windows takes the name and the icon
/// from its shortcut in the Start menu.
fn is_available() -> bool {
    !cfg!(debug_assertions)
}

pub fn start(on_click: OnClick) {
    let _ = ON_CLICK.set(on_click);
    // Left behind by a crash.
    stop();
}

/// Windows shows notifications without asking. The user can turn them off in Settings.
pub fn ask_permission() {}

/// Takes back all of them. Without the app, a click on one would do nothing.
pub fn stop() {
    if is_available() {
        let _ = ToastNotificationManager::History()
            .and_then(|history| history.ClearWithId(&HSTRING::from(APP_ID)));
        *shown() = None;
    }
}

/// Takes back an offer that was answered somewhere else.
pub fn withdraw(folder: &Path) {
    let held = shown().as_mut().and_then(|shown| shown.remove(folder));
    if held.is_some() {
        let _ = ToastNotificationManager::History().and_then(|history| {
            history.RemoveGroupedTagWithId(&tag(folder), &GROUP.into(), &APP_ID.into())
        });
    }
}

pub fn show(folder: &Path, title: &str, body: &str, can_restore: bool) {
    if !is_available() {
        return;
    }
    match post(folder, title, body, can_restore) {
        Ok(toast) => {
            let mut shown = shown();
            shown.get_or_insert_default().insert(folder.into(), toast);
        }
        Err(e) => eprintln!("notifications are off: {e}"),
    }
}

fn post(folder: &Path, title: &str, body: &str, can_restore: bool) -> Result<ToastNotification> {
    let toast = build(folder, title, body, can_restore)?;
    let clicked = folder.to_path_buf();
    toast.Activated(&TypedEventHandler::new(move |_, details| {
        let details: windows::core::Ref<windows::core::IInspectable> = details;
        let details = details.ok()?.cast::<ToastActivatedEventArgs>()?;
        let click = match details.Arguments()? == RESTORE {
            true => Click::Restore,
            false => Click::Open,
        };
        if let Some(on_click) = ON_CLICK.get() {
            on_click(click, &clicked);
        }
        Ok(())
    }))?;
    ToastNotificationManager::CreateToastNotifierWithId(&APP_ID.into())?.Show(&toast)?;
    Ok(toast)
}

fn build(folder: &Path, title: &str, body: &str, can_restore: bool) -> Result<ToastNotification> {
    let button = match can_restore {
        true => format!("<actions><action content=\"Restore\" arguments=\"{RESTORE}\"/></actions>"),
        false => String::new(),
    };
    let (title, body) = (escape(title), escape(body));
    let content = XmlDocument::new()?;
    content.LoadXml(&HSTRING::from(format!(
        "<toast launch=\"open\"><visual><binding template=\"ToastGeneric\"><text>{title}</text>\
         <text>{body}</text></binding></visual>{button}</toast>"
    )))?;
    let toast = ToastNotification::CreateToastNotification(&content)?;
    // A newer one about the same folder replaces it.
    toast.SetTag(&tag(folder))?;
    toast.SetGroup(&GROUP.into())?;
    Ok(toast)
}

/// Windows has room for 64 characters, which is too short for many paths.
fn tag(folder: &Path) -> HSTRING {
    let mut hasher = DefaultHasher::new();
    folder.hash(&mut hasher);
    format!("{:016x}", hasher.finish()).into()
}

/// Folder names can hold characters that mean something in XML.
fn escape(text: &str) -> String {
    let mut escaped = String::new();
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            c if c.is_control() => escaped.push(' '),
            c => escaped.push(c),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_a_notification_from_any_folder_name() {
        let folder = Path::new(r"C:\code\R&D <new>");
        let title = "R&D <new> has a saved .env";
        let toast = build(folder, title, "1 value\nlast changed today", true).unwrap();
        let content = toast.Content().unwrap();
        let texts = content.GetElementsByTagName(&"text".into()).unwrap();
        assert_eq!(texts.Item(0).unwrap().InnerText().unwrap(), title);
        let buttons = content.GetElementsByTagName(&"action".into()).unwrap();
        assert_eq!(buttons.Length().unwrap(), 1);
        assert_eq!(toast.Tag().unwrap().len(), 16);
        build(folder, title, "", false).unwrap();
    }
}
