//! Everything the window can ask for.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State, Wry};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder, FilePath};
use tauri_plugin_opener::OpenerExt;
use zeroize::Zeroizing;

use crate::editors::{self, Access};
use crate::engine::{Engine, now_ms};
use crate::error::{Error, Result};
use crate::export::{self, ExportFile, ExportProject};
use crate::history::HistoryEntry;
use crate::import::Imported;
use crate::lock::Lock;
use crate::notifications;
use crate::restore::Offer;
use crate::socket::Sessions;
use crate::store::{Project, Store};
use crate::system::{self, LoginItem};
use crate::view::{FileView, missing_count, split};

const CLIPBOARD_TIME: Duration = Duration::from_secs(60);
const IDLE_CHECK: Duration = Duration::from_secs(10);

pub struct Vault {
    /// Holds the reason instead when the vault can't be opened, so the window can show it.
    engine: std::result::Result<Engine, String>,
    lock: Lock,
    /// The export that was chosen last, in the system dialog.
    export: Mutex<Option<PathBuf>>,
}

impl Vault {
    pub fn new(engine: Result<Engine>) -> Self {
        let has_data = |e: &Engine| !e.store().is_empty().unwrap_or(false);
        // Nothing saved yet means nothing to protect, so the first run starts open.
        let locked = engine.as_ref().is_ok_and(has_data);
        Vault {
            engine: engine.map_err(|e| e.to_string()),
            lock: Lock::new(locked, now_ms()),
            export: Mutex::default(),
        }
    }

    /// For work that goes on while locked. What it leads to must never show a saved value.
    pub fn engine(&self) -> Result<&Engine> {
        let engine = self.engine.as_ref();
        engine.map_err(|reason| Error::Unavailable(reason.clone()))
    }

    /// The only way for the window to reach saved data.
    fn unlocked(&self) -> Result<&Engine> {
        let engine = self.engine()?;
        if self.lock.is_locked() {
            return Err(Error::Locked);
        }
        Ok(engine)
    }

    fn export(&self) -> MutexGuard<'_, Option<PathBuf>> {
        self.export.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The export that was chosen, decrypted if it has to be.
    fn read_export(&self, passphrase: Option<String>) -> Result<Zeroizing<Vec<u8>>> {
        let passphrase = Zeroizing::new(passphrase.unwrap_or_default());
        let path = self.export().clone().ok_or(Error::NotAnExport)?;
        let file = Zeroizing::new(std::fs::read(path)?);
        match export::is_encrypted(&file)? {
            true => export::decrypt(&file, &passphrase),
            false => Ok(file),
        }
    }
}

/// Locks, also when in doubt. Only an empty vault stays open, as there is nothing to protect.
/// The window hears about it every time, because it may ask again after a new reason to lock.
pub fn lock_now(app: &AppHandle) {
    let vault = app.state::<Vault>();
    let is_empty = vault.engine().and_then(|e| e.store().is_empty());
    if !matches!(is_empty, Ok(true)) {
        vault.lock.lock();
        let _ = app.emit("locked", ());
    }
}

pub fn lock_when_idle(app: AppHandle) {
    thread::spawn(move || {
        loop {
            thread::sleep(IDLE_CHECK);
            let lock = &app.state::<Vault>().lock;
            if !lock.is_locked() && lock.is_idle(now_ms()) {
                lock_now(&app);
            }
        }
    });
}

#[derive(Serialize)]
struct Folder {
    path: PathBuf,
    label: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    folders: Vec<Folder>,
    projects: Vec<Summary>,
    excluded: Vec<Folder>,
    /// Projects outside those folders, collected because they were opened in an editor.
    outside: usize,
    connected_editors: Vec<String>,
    waiting_editors: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Summary {
    id: i64,
    name: String,
    location: String,
    host: &'static str,
    updated_at: i64,
    on_disk: bool,
    excluded: bool,
    watched: bool,
    missing: usize,
    /// Key names, for searching.
    keys: Vec<String>,
}

#[derive(Serialize)]
pub struct Detail {
    #[serde(flatten)]
    summary: Summary,
    repository: Option<String>,
    folder: String,
    files: Vec<FileView>,
    restore: Option<Restorable>,
}

/// Saved env files that the project's folder doesn't have.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Restorable {
    files: Vec<String>,
    values: usize,
    updated_at: i64,
    /// The other clone they come from, if it isn't this one.
    from: Option<String>,
}

