//! The parts of Windows that Tauri doesn't cover: Windows Hello, screen locking, opening at login,
//! and an icon in the taskbar's corner to come back to.

mod clipboard;
pub mod editors;
mod identity;
pub mod key_store;
pub mod notifications;
mod pipe;
mod security;

use std::cell::RefCell;
use std::io;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App, Builder, WebviewWindowBuilder, Wry};
use time::{OffsetDateTime, UtcOffset};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WIN32_ERROR, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
};
use windows::Win32::UI::Shell::{SetCurrentProcessExplicitAppUserModelID, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassW,
    SW_SHOWNORMAL, WINDOW_EX_STYLE, WINDOW_STYLE, WM_WTSSESSION_CHANGE, WNDCLASSW,
    WTS_CONSOLE_DISCONNECT, WTS_REMOTE_DISCONNECT, WTS_SESSION_LOCK,
};
use windows::core::{HSTRING, w};
use windows_registry::CURRENT_USER;

use super::LoginItem;
use crate::commands::show_window;
use crate::engine::now_ms;
use crate::error::{Error, Result};

pub use clipboard::{clear_copied_secret, copy_secret};
pub use identity::confirm_identity;
pub use pipe::{Listener, Stream};
pub use security::{create_private, create_private_dir};

/// How the app talks about this system.
pub const SYSTEM: &str = "Windows";
pub const COMPUTER: &str = "PC";
pub const KEY_STORE: &str = "the Windows Credential Manager";

/// Ties the app to its shortcut in the Start menu, where the installer writes the same.
const APP_ID: &str = "com.bhagaskuro.envmanager";

/// What Windows starts at login, by name. The uninstaller removes it under this name.
const STARTUP: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// What the user switched off in Settings or the Task Manager.
const STARTUP_ANSWERS: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const STARTUP_NAME: &str = "Environment Manager";
const AT_LOGIN: &str = "--at-login";

/// Starting the app again shows the window of the one that is running. Debug builds keep to
/// themselves, so they can run next to the real app.
pub fn prepare(builder: Builder<Wry>) -> Builder<Wry> {
    if cfg!(debug_assertions) {
        return builder;
    }
    let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(APP_ID)) };
    builder.plugin(tauri_plugin_single_instance::init(|app, arguments, _| {
        if !arguments.iter().any(|argument| argument == AT_LOGIN) {
            show_window(app);
        }
    }))
}

pub fn setup(app: &App) -> tauri::Result<()> {
    if let Some(config) = app.config().app.windows.first() {
        // F5 would load the page again and lose what wasn't saved, and Edge would remember what is
        // typed into fields.
        WebviewWindowBuilder::from_config(app, config)?
            .browser_accelerator_keys(cfg!(debug_assertions))
            .general_autofill_enabled(false)
            .build()?;
    }
    if let Err(e) = add_icon(app) {
        eprintln!("no icon in the taskbar: {e}");
    }
    Ok(())
}

/// The icon in the corner of the taskbar. Without it, nothing would show that the app still
/// collects after its window is closed.
fn add_icon(app: &App) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Environment Manager", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let mut icon = TrayIconBuilder::new()
        .tooltip("Environment Manager")
        .menu(&Menu::with_items(app, &[&open, &quit])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_window(app),
            _ => app.exit(0),
        })
        .on_tray_icon_event(|icon, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_window(icon.app_handle());
            }
        });
    if let Some(image) = app.default_window_icon() {
        icon = icon.icon(image.clone());
    }
    icon.build(app)?;
    Ok(())
}

thread_local! {
    static ON_LOCK: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Calls back each time the screen locks or another user takes over, for as long as the app runs.
pub fn on_screen_lock(callback: impl Fn() + Send + 'static) {
    thread::spawn(move || {
        ON_LOCK.set(Some(Box::new(callback)));
        if let Err(e) = watch_session() {
            eprintln!("not noticing when the screen locks: {e}");
        }
    });
}

/// Windows only tells windows about this, so here is one that is never shown.
fn watch_session() -> windows::core::Result<()> {
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: GetModuleHandleW(None)?.into(),
            lpszClassName: w!("EnvManagerSession"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class.lpszClassName,
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(class.hInstance),
            None,
        )?;
        WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION)?;
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
    Ok(())
}

extern "system" fn on_message(window: HWND, message: u32, what: WPARAM, more: LPARAM) -> LRESULT {
    let is_leaving = [
        WTS_SESSION_LOCK,
        WTS_CONSOLE_DISCONNECT,
        WTS_REMOTE_DISCONNECT,
    ];
    if message == WM_WTSSESSION_CHANGE && is_leaving.contains(&(what.0 as u32)) {
        ON_LOCK.with_borrow(|callback| {
            if let Some(callback) = callback {
                callback();
            }
        });
    }
    unsafe { DefWindowProcW(window, message, what, more) }
}

pub fn login_item() -> LoginItem {
    if cfg!(debug_assertions) {
        return LoginItem::Unavailable;
    }
    read_login_item(STARTUP, STARTUP_ANSWERS)
}

