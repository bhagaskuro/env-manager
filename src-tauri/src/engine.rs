//! Keeps the database in step with the chosen folders while the app runs.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use notify::event::{EventKind, ModifyKind};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

use crate::crypto::{Cipher, load_or_create_key};
use crate::env_file::classify;
use crate::error::{Error, Result};
use crate::export::ExportProject;
use crate::git::is_checked_out;
use crate::import::Imported;
use crate::restore::Offer;
use crate::scanner::{covers, is_inside_skipped_dir, is_skipped_dir, project_root, scan};
use crate::store::{Folder, Store};

/// Editors and git write in bursts, so wait for a pause, but not forever.
const QUIET: Duration = Duration::from_millis(500);
const MAX_WAIT: Duration = Duration::from_secs(4);

/// How often, and for how long, to look whether git has finished a clone that is due an offer.
const CLONE_CHECK: Duration = Duration::from_secs(2);
const CLONE_LIMIT: Duration = Duration::from_secs(30 * 60);

pub enum News {
    /// The database has something new to show.
    Changed,
    /// A folder lacks env files that are saved here.
    Offer(Offer),
}

type OnNews = Box<dyn Fn(News) + Send + Sync>;

pub struct Engine {
    shared: Arc<Shared>,
    watcher: Mutex<RecommendedWatcher>,
    wake: Sender<()>,
}

struct Shared {
    store: Mutex<Store>,
    /// One scan at a time, or an older scan could overwrite a newer one.
    scanning: Mutex<()>,
    scope: RwLock<Scope>,
    /// Clones that git was still filling at the last scan.
    unfinished: Mutex<Vec<PathBuf>>,
    on_news: OnNews,
}

/// What the watcher needs to tell useful events from noise, without touching the database.
#[derive(Default)]
struct Scope {
    folders: Vec<PathBuf>,
    excluded: Vec<PathBuf>,
    projects: Vec<PathBuf>,
}

impl Engine {
    pub fn open(data_dir: &Path, on_news: OnNews) -> Result<Engine> {
        create_private_dir(data_dir)?;
        let db_path = data_dir.join("vault.db");
        let key = load_or_create_key(data_dir, db_path.exists())?;
        let store = Store::open(&db_path, Cipher::new(&key))?;
        let folders: Vec<_> = store.folders()?.into_iter().map(|f| f.path).collect();

        let excluded = store.excluded()?;

        let shared = Arc::new(Shared {
            store: Mutex::new(store),
            scanning: Mutex::new(()),
            scope: RwLock::new(Scope {
                folders: folders.clone(),
                excluded,
                projects: Vec::new(),
            }),
            unfinished: Mutex::default(),
            on_news,
        });
        let (wake, woken) = channel();
        let mut watcher = watcher(shared.clone(), wake.clone())?;
        for folder in &folders {
            // An unplugged drive must not keep the app from opening.
            if let Err(e) = watcher.watch(folder, RecursiveMode::Recursive) {
                eprintln!("not watching {}: {e}", folder.display());
            }
        }

        let worker = shared.clone();
        thread::spawn(move || run_worker(&worker, &woken));
        // Catch up on whatever happened while the app was closed.
        let _ = wake.send(());
        Ok(Engine {
            shared,
            watcher: Mutex::new(watcher),
            wake,
        })
    }