impl From<Offer> for Restorable {
    fn from(offer: Offer) -> Self {
        Restorable {
            files: offer.files,
            values: offer.values,
            updated_at: offer.updated_at,
            from: offer.from.as_deref().map(shorten),
        }
    }
}

#[derive(Serialize)]
pub struct EditorView {
    app: String,
    name: String,
    extension: bool,
    /// Nothing when it was never connected.
    access: Option<Access>,
    connected: bool,
}

impl Summary {
    fn new(project: &Project) -> Self {
        let remote = project.remote.as_ref();
        let owner = remote.and_then(|r| r.as_str().rsplit_once('/'));
        let mut keys: Vec<String> = Vec::new();
        for key in project.files.iter().flat_map(|f| &f.keys) {
            if !keys.contains(&key.key) {
                keys.push(key.key.clone());
            }
        }
        Summary {
            id: project.id,
            name: project_name(&project.path),
            location: owner.map_or_else(|| shorten(&project.path), |(owner, _)| owner.to_string()),
            host: match remote.map(|r| r.host()) {
                None => "none",
                Some(host) if host.contains("github") => "github",
                Some(host) if host.contains("gitlab") => "gitlab",
                Some(_) => "other",
            },
            updated_at: project.updated_at,
            on_disk: project.on_disk,
            excluded: project.excluded,
            watched: project.watched,
            missing: missing_count(&project.files),
            keys,
        }
    }
}

pub fn project_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// For the window. `/Users/me/code` reads better as `~/code`, except on Windows, where nobody
/// writes it like that.
fn shorten(path: &Path) -> String {
    match cfg!(windows) {
        true => path.display().to_string(),
        false => portable(path),
    }
}

/// For exports: `~/code/shop` on every system, so it can be found again on another computer.
fn portable(path: &Path) -> String {
    let home = std::env::home_dir();
    let Some(inside) = home.and_then(|h| path.strip_prefix(h).ok()) else {
        return path.display().to_string();
    };
    let parts = inside.iter().map(|part| part.to_string_lossy());
    format!("~/{}", parts.collect::<Vec<_>>().join("/"))
}

/// Returns whether this opened the app. Nothing happens when the person cancels, or while the
/// window is hidden: after opening at login, nobody is there who asked for anything.
#[tauri::command(async)]
pub fn unlock(app: AppHandle, vault: State<Vault>) -> Result<bool> {
    let window = app.get_webview_window("main");
    if !window.is_some_and(|w| w.is_visible().unwrap_or(true)) {
        return Ok(false);
    }
    let Ok(_asking) = vault.lock.asking.try_lock() else {
        return Ok(false);
    };
    let opened =
        vault.lock.is_locked() && system::confirm_identity(&app, "open your saved env files")?;
    if opened {
        vault.lock.unlock(now_ms());
    }
    Ok(opened)
}

#[tauri::command(async)]
pub fn lock(app: AppHandle) {
    lock_now(&app);
}

#[tauri::command(async)]
pub fn note_activity(vault: State<Vault>) {
    vault.lock.used(now_ms());
}

/// Nothing while locked.
#[tauri::command(async)]
pub fn overview(vault: State<Vault>, sessions: State<Sessions>) -> Result<Option<Overview>> {
    list_projects(&vault, &sessions)
}

pub fn list_projects(vault: &Vault, sessions: &Sessions) -> Result<Option<Overview>> {
    // Before the store, see `Sessions::all`.
    let connected = sessions.connected();
    let store = match vault.unlocked() {
        Err(Error::Locked) => return Ok(None),
        engine => engine?.store(),
    };
    let folder = |path: PathBuf| Folder {
        label: shorten(&path),
        path,
    };
    let names = |mut apps: Vec<String>| {
        apps.sort();
        apps.dedup();
        apps.iter()
            .map(|app| system::editors::name(Path::new(app)))
            .collect()
    };
    let (outside, chosen): (Vec<_>, Vec<_>) =
        store.folders()?.into_iter().partition(|f| f.from_editor);
    let projects = store.projects()?;
    let is_project = |path: &Path| projects.iter().any(|p| p.path == path);
    let mut waiting = store.known_editors()?;
    waiting.retain(|(_, access)| *access == Access::Waiting);
    Ok(Some(Overview {
        folders: chosen.into_iter().map(|f| folder(f.path)).collect(),
        outside: outside.iter().filter(|f| is_project(&f.path)).count(),
        excluded: store.excluded()?.into_iter().map(folder).collect(),
        connected_editors: names(connected),
        waiting_editors: names(waiting.into_iter().map(|(app, _)| app).collect()),
        projects: projects.iter().map(Summary::new).collect(),
    }))
}

