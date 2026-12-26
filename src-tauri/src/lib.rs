mod commands;
mod copies;
mod crypto;
mod editors;
mod engine;
mod env_file;
mod error;
mod export;
mod git;
mod history;
mod import;
mod lock;
mod mac;
mod notifications;
mod restore;
mod scanner;
mod socket;
mod store;
mod view;

use std::path::PathBuf;

use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};

use commands::Vault;
use engine::{Engine, News};
use socket::Sessions;

/// Debug builds keep their own data, so trying things out never touches the real vault.
fn data_dir(app: &AppHandle) -> tauri::Result<PathBuf> {
    if cfg!(debug_assertions) {
        if let Some(dir) = std::env::var_os("ENV_MANAGER_DATA_DIR") {
            return Ok(dir.into());
        }
        return Ok(app.path().app_data_dir()?.join("dev"));
    }
    app.path().app_data_dir()
}

pub fn run() {
    mac::leave_typing_alone();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let handle = app.handle().clone();
            app.manage(Sessions::default());
            notifications::start(&handle);
            let on_news = Box::new({
                let handle = handle.clone();
                move |news| match news {
                    News::Changed => drop(handle.emit("projects-changed", ())),
                    News::Offer(offer) => socket::deliver(&handle, offer),
                }
            });
            let data_dir = data_dir(&handle)?;
            app.manage(Vault::new(Engine::open(&data_dir, on_news)));
            socket::listen(handle.clone(), &data_dir.join("editor.sock"));
            commands::lock_when_idle(handle.clone());
            mac::on_screen_lock({
                let handle = handle.clone();
                move || commands::lock_now(&handle)
            });
            // At login it only has to collect, so it stays out of the way until someone opens it.
            if !mac::opened_at_login() {
                commands::show_window(&handle);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the window keeps the app collecting in the background, as Mac apps do.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
                commands::lock_now(window.app_handle());
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::unlock,
            commands::lock,
            commands::note_activity,
            commands::overview,
            commands::project,
            commands::reveal_value,
            commands::copy_value,
            commands::copy_file,
            commands::history,
            commands::set_allowed_empty,
            commands::duplicate_file,
            commands::reveal_file,
            commands::save_copy,
            commands::reveal_draft,
            commands::save_draft,
            commands::delete_files,
            commands::delete_project,
            commands::export_file,
            commands::export_env,
            commands::pick_export,
            commands::import_export,
            commands::decrypt_export,
            commands::add_folder,
            commands::remove_folder,
            commands::restore,
            commands::exclude_project,
            commands::exclude_folder,
            commands::include_folder,
            commands::editors,
            commands::connect_editors,
            commands::login_item,
            commands::set_login_item,
            commands::open_repository,
            commands::show_in_finder
        ])
        .build(tauri::generate_context!())
        .expect("the app could not start")
        .run(|app, event| match event {
            RunEvent::Reopen { .. } => commands::show_window(app),
            RunEvent::Exit => mac::clear_copied_secret(None),
            _ => {}
        });
}