    pub fn store(&self) -> MutexGuard<'_, Store> {
        lock(&self.shared.store)
    }

    pub fn add_folder(&self, folder: &Path) -> Result<()> {
        // FSEvents reports real paths, so symlinks such as /tmp have to be resolved first.
        let path = fs::canonicalize(folder)?;
        if is_too_broad(&path) {
            return Err(Error::FolderTooBroad);
        }
        self.watch(Folder {
            path,
            from_editor: false,
        })?;
        self.sync()
    }

    pub fn remove_folder(&self, folder: &Path) -> Result<()> {
        let _ = lock(&self.watcher).unwatch(folder);
        self.store().remove_folder(folder)?;
        self.sync()
    }

    /// Collects from the project that was opened in an editor, wherever it is, and keeps watching
    /// it. Returns the project's folder, or `None` when this isn't a single project.
    pub fn open_project(&self, opened: &Path) -> Result<Option<PathBuf>> {
        let Some(path) = project_root(&fs::canonicalize(opened)?, is_too_broad) else {
            return Ok(None);
        };
        if self.store().is_excluded(&path)? {
            return Ok(None);
        }
        self.watch(Folder {
            path: path.clone(),
            from_editor: true,
        })?;
        self.sync()?;
        Ok(Some(path))
    }

    fn sync(&self) -> Result<()> {
        self.shared.sync()?;
        if !lock(&self.shared.unfinished).is_empty() {
            // The worker may be waiting for changes only. This has it check on the clone too.
            let _ = self.wake.send(());
        }
        Ok(())
    }

    /// Adds a folder unless another one already covers it.
    fn watch(&self, folder: Folder) -> Result<()> {
        let current = self.store().folders()?;
        let is_same = |f: &&Folder| f.path == folder.path;
        let covering = current.iter().filter(|f| !is_same(f));
        if covering.clone().any(|f| covers(&f.path, &folder.path)) {
            return Ok(());
        }
        let mut watcher = lock(&self.watcher);
        // A folder that was away when the app started isn't being watched yet, so start over.
        let _ = watcher.unwatch(&folder.path);
        watcher.watch(&folder.path, RecursiveMode::Recursive)?;
        for inner in covering.filter(|f| covers(&folder.path, &f.path)) {
            let _ = watcher.unwatch(&inner.path);
            self.store().remove_folder(&inner.path)?;
        }
        drop(watcher);
        self.store().add_folder(&folder, now_ms())
    }

    /// Stops reading a folder. With `forget`, also deletes what is saved for that project.
    pub fn exclude(&self, folder: &Path, forget: Option<i64>) -> Result<()> {
        let folder = fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
        if is_too_broad(&folder) {
            return Err(Error::FolderTooBroad);
        }
        {
            // A scan that is already running could bring the project back.
            let _one_at_a_time = lock(&self.shared.scanning);
            let store = self.store();
            store.exclude(&folder, now_ms())?;
            if let Some(project) = forget {
                store.forget(project)?;
            }
        }
        self.sync()
    }

    pub fn include(&self, folder: &Path) -> Result<()> {
        self.store().include(folder)?;
        self.sync()
    }

    /// Deletes what is saved for a project whose folder is gone, or isn't read any more. When the
    /// folder comes back, it is collected like any other.
    pub fn forget(&self, project: i64) -> Result<()> {
        let _one_at_a_time = lock(&self.shared.scanning);
        let store = self.store();
        let folder = store.project_path(project)?;
        if folder.is_dir() && store.is_watched(&folder)? {
            return Err(Error::StillWatched);
        }
        store.forget(project)
    }

    pub fn import(&self, projects: &[ExportProject]) -> Result<Imported> {
        let imported = {
            let _one_at_a_time = lock(&self.shared.scanning);
            self.store().import(projects)?
        };
        self.sync()?;
        Ok(imported)
    }

    /// Writes saved env files to a project's folder. Files that are already there stay as they are.
    pub fn restore(&self, project: i64) -> Result<Vec<String>> {
        let written = self.store().restore(project)?;
        self.sync()?;
        Ok(written)
    }
}

/// The disk itself, the home folder, and everything above it.
fn is_too_broad(folder: &Path) -> bool {
    let home = std::env::home_dir().and_then(|h| fs::canonicalize(h).ok());
    folder.parent().is_none() || home.is_some_and(|h| h.starts_with(folder))
}