#[tauri::command(async)]
pub fn project(vault: State<Vault>, id: i64) -> Result<Detail> {
    let store = vault.unlocked()?.store();
    let project = store.project(id)?;
    Ok(Detail {
        restore: store.offer(id)?.map(Restorable::from),
        summary: Summary::new(&project),
        repository: project.remote.map(|r| r.as_str().to_string()),
        folder: shorten(&project.path),
        files: project.files,
    })
}

#[tauri::command(async)]
pub fn reveal_value(
    vault: State<Vault>,
    id: i64,
    file: &str,
    key: &str,
    version: Option<i64>,
) -> Result<String> {
    let value = vault.unlocked()?.store().value(id, file, key, version)?;
    Ok(value.to_string())
}

/// Goes straight to the clipboard, so the value never passes through the window.
#[tauri::command(async)]
pub fn copy_value(
    vault: State<Vault>,
    id: i64,
    file: &str,
    key: &str,
    version: Option<i64>,
) -> Result<()> {
    let value = vault.unlocked()?.store().value(id, file, key, version)?;
    copy_for_a_minute(&value)
}

/// Copies everything in one env file, ready to paste into another one.
#[tauri::command(async)]
pub fn copy_file(vault: State<Vault>, id: i64, file: &str) -> Result<()> {
    let text = vault.unlocked()?.store().file_text(id, file)?;
    copy_for_a_minute(&text)
}

fn copy_for_a_minute(secret: &str) -> Result<()> {
    let copy = system::copy_secret(secret)?;
    thread::spawn(move || {
        system::sleep_on_time(CLIPBOARD_TIME);
        system::clear_copied_secret(Some(copy));
    });
    Ok(())
}

#[tauri::command(async)]
pub fn history(vault: State<Vault>, id: i64, file: &str) -> Result<Vec<HistoryEntry>> {
    vault.unlocked()?.store().history(id, file)
}

#[tauri::command(async)]
pub fn set_allowed_empty(
    vault: State<Vault>,
    id: i64,
    file: &str,
    key: &str,
    allow: bool,
) -> Result<()> {
    let store = vault.unlocked()?.store();
    store.set_allowed_empty(id, file, key, allow)
}

/// Exports one project, or all of them. Returns where it went, or nothing after a cancel.
#[tauri::command(async)]
pub fn export_env(
    app: AppHandle,
    vault: State<Vault>,
    id: Option<i64>,
    passphrase: Option<String>,
) -> Result<Option<String>> {
    let passphrase = passphrase.map(Zeroizing::new);
    let engine = vault.unlocked()?;
    if let Some(passphrase) = &passphrase {
        export::check_passphrase(passphrase)?;
    }
    let (file_name, json) = collect(&engine.store(), id)?;

    // One file with everything in it deserves a second look at who is asking.
    if !confirm(&app, &vault, "export your env files")? {
        return Ok(None);
    }
    let bytes = match &passphrase {
        Some(passphrase) => Zeroizing::new(export::encrypt(&json, passphrase)?),
        None => json,
    };
    save(&app, &vault, &file_name, &bytes)
}

/// The suggested file name and the JSON for one project, or for all of them.
fn collect(store: &Store, id: Option<i64>) -> Result<(String, Zeroizing<Vec<u8>>)> {
    let projects = match id {
        Some(id) => vec![store.project(id)?],
        None => store.projects()?,
    };
    let file_name = match id {
        Some(_) => format!("{}-env.json", project_name(&projects[0].path)),
        None => "environment-manager-export.json".to_string(),
    };
    let mut exported = Vec::new();
    for project in projects {
        let files = store.files_with_values(project.id)?;
        if files.is_empty() {
            continue;
        }
        exported.push(ExportProject {
            name: project_name(&project.path),
            repository: project.remote.map(|r| r.web_url()),
            folder: portable(&project.path),
            files: files
                .iter()
                .map(|file| ExportFile {
                    path: file.rel_path.clone(),
                    updated_at: export::date(file.updated_at),
                    copy: file.copy,
                    values: file.entries(),
                    text: Some(file.text().to_string()),
                })
                .collect(),
        });
    }
    Ok((file_name, export::to_json(exported, now_ms())?))
}