fn read_login_item(startup: &str, answers: &str) -> LoginItem {
    let is_listed = CURRENT_USER
        .open(startup)
        .and_then(|list| list.get_string(STARTUP_NAME))
        .is_ok();
    if !is_listed {
        return LoginItem::Off;
    }
    let answer = CURRENT_USER
        .open(answers)
        .and_then(|list| list.get_value(STARTUP_NAME));
    // Windows marks what is switched off with an odd first byte, and may have no mark otherwise.
    match answer {
        Ok(answer) if answer.first().is_some_and(|mark| mark % 2 == 1) => LoginItem::Blocked,
        _ => LoginItem::On,
    }
}

pub fn set_login_item(on: bool) -> Result<LoginItem> {
    write_login_item(STARTUP, on).map_err(|e| Error::LoginItem(e.to_string()))?;
    let now = login_item();
    if on && now == LoginItem::Blocked {
        unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                w!("ms-settings:startupapps"),
                None,
                None,
                SW_SHOWNORMAL,
            )
        };
    }
    Ok(now)
}

fn write_login_item(startup: &str, on: bool) -> io::Result<()> {
    let list = CURRENT_USER.create(startup).map_err(to_io)?;
    if on {
        let program = dunce::canonicalize(std::env::current_exe()?)?;
        let command = format!("\"{}\" {AT_LOGIN}", program.display());
        return list.set_string(STARTUP_NAME, command).map_err(to_io);
    }
    match list.get_string(STARTUP_NAME) {
        Ok(_) => list.remove_value(STARTUP_NAME).map_err(to_io),
        Err(_) => Ok(()),
    }
}

pub fn opened_at_login() -> bool {
    std::env::args().any(|argument| argument == AT_LOGIN)
}

pub fn friendly_date(ms: i64) -> String {
    let local = |ms: i64| {
        let time =
            OffsetDateTime::from_unix_timestamp(ms / 1000).unwrap_or(OffsetDateTime::UNIX_EPOCH);
        time.to_offset(UtcOffset::local_offset_at(time).unwrap_or(UtcOffset::UTC))
    };
    let (then, now) = (local(ms), local(now_ms()));
    let day = match (now.date() - then.date()).whole_days() {
        0 => "today".to_string(),
        1 => "yesterday".to_string(),
        _ => {
            let month = then.month().to_string();
            format!("on {} {} {}", then.day(), &month[..3], then.year())
        }
    };
    format!("{day} at {:02}:{:02}", then.hour(), then.minute())
}

/// Editors run extensions in the same program as their windows.
pub fn connected_app(stream: &Stream) -> Option<PathBuf> {
    stream.program()
}

pub fn sleep_on_time(time: Duration) {
    thread::sleep(time);
}

/// Windows errors inside a `windows::core::Error` have their own numbers. This gives the usual ones,
/// which `ErrorKind` is made for.
fn to_io(e: windows::core::Error) -> io::Error {
    match WIN32_ERROR::from_error(&e) {
        Some(code) => io::Error::from_raw_os_error(code.0 as i32),
        None => io::Error::other(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_read_well_in_a_sentence() {
        let now = now_ms();
        assert!(friendly_date(now).starts_with("today at "));
        assert!(friendly_date(now - 24 * 3_600_000).starts_with("yesterday at "));
        assert!(friendly_date(1_734_500_000_000).starts_with("on 18 Dec 2024 at "));
    }

    #[test]
    fn sees_which_program_is_on_the_other_end() {
        let (_editor, ours) = Stream::pair().unwrap();
        let this_program = dunce::canonicalize(std::env::current_exe().unwrap()).unwrap();
        assert_eq!(connected_app(&ours), Some(this_program));
    }

    #[test]
    fn respects_what_the_user_switched_off() {
        let root = format!(
            r"Software\com.bhagaskuro.envmanager.test-{}",
            std::process::id()
        );
        let (startup, answers) = (format!(r"{root}\Run"), format!(r"{root}\Answers"));
        let state = || read_login_item(&startup, &answers);
        assert_eq!(state(), LoginItem::Off);
        write_login_item(&startup, false).unwrap();
        write_login_item(&startup, true).unwrap();
        assert_eq!(state(), LoginItem::On);
        let command = CURRENT_USER
            .open(&startup)
            .unwrap()
            .get_string(STARTUP_NAME)
            .unwrap();
        assert!(command.starts_with('"') && command.ends_with("\" --at-login"));

        let list = CURRENT_USER.create(&answers).unwrap();
        for (mark, expected) in [(3, LoginItem::Blocked), (2, LoginItem::On)] {
            list.set_bytes(STARTUP_NAME, windows_registry::Type::Bytes, &[mark; 12])
                .unwrap();
            assert_eq!(state(), expected);
        }
        write_login_item(&startup, false).unwrap();
        assert_eq!(state(), LoginItem::Off);
        CURRENT_USER.remove_tree(&root).unwrap();
    }
}