impl Shared {
    fn sync(&self) -> Result<bool> {
        let one_at_a_time = lock(&self.scanning);
        let store = lock(&self.store);
        let folders: Vec<_> = store.folders()?.into_iter().map(|f| f.path).collect();
        let excluded = store.excluded()?;
        drop(store);
        let found: Vec<_> = folders.iter().flat_map(|f| scan(f, &excluded)).collect();
        let mut store = lock(&self.store);
        let applied = store.apply(&found)?;
        let projects = store.project_paths()?;
        drop(store);
        *self.scope.write().unwrap_or_else(|e| e.into_inner()) = Scope {
            folders,
            excluded,
            projects,
        };
        *lock(&self.unfinished) = applied.unfinished;
        drop(one_at_a_time);
        for offer in applied.offers {
            (self.on_news)(News::Offer(offer));
        }
        Ok(applied.changed)
    }

    /// Waits for something to look at. Git writes no env file when it finishes a clone, so those
    /// are checked now and then.
    fn wait(&self, woken: &Receiver<()>) -> std::result::Result<(), RecvTimeoutError> {
        let started = Instant::now();
        loop {
            if lock(&self.unfinished).is_empty() || started.elapsed() > CLONE_LIMIT {
                return woken.recv().map_err(|_| RecvTimeoutError::Disconnected);
            }
            match woken.recv_timeout(CLONE_CHECK) {
                Err(RecvTimeoutError::Timeout) => {}
                other => return other,
            }
            if lock(&self.unfinished).iter().any(|c| is_checked_out(c)) {
                return Ok(());
            }
        }
    }
}

fn run_worker(shared: &Shared, woken: &Receiver<()>) {
    while shared.wait(woken).is_ok() {
        let started = Instant::now();
        while started.elapsed() < MAX_WAIT {
            match woken.recv_timeout(QUIET) {
                Ok(()) => {}
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        match shared.sync() {
            Ok(true) => (shared.on_news)(News::Changed),
            Ok(false) => {}
            Err(e) => eprintln!("scan failed: {e}"),
        }
    }
}

fn watcher(shared: Arc<Shared>, wake: Sender<()>) -> Result<RecommendedWatcher> {
    let handler = move |event: notify::Result<Event>| {
        let useful = match event {
            Ok(event) => {
                let scope = shared.scope.read().unwrap_or_else(|e| e.into_inner());
                event.need_rescan() || event.paths.iter().any(|p| scope.cares_about(event.kind, p))
            }
            // The watcher may have lost events, so look again.
            Err(_) => true,
        };
        if useful {
            let _ = wake.send(());
        }
    };
    Ok(notify::recommended_watcher(handler)?)
}

impl Scope {
    fn cares_about(&self, kind: EventKind, path: &Path) -> bool {
        if matches!(kind, EventKind::Access(_)) {
            return false;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            return false;
        };
        let parent = path.parent().unwrap_or(path);

        // `git remote add` and `git init` change which repository a project belongs to.
        if name == "config" && parent.file_name().is_some_and(|n| n == ".git") {
            return !self.is_skipped(parent.parent().unwrap_or(parent));
        }
        if self.is_skipped(path) {
            return false;
        }
        if classify(name).is_some() {
            return true;
        }
        // Folders matter when they appear, move or go away. Ordinary files never do.
        let moved = matches!(
            kind,
            EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_))
        );
        moved
            && if path.exists() {
                path.is_dir() && !is_skipped_dir(name)
            } else {
                self.projects
                    .iter()
                    .any(|project| project.starts_with(path))
            }
    }

    fn is_skipped(&self, path: &Path) -> bool {
        let mut covering = self
            .folders
            .iter()
            .filter(|f| path.starts_with(f))
            .peekable();
        self.excluded.iter().any(|e| path.starts_with(e))
            || covering.peek().is_some() && covering.all(|f| is_inside_skipped_dir(f, path))
    }
}

fn create_private_dir(dir: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    Ok(builder.create(dir)?)
}