/// Makes a copy that is saved only in this app, and returns its path.
#[tauri::command(async)]
pub fn duplicate_file(vault: State<Vault>, id: i64, file: &str, name: &str) -> Result<String> {
    let mut store = vault.unlocked()?.store();
    store.duplicate(id, file, name, now_ms())
}

/// The whole text, for editing.
#[tauri::command(async)]
pub fn reveal_file(vault: State<Vault>, id: i64, file: &str) -> Result<String> {
    Ok(vault.unlocked()?.store().file_text(id, file)?.to_string())
}

#[tauri::command(async)]
pub fn save_copy(vault: State<Vault>, id: i64, file: &str, text: String) -> Result<()> {
    let text = Zeroizing::new(text);
    let mut store = vault.unlocked()?.store();
    store.save_copy(id, file, &text, now_ms())
}

/// Edits that weren't saved before the app was closed.
#[tauri::command(async)]
pub fn reveal_draft(vault: State<Vault>, id: i64, file: &str) -> Result<Option<String>> {
    let draft = vault.unlocked()?.store().draft(id, file)?;
    Ok(draft.map(|text| text.to_string()))
}

/// Also works while locked, so the last edits before that aren't lost. It gives nothing out.
#[tauri::command(async)]
pub fn save_draft(vault: State<Vault>, id: i64, file: &str, text: Option<String>) -> Result<()> {
    let text = text.map(Zeroizing::new);
    let text = text.as_ref().map(|text| text.as_str());
    vault.engine()?.store().save_draft(id, file, text)
}

#[tauri::command(async)]
pub fn delete_files(vault: State<Vault>, id: i64, files: Vec<String>) -> Result<()> {
    vault.unlocked()?.store().delete_files(id, &files)
}

#[tauri::command(async)]
pub fn delete_project(vault: State<Vault>, id: i64) -> Result<()> {
    vault.unlocked()?.forget(id)
}

/// Saves one env file as it is, for tools that take one. Returns where it went, or nothing after a
/// cancel.
#[tauri::command(async)]
pub fn export_file(
    app: AppHandle,
    vault: State<Vault>,
    id: i64,
    file: &str,
) -> Result<Option<String>> {
    let (folder, text) = {
        let store = vault.unlocked()?.store();
        (store.project(id)?.path, store.file_text(id, file)?)
    };
    if !confirm(&app, &vault, "export this env file")? {
        return Ok(None);
    }
    save(&app, &vault, &file_name(&folder, file), text.as_bytes())
}

/// `shop-production.env`. Without a dot in front, so file managers and upload dialogs show it.
fn file_name(folder: &Path, file: &str) -> String {
    let name = split(file).1.trim_start_matches(".env").to_lowercase();
    let words = name.split(|c: char| !c.is_alphanumeric());
    let mut parts = vec![project_name(folder)];
    parts.extend(words.filter(|w| !w.is_empty()).map(str::to_string));
    format!("{}.env", parts.join("-"))
}

#[derive(Serialize)]
pub struct PickedExport {
    name: String,
    encrypted: bool,
}

/// Lets the user choose an exported file. The commands after this one work with that file.
#[tauri::command(async)]
pub fn pick_export(app: AppHandle, vault: State<Vault>) -> Result<Option<PickedExport>> {
    vault.unlocked()?;
    let picking = dialog(&app).add_filter("JSON", &["json"]);
    let Some(picked) = picking.blocking_pick_file() else {
        return Ok(None);
    };
    vault.lock.used(now_ms());
    let path = local_path(picked)?;
    let encrypted = export::is_encrypted(&std::fs::read(&path)?)?;
    let name = project_name(&path);
    *vault.export() = Some(path);
    Ok(Some(PickedExport { name, encrypted }))
}