/// A panic elsewhere must not lock the user out of their data.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{CreateKind, DataChange, RemoveKind, RenameMode};

    #[test]
    fn filters_out_everyday_noise() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        fs::create_dir_all(root.join("shop/src")).unwrap();
        fs::create_dir_all(root.join("shop/node_modules")).unwrap();
        fs::write(root.join("shop/src/app.ts"), "").unwrap();
        let scope = Scope {
            folders: vec![root.clone()],
            excluded: vec![root.join("secret")],
            projects: vec![root.join("shop")],
        };
        let edit = EventKind::Modify(ModifyKind::Data(DataChange::Content));
        let rename = EventKind::Modify(ModifyKind::Name(RenameMode::Any));
        let create = EventKind::Create(CreateKind::Any);
        let remove = EventKind::Remove(RemoveKind::Any);
        let cares = |kind, path: &str| scope.cares_about(kind, &root.join(path));

        assert!(cares(edit, "shop/.env"));
        assert!(cares(remove, "shop/.env.local"));
        assert!(cares(edit, "shop/.git/config"));
        assert!(cares(create, "shop/src"));
        assert!(!cares(remove, "gone"));
        fs::remove_dir_all(root.join("shop")).unwrap();
        assert!(cares(remove, "shop"));
        fs::create_dir_all(root.join("shop/node_modules")).unwrap();
        fs::write(root.join("shop/app.ts"), "").unwrap();

        assert!(!cares(edit, "shop/app.ts"));
        assert!(!cares(rename, "shop/app.ts"));
        assert!(!cares(create, "shop/node_modules"));
        assert!(!cares(edit, "shop/node_modules/lib/.env"));
        assert!(!cares(edit, "shop/.git/index"));
        assert!(!cares(edit, "secret/shop/.env"));
        assert!(!cares(edit, "secret/shop/.git/config"));
    }

    /// Watches a real folder and waits, as the app does, for each change to arrive on its own.
    struct Live {
        dir: tempfile::TempDir,
        engine: Engine,
        changes: Receiver<()>,
        offers: Receiver<Offer>,
    }

    impl Live {
        fn start() -> Self {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir(dir.path().join("code")).unwrap();
            let (changed, changes) = channel();
            let (offered, offers) = channel();
            let on_news = Box::new(move |event| match event {
                News::Changed => drop(changed.send(())),
                News::Offer(offer) => drop(offered.send(offer)),
            });
            let engine = Engine::open(&dir.path().join("data"), on_news).unwrap();
            engine.add_folder(&dir.path().join("code")).unwrap();
            Live {
                dir,
                engine,
                changes,
                offers,
            }
        }
        fn code(&self) -> PathBuf {
            self.dir.path().join("code")
        }
        fn wait_until(&self, what: &str, done: impl Fn(&Store) -> bool) {
            let deadline = Instant::now() + Duration::from_secs(15);
            while !done(&self.engine.store()) {
                let left = deadline.saturating_duration_since(Instant::now());
                assert!(
                    self.changes.recv_timeout(left).is_ok(),
                    "never happened: {what}"
                );
            }
        }
    }

    fn git(dir: &Path, args: &[&str]) {
        let identity = ["-c", "user.name=t", "-c", "user.email=t@example.test"];
        let output = std::process::Command::new("git")
            .current_dir(dir)
            .args(identity)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn follows_a_clone_from_example_to_env_to_deletion() {
        let live = Live::start();
        let origin = live.dir.path().join("origin");
        fs::create_dir(&origin).unwrap();
        git(&origin, &["init", "-q"]);
        fs::write(origin.join(".env.example"), "PORT=4000\nSECRET=\n").unwrap();
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "-qm", "first"]);

        git(
            &live.code(),
            &["clone", "-q", origin.to_str().unwrap(), "shop"],
        );
        live.wait_until("clone appears with a missing key", |store| {
            let projects = store.projects().unwrap();
            projects.len() == 1 && crate::view::missing_count(&projects[0].files) == 1
        });

        let shop = live.code().join("shop");
        git(
            &shop,
            &[
                "remote",
                "set-url",
                "origin",
                "https://tok@github.com/acme/shop.git",
            ],
        );
        live.wait_until("repository address", |store| {
            let remote = store.projects().unwrap().remove(0).remote;
            remote.is_some_and(|r| r.as_str() == "github.com/acme/shop")
        });

        let value = |store: &Store| {
            let id = store.projects().unwrap()[0].id;
            store
                .value(id, ".env", "SECRET", None)
                .map(|v| v.to_string())
                .unwrap_or_default()
        };
        fs::write(shop.join(".env"), "SECRET=one").unwrap();
        live.wait_until("new .env", |store| value(store) == "one");
        fs::write(shop.join(".env"), "SECRET=two").unwrap();
        live.wait_until("edited .env", |store| value(store) == "two");

        fs::remove_dir_all(&shop).unwrap();
        live.wait_until("deleted folder", |store| {
            !store.projects().unwrap()[0].on_disk
        });
        assert_eq!(value(&live.engine.store()), "two");
    }

    #[test]
    fn catches_up_after_a_restart() {
        let live = Live::start();
        let Live { dir, engine, .. } = live;
        drop(engine);
        fs::create_dir(dir.path().join("code/api")).unwrap();
        fs::write(dir.path().join("code/api/.env"), "A=1").unwrap();

        let (changed, changes) = channel();
        let on_news = Box::new(move |_| changed.send(()).unwrap_or_default());
        let engine = Engine::open(&dir.path().join("data"), on_news).unwrap();
        changes.recv_timeout(Duration::from_secs(15)).unwrap();
        assert_eq!(engine.store().projects().unwrap().len(), 1);
    }

    #[test]
    fn refuses_folders_that_are_too_broad_and_merges_nested_ones() {
        let live = Live::start();
        let home = std::env::home_dir().unwrap();
        for folder in [Path::new("/"), &home, home.parent().unwrap()] {
            assert!(matches!(
                live.engine.add_folder(folder),
                Err(Error::FolderTooBroad)
            ));
        }
        fs::create_dir_all(live.code().join("work")).unwrap();
        live.engine.add_folder(&live.code().join("work")).unwrap();
        assert_eq!(live.engine.store().folders().unwrap().len(), 1);

        live.engine.add_folder(live.dir.path()).unwrap();
        let folders = live.engine.store().folders().unwrap();
        assert_eq!(folders.len(), 1);
        assert_eq!(folders[0].path, fs::canonicalize(live.dir.path()).unwrap());
        live.engine.remove_folder(&folders[0].path).unwrap();
        assert!(live.engine.store().folders().unwrap().is_empty());
    }

    fn origin(live: &Live) -> String {
        let origin = live.dir.path().join("origin");
        fs::create_dir(&origin).unwrap();
        git(&origin, &["init", "-q"]);
        fs::write(origin.join("README.md"), "shop").unwrap();
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "-qm", "first"]);
        origin.to_str().unwrap().to_string()
    }

    /// Clones over a made-up address, so the clones count as the same repository.
    fn clone(live: &Live, name: &str) -> PathBuf {
        let source = live.dir.path().join("origin");
        let rule = format!(
            "url.{}.insteadOf=https://git.test/acme/shop",
            source.display()
        );
        git(
            &live.code(),
            &[
                "-c",
                &rule,
                "clone",
                "-q",
                "https://git.test/acme/shop",
                name,
            ],
        );
        fs::canonicalize(live.code().join(name)).unwrap()
    }

    #[test]
    fn offers_saved_env_files_to_a_fresh_clone_and_writes_them_back() {
        let live = Live::start();
        origin(&live);
        let shop = clone(&live, "shop");
        fs::write(shop.join(".env"), "TOKEN=kept\nEMPTY=").unwrap();
        live.wait_until("saved .env", |store| store.projects().unwrap().len() == 1);

        let next = || live.offers.recv_timeout(Duration::from_secs(15)).unwrap();
        fs::remove_dir_all(&shop).unwrap();
        clone(&live, "shop");
        let offer = next();
        assert_eq!(
            (offer.files.as_slice(), offer.values),
            (&[".env".to_string()][..], 1)
        );
        assert_eq!((&offer.folder, &offer.from), (&shop, &None));
        assert_eq!(live.engine.restore(offer.project).unwrap(), [".env"]);
        assert_eq!(
            fs::read_to_string(shop.join(".env")).unwrap(),
            "TOKEN=kept\nEMPTY="
        );
        assert!(matches!(
            live.engine.restore(offer.project),
            Err(Error::NothingToRestore)
        ));

        // A second clone next to the first one gets the same files.
        let second = clone(&live, "second");
        let offer = next();
        assert_eq!((&offer.folder, &offer.from), (&second, &Some(shop)));
        live.engine.restore(offer.project).unwrap();
        assert!(second.join(".env").exists());
        assert!(live.offers.recv_timeout(Duration::from_secs(2)).is_err());
    }

    #[test]
    fn a_deleted_project_is_collected_again_when_its_folder_comes_back() {
        let live = Live::start();
        origin(&live);
        let shop = clone(&live, "shop");
        fs::write(shop.join(".env"), "A=1").unwrap();
        live.wait_until("saved .env", |store| store.projects().unwrap().len() == 1);
        let only = || live.engine.store().projects().unwrap().remove(0);
        assert!(only().watched);
        let refused = live.engine.forget(only().id);
        assert!(matches!(refused, Err(Error::StillWatched)));

        fs::remove_dir_all(&shop).unwrap();
        live.wait_until("deleted folder", |store| {
            !store.projects().unwrap()[0].on_disk
        });
        assert!(!only().watched);
        live.engine.forget(only().id).unwrap();
        assert!(live.engine.store().is_empty().unwrap());

        clone(&live, "shop");
        fs::write(shop.join(".env"), "A=2").unwrap();
        live.wait_until("the new clone", |store| !store.is_empty().unwrap());

        // A folder that isn't read any more can stay where it is.
        let code = fs::canonicalize(live.code()).unwrap();
        live.engine.remove_folder(&code).unwrap();
        live.engine.forget(only().id).unwrap();
        assert!(live.engine.store().is_empty().unwrap() && shop.exists());
    }

    #[test]
    fn follows_a_project_opened_in_an_editor_until_it_is_excluded() {
        let live = Live::start();
        let outside = live.dir.path().join("outside/api");
        fs::create_dir_all(outside.join("src")).unwrap();
        fs::write(outside.join(".env"), "A=1").unwrap();
        git(&outside, &["init", "-q"]);
        let api = fs::canonicalize(&outside).unwrap();

        let holder = live.dir.path().join("outside");
        assert_eq!(live.engine.open_project(&holder).unwrap(), None);
        assert_eq!(
            live.engine.open_project(&outside.join("src")).unwrap(),
            Some(api.clone())
        );
        let value = |store: &Store| {
            let id = store.projects().unwrap()[0].id;
            store.value(id, ".env", "A", None).unwrap().to_string()
        };
        assert_eq!(value(&live.engine.store()), "1");
        fs::write(outside.join(".env"), "A=2").unwrap();
        live.wait_until("edited .env outside the chosen folder", |store| {
            value(store) == "2"
        });

        let id = live.engine.store().projects().unwrap()[0].id;
        live.engine.exclude(&api, Some(id)).unwrap();
        assert!(live.engine.store().is_empty().unwrap());
        fs::write(outside.join(".env"), "A=3").unwrap();
        assert_eq!(live.engine.open_project(&outside).unwrap(), None);
        assert!(live.changes.recv_timeout(Duration::from_secs(2)).is_err());
        assert!(live.engine.store().is_empty().unwrap());

        live.engine.include(&api).unwrap();
        assert_eq!(value(&live.engine.store()), "3");
    }
}