/// Adds what is in the chosen export to this app. Nothing is written to any project's folder.
#[tauri::command(async)]
pub fn import_export(vault: State<Vault>, passphrase: Option<String>) -> Result<Imported> {
    let engine = vault.unlocked()?;
    let json = vault.read_export(passphrase)?;
    engine.import(&export::read(&json)?)
}

/// Turns the chosen export back into readable JSON.
#[tauri::command(async)]
pub fn decrypt_export(
    app: AppHandle,
    vault: State<Vault>,
    passphrase: Option<String>,
) -> Result<Option<String>> {
    vault.unlocked()?;
    let json = vault.read_export(passphrase)?;
    let path = vault.export().clone().unwrap_or_default();
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    save(&app, &vault, &format!("{stem}-readable.json"), &json)
}

/// A system dialog for files or folders. On Windows it has to belong to the window, or it can end up
/// behind it. On macOS that would turn it into a sheet.
fn dialog(app: &AppHandle) -> FileDialogBuilder<Wry> {
    let dialog = app.dialog().file();
    match app.get_webview_window("main") {
        Some(window) if cfg!(windows) => dialog.set_parent(&window),
        _ => dialog,
    }
}

fn local_path(picked: FilePath) -> Result<PathBuf> {
    picked.into_path().map_err(|_| Error::NotLocal)
}

fn confirm(app: &AppHandle, vault: &Vault, reason: &str) -> Result<bool> {
    let Ok(_asking) = vault.lock.asking.try_lock() else {
        return Ok(false);
    };
    let confirmed = system::confirm_identity(app, reason)?;
    vault.lock.used(now_ms());
    Ok(confirmed)
}

fn save(app: &AppHandle, vault: &Vault, file_name: &str, bytes: &[u8]) -> Result<Option<String>> {
    let saving = dialog(app).set_file_name(file_name);
    let Some(picked) = saving.blocking_save_file() else {
        return Ok(None);
    };
    // The app may have locked while the dialog was open.
    vault.unlocked()?;
    let path = local_path(picked)?;
    export::write_private(&path, bytes)?;
    Ok(Some(shorten(&path)))
}

/// The folder comes from the system dialog, never from the window's own code.
#[tauri::command(async)]
pub fn add_folder(app: AppHandle, vault: State<Vault>) -> Result<()> {
    let engine = vault.unlocked()?;
    let Some(picked) = dialog(&app).blocking_pick_folder() else {
        return Ok(());
    };
    let _ = app.emit("scan-started", ());
    vault.lock.used(now_ms());
    engine.add_folder(&local_path(picked)?)?;
    notifications::ask_permission();
    Ok(())
}

#[tauri::command(async)]
pub fn remove_folder(vault: State<Vault>, path: PathBuf) -> Result<()> {
    vault.unlocked()?.remove_folder(&path)
}

/// Writes saved env files to the project's folder, and returns which ones.
#[tauri::command(async)]
pub fn restore(vault: State<Vault>, id: i64) -> Result<Vec<String>> {
    let engine = vault.unlocked()?;
    let folder = engine.store().project(id)?.path;
    let written = engine.restore(id)?;
    notifications::withdraw(&folder);
    Ok(written)
}

/// The same, asked for by a notification or an editor. The click there is the user's yes, but with
/// the app locked it first makes sure who clicked. Returns nothing after a cancel.
pub fn restore_for_outside(app: &AppHandle, folder: &Path) -> Result<Option<Vec<String>>> {
    let vault = app.state::<Vault>();
    let engine = vault.engine()?;
    let offer = engine.store().offer_for_folder(folder)?;
    let offer = offer.ok_or(Error::NothingToRestore)?;
    if vault.lock.is_locked() {
        let files = match offer.files.as_slice() {
            [file] => file,
            _ => "env files",
        };
        let reason = format!("restore {files} to {}", project_name(folder));
        if !confirm(app, &vault, &reason)? {
            return Ok(None);
        }
    }
    let written = engine.restore(offer.project)?;
    let _ = app.emit("projects-changed", ());
    Ok(Some(written))
}

/// Never reads the project's folder again. With `forget`, also deletes what was saved from it.
#[tauri::command(async)]
pub fn exclude_project(vault: State<Vault>, id: i64, forget: bool) -> Result<()> {
    let engine = vault.unlocked()?;
    let folder = engine.store().project(id)?.path;
    engine.exclude(&folder, forget.then_some(id))
}

#[tauri::command(async)]
pub fn exclude_folder(app: AppHandle, vault: State<Vault>) -> Result<()> {
    let engine = vault.unlocked()?;
    let Some(picked) = dialog(&app).blocking_pick_folder() else {
        return Ok(());
    };
    vault.lock.used(now_ms());
    engine.exclude(&local_path(picked)?, None)
}

#[tauri::command(async)]
pub fn include_folder(vault: State<Vault>, path: PathBuf) -> Result<()> {
    vault.unlocked()?.include(&path)
}

#[tauri::command(async)]
pub fn login_item() -> LoginItem {
    system::login_item()
}

#[tauri::command(async)]
pub fn set_login_item(on: bool) -> Result<LoginItem> {
    system::set_login_item(on)
}

/// Editors on this computer, and any other that has asked to connect.
#[tauri::command(async)]
pub fn editors(vault: State<Vault>, sessions: State<Sessions>) -> Result<Vec<EditorView>> {
    let known = vault.unlocked()?.store().known_editors()?;
    let connected = sessions.connected();
    let view = |app: String, name: String, extension: bool| EditorView {
        name,
        extension,
        access: known.iter().find(|(k, _)| *k == app).map(|(_, a)| *a),
        connected: connected.contains(&app),
        app,
    };
    let installed = editors::installed().into_iter();
    let mut views: Vec<EditorView> = installed
        .map(|e| view(e.app.to_string_lossy().into(), e.name, e.command.is_some()))
        .collect();
    for (app, access) in &known {
        if *access != Access::Refused && !views.iter().any(|listed| listed.app == *app) {
            let name = system::editors::name(Path::new(app));
            views.push(view(app.clone(), name, true));
        }
    }
    Ok(views)
}

/// Makes these the only connected editors. New ones get the extension installed first.
#[tauri::command(async)]
pub fn connect_editors(
    app: AppHandle,
    vault: State<Vault>,
    sessions: State<Sessions>,
    apps: Vec<String>,
) -> Result<()> {
    let engine = vault.unlocked()?;
    let known: HashMap<_, _> = engine.store().known_editors()?.into_iter().collect();
    let installed = editors::installed();
    let package = app.path().resource_dir()?.join("env-manager.vsix");
    let mut failure = None;
    for app in known.keys().filter(|app| !apps.contains(app)) {
        engine.store().refuse_editor(app)?;
    }
    for app in &apps {
        let is_running = matches!(known.get(app), Some(Access::Allowed | Access::Waiting));
        if !is_running {
            let editor = installed.iter().find(|e| e.app == Path::new(app));
            let result = editors::install_extension(editor.ok_or(Error::NotFound)?, &package);
            if let Err(e) = result {
                failure = Some(e);
                continue;
            }
        }
        engine.store().allow_editor(app)?;
    }
    vault.lock.used(now_ms());
    sessions.refresh_access(|app, token| engine.store().editor_access(app, token));
    failure.map_or(Ok(()), Err)
}

/// Brings the window up with one project, for a click on its notification.
pub fn show_project(app: &AppHandle, folder: &Path) {
    show_window(app);
    let vault = app.state::<Vault>();
    if let Ok(engine) = vault.engine()
        && let Ok(Some(id)) = engine.store().project_id(folder)
    {
        let _ = app.emit("show-project", id);
    }
}

pub fn show_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let was_hidden = !window.is_visible().unwrap_or(true);
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        if was_hidden {
            let _ = app.emit("window-reopened", ());
        }
    }
}

#[tauri::command(async)]
pub fn open_repository(app: AppHandle, vault: State<Vault>, id: i64) -> Result<()> {
    let project = vault.unlocked()?.store().project(id)?;
    if let Some(remote) = project.remote {
        app.opener().open_url(remote.web_url(), None::<&str>)?;
    }
    Ok(())
}

#[tauri::command(async)]
pub fn show_in_folder(app: AppHandle, vault: State<Vault>, id: i64) -> Result<()> {
    let project = vault.unlocked()?.store().project(id)?;
    Ok(app.opener().reveal_item_in_dir(project.path)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A vault that has collected two made-up projects, one of them without an env file yet.
    fn vault(dir: &Path) -> Vault {
        let code = dunce::canonicalize(dir).unwrap().join("code");
        fs::create_dir_all(code.join("shop/.git")).unwrap();
        fs::create_dir_all(code.join("fresh/.git")).unwrap();
        fs::write(code.join("shop/.env"), "B_TOKEN=s3cret\nA_EMPTY=").unwrap();
        fs::write(code.join("shop/.env.example"), "B_TOKEN=").unwrap();
        fs::write(code.join("fresh/.env.example"), "KEY=").unwrap();
        let engine = Engine::open(&dir.join("data"), Box::new(|_| {})).unwrap();
        engine.add_folder(&code).unwrap();
        Vault::new(Ok(engine))
    }

    #[test]
    fn starts_locked_only_when_something_is_saved_and_then_gives_nothing_out() {
        let dir = tempfile::tempdir().unwrap();
        let empty = Engine::open(&dir.path().join("empty"), Box::new(|_| {}));
        assert!(Vault::new(empty).unlocked().is_ok());

        let vault = vault(dir.path());
        assert!(matches!(vault.unlocked(), Err(Error::Locked)));
        vault.lock.unlock(0);
        assert!(vault.unlocked().is_ok());

        let broken = Vault::new(Err(Error::KeyMissing));
        assert!(matches!(broken.unlocked(), Err(Error::Unavailable(_))));
    }

    #[test]
    fn exported_files_get_a_name_that_is_not_hidden() {
        let name = |file| file_name(Path::new("/code/shop"), file);
        assert_eq!(name("Production"), "shop-production.env");
        assert_eq!(name("web/Staging  2"), "shop-staging-2.env");
        assert_eq!(name(".env"), "shop.env");
        assert_eq!(name("web/.env.local"), "shop-local.env");
    }

    #[test]
    fn exports_what_is_saved_and_opens_it_again() {
        let dir = tempfile::tempdir().unwrap();
        let vault = vault(dir.path());
        vault.lock.unlock(0);
        let store = vault.unlocked().unwrap().store();

        let (file_name, json) = collect(&store, None).unwrap();
        assert_eq!(file_name, "environment-manager-export.json");
        let path = dir.path().join(file_name);
        export::write_private(&path, &export::encrypt(&json, "sample phrase").unwrap()).unwrap();
        let opened = export::decrypt(&fs::read(&path).unwrap(), "sample phrase").unwrap();
        let value: serde_json::Value = serde_json::from_slice(&opened).unwrap();
        let projects = value["projects"].as_array().unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0]["name"], "shop");
        assert_eq!(projects[0]["files"].as_array().unwrap().len(), 1);
        let values = serde_json::json!({ "B_TOKEN": "s3cret", "A_EMPTY": "" });
        assert_eq!(projects[0]["files"][0]["values"], values);
        drop(store);

        // An app without any data takes it all over, and finds nothing new the second time.
        let empty = Engine::open(&dir.path().join("new"), Box::new(|_| {})).unwrap();
        let new = Vault::new(Ok(empty));
        *new.export() = Some(path);
        let wrong = new.read_export(Some("another phrase".into()));
        assert!(matches!(wrong, Err(Error::WrongPassphrase)));
        let engine = new.unlocked().unwrap();
        for files in [1, 0] {
            let json = new.read_export(Some("sample phrase".into())).unwrap();
            let imported = engine.import(&export::read(&json).unwrap()).unwrap();
            assert_eq!((imported.files, imported.kept), (files, 0));
        }
        let project = engine.store().projects().unwrap().remove(0);
        let text = engine.store().file_text(project.id, ".env").unwrap();
        assert_eq!(text.as_str(), "B_TOKEN=s3cret\nA_EMPTY=");
        let store = vault.unlocked().unwrap().store();

        let id = |name: &str| {
            let projects = store.projects().unwrap();
            projects.iter().find(|p| p.path.ends_with(name)).unwrap().id
        };
        assert_eq!(
            collect(&store, Some(id("shop"))).unwrap().0,
            "shop-env.json"
        );
        let nothing = collect(&store, Some(id("fresh")));
        assert!(matches!(nothing, Err(Error::NothingToExport)));
    }
}
