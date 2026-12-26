//! The local database. File contents are encrypted; names, paths and repo addresses are not.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use zeroize::Zeroizing;

use crate::crypto::Cipher;
use crate::env_file::{self, EnvKind};
use crate::error::{Error, Result};
use crate::git::{Remote, is_checked_out};
use crate::history::{self, HistoryEntry};
use crate::restore::Offer;
use crate::scanner::{FoundFile, FoundProject, covers};
use crate::view::{self, AllowedEmpty, FileView, StoredFile};

/// Older contents kept per file, so a script that rewrites `.env` all day can't fill the disk.
const MAX_VERSIONS: i64 = 100;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS folders (path TEXT PRIMARY KEY, added_at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS projects (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    remote TEXT,
    on_disk INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE IF NOT EXISTS files (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    rel_path TEXT NOT NULL,
    template INTEGER NOT NULL,
    content BLOB NOT NULL,
    present INTEGER NOT NULL DEFAULT 1,
    updated_at INTEGER NOT NULL,
    UNIQUE (project_id, rel_path)
);
CREATE TABLE IF NOT EXISTS versions (
    id INTEGER PRIMARY KEY,
    file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    content BLOB NOT NULL,
    saved_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS versions_by_file ON versions (file_id, id);
";

/// One step for each release that changed the database. The step number is its `user_version`.
const MIGRATIONS: [&str; 4] = [
    "ALTER TABLE projects ADD COLUMN allowed_empty BLOB;",
    "ALTER TABLE projects ADD COLUMN offered INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE folders ADD COLUMN from_editor INTEGER NOT NULL DEFAULT 0;
     CREATE TABLE excluded_folders (path TEXT PRIMARY KEY, added_at INTEGER NOT NULL);
     CREATE TABLE editors (
         id INTEGER PRIMARY KEY,
         app TEXT NOT NULL,
         access INTEGER NOT NULL,
         token BLOB
     );",
    "ALTER TABLE files ADD COLUMN copy INTEGER NOT NULL DEFAULT 0;",
    "ALTER TABLE files ADD COLUMN draft BLOB;",
];

/// A file to save for the first time.
pub(crate) struct NewFile<'a> {
    pub project: i64,
    pub rel_path: &'a str,
    pub template: bool,
    /// Made in this app, so it has no file in the project's folder.
    pub copy: bool,
    pub content: &'a [u8],
    pub updated_at: i64,
}

pub struct Project {
    pub id: i64,
    pub path: PathBuf,
    pub remote: Option<Remote>,
    pub on_disk: bool,
    pub excluded: bool,
    /// Scans read its folder, so anything deleted here would come right back.
    pub watched: bool,
    pub updated_at: i64,
    pub files: Vec<FileView>,
}

pub struct Folder {
    pub path: PathBuf,
    /// A project opened in an editor, as opposed to a folder the user chose.
    pub from_editor: bool,
}

/// What a scan led to.
#[derive(Default)]
pub struct Applied {
    pub changed: bool,
    /// Folders that turned out to lack env files that are saved here. Each is reported once.
    pub offers: Vec<Offer>,
    /// Clones that git is still filling, with saved env files waiting for them.
    pub unfinished: Vec<PathBuf>,
}

pub struct Store {
    pub(crate) db: Connection,
    pub(crate) cipher: Cipher,
}

impl Store {
    pub fn open(path: &Path, cipher: Cipher) -> Result<Self> {
        let db = Connection::open(path)?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "foreign_keys", "ON")?;
        db.pragma_update(None, "secure_delete", "ON")?;
        db.execute_batch(SCHEMA)?;
        let current: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
        for (version, change) in (1..).zip(MIGRATIONS) {
            if version <= current {
                continue;
            }
            db.execute_batch(&format!(
                "BEGIN; {change} PRAGMA user_version = {version}; COMMIT;"
            ))?;
        }
        Ok(Store { db, cipher })
    }

    /// Every folder to scan.
    pub fn folders(&self) -> Result<Vec<Folder>> {
        let mut query = self
            .db
            .prepare("SELECT path, from_editor FROM folders ORDER BY added_at, path")?;
        let rows = query.query_map([], |row| {
            Ok(Folder {
                path: row.get::<_, String>(0)?.into(),
                from_editor: row.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn add_folder(&self, folder: &Folder, now_ms: i64) -> Result<()> {
        self.db.execute(
            "INSERT INTO folders (path, from_editor, added_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT (path) DO UPDATE SET from_editor = min(from_editor, excluded.from_editor)",
            params![text(&folder.path), folder.from_editor, now_ms],
        )?;
        Ok(())
    }

    /// Stops watching a folder. Everything already saved from it stays.
    pub fn remove_folder(&self, path: &Path) -> Result<()> {
        self.db
            .execute("DELETE FROM folders WHERE path = ?1", [text(path)])?;
        Ok(())
    }

    pub fn project_paths(&self) -> Result<Vec<PathBuf>> {
        self.paths("SELECT path FROM projects WHERE on_disk = 1")
    }

    /// Folders that are never read, each with everything in it.
    pub fn excluded(&self) -> Result<Vec<PathBuf>> {
        self.paths("SELECT path FROM excluded_folders ORDER BY path")
    }

    pub fn is_excluded(&self, folder: &Path) -> Result<bool> {
        Ok(self.excluded()?.iter().any(|e| folder.starts_with(e)))
    }

    pub fn exclude(&self, folder: &Path, now_ms: i64) -> Result<()> {
        self.db.execute(
            "INSERT OR IGNORE INTO excluded_folders (path, added_at) VALUES (?1, ?2)",
            params![text(folder), now_ms],
        )?;
        Ok(())
    }

    pub fn include(&self, folder: &Path) -> Result<()> {
        self.db.execute(
            "DELETE FROM excluded_folders WHERE path = ?1",
            [text(folder)],
        )?;
        Ok(())
    }

    /// True when a scan reads this folder, if it exists.
    pub fn is_watched(&self, folder: &Path) -> Result<bool> {
        let is_covered = self.folders()?.iter().any(|f| covers(&f.path, folder));
        Ok(is_covered && !self.is_excluded(folder)?)
    }

    pub fn project_path(&self, id: i64) -> Result<PathBuf> {
        let query = "SELECT path FROM projects WHERE id = ?1";
        let path = self
            .db
            .query_row(query, [id], |row| row.get::<_, String>(0));
        Ok(path.optional()?.ok_or(Error::NotFound)?.into())
    }

    /// Deletes saved files with their history: copies made here, and env files that are gone from
    /// the project's folder. The project goes too once nothing of it is left.
    pub fn delete_files(&mut self, project: i64, paths: &[String]) -> Result<()> {
        let tx = self.db.transaction()?;
        for path in paths {
            let query = "DELETE FROM files WHERE project_id = ?1 AND rel_path = ?2 \
                         AND (copy = 1 OR present = 0 OR EXISTS \
                         (SELECT 1 FROM projects WHERE id = ?1 AND on_disk = 0))";
            if tx.execute(query, params![project, path])? == 0 {
                return Err(Error::NotFound);
            }
        }
        let nothing_left = "DELETE FROM projects WHERE id = ?1 AND NOT EXISTS \
                            (SELECT 1 FROM files WHERE project_id = ?1 AND (template = 0 OR present = 1))";
        tx.execute(nothing_left, [project])?;
        tx.commit()?;
        self.clear_log()
    }

    /// Deletes everything saved for a project, earlier versions included.
    pub fn forget(&self, project: i64) -> Result<()> {
        self.db
            .execute("DELETE FROM projects WHERE id = ?1", [project])?;
        self.clear_log()
    }

    /// Call after deleting. Older copies of the pages would otherwise linger in the write-ahead log.
    pub(crate) fn clear_log(&self) -> Result<()> {
        self.db
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    fn paths(&self, query: &str) -> Result<Vec<PathBuf>> {
        let mut query = self.db.prepare(query)?;
        let rows = query.query_map([], |row| row.get::<_, String>(0))?;
        Ok(rows
            .map(|r| r.map(PathBuf::from))
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Merges a scan into the database. No saved file is ever deleted here: files and folders that
    /// are gone are only marked as gone.
    pub fn apply(&mut self, found: &[FoundProject]) -> Result<Applied> {
        let tx = self.db.transaction()?;
        let mut changed = refresh_on_disk(&tx)?;
        let mut seen: HashMap<i64, Vec<&str>> = HashMap::new();
        for project in found {
            let Some((id, project_changed)) = save_project(&tx, project)? else {
                continue;
            };
            changed |= project_changed;
            for file in &project.files {
                changed |= save_file(&tx, &self.cipher, id, file)?;
                seen.entry(id).or_default().push(&file.rel_path);
            }
        }
        changed |= mark_missing_files(&tx, &seen)?;
        let nothing_saved = "DELETE FROM projects WHERE on_disk = 0 \
                             AND NOT EXISTS (SELECT 1 FROM files WHERE project_id = projects.id)";
        changed |= tx.execute(nothing_saved, [])? > 0;
        tx.commit()?;
        let mut applied = Applied {
            changed,
            ..Applied::default()
        };
        self.look_for_offers(found, &mut applied)?;
        Ok(applied)
    }

    /// A folder gets one offer. It can get another after it had an env file again, or was gone.
    fn look_for_offers(&self, found: &[FoundProject], applied: &mut Applied) -> Result<()> {
        self.db.execute(
            "UPDATE projects SET offered = 0 WHERE offered = 1 AND (on_disk = 0 OR EXISTS \
             (SELECT 1 FROM files WHERE project_id = projects.id AND template = 0 AND present = 1))",
            [],
        )?;
        for project in found {
            if project.files.iter().any(|f| f.kind == EnvKind::Real) {
                continue;
            }
            let query = "SELECT id FROM projects WHERE path = ?1 AND offered = 0";
            let id = self
                .db
                .query_row(query, [text(&project.path)], |row| row.get(0));
            let Some(id) = id.optional()? else { continue };
            let Some(offer) = self.offer(id)? else {
                continue;
            };
            if is_checked_out(&project.path) {
                self.db
                    .execute("UPDATE projects SET offered = 1 WHERE id = ?1", [id])?;
                applied.offers.push(offer);
            } else {
                applied.unfinished.push(project.path.clone());
            }
        }
        Ok(())
    }

    pub fn projects(&self) -> Result<Vec<Project>> {
        let mut query = self.db.prepare("SELECT id FROM projects")?;
        let ids = query
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        let mut projects = ids
            .into_iter()
            .map(|id| self.project(id))
            .collect::<Result<Vec<_>>>()?;
        projects.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.path.cmp(&b.path))
        });
        Ok(projects)
    }

    pub fn project_id(&self, folder: &Path) -> Result<Option<i64>> {
        let query = "SELECT id FROM projects WHERE path = ?1";
        let id = self.db.query_row(query, [text(folder)], |row| row.get(0));
        Ok(id.optional()?)
    }

    pub fn is_empty(&self) -> Result<bool> {
        let query = "SELECT NOT EXISTS (SELECT 1 FROM projects)";
        Ok(self.db.query_row(query, [], |row| row.get(0))?)
    }

    pub fn project(&self, id: i64) -> Result<Project> {
        let (path, remote, on_disk): (String, Option<String>, bool) = self
            .db
            .query_row(
                "SELECT path, remote, on_disk FROM projects WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .ok_or(Error::NotFound)?;
        let files = self.files(id)?;
        let path = PathBuf::from(path);
        Ok(Project {
            id,
            excluded: self.is_excluded(&path)?,
            watched: on_disk && self.is_watched(&path)?,
            path,
            remote: remote.map(Remote::from_stored),
            on_disk,
            updated_at: files.iter().map(|f| f.updated_at).max().unwrap_or(0),
            files: view::build(&files, &self.allowed_empty(id)?),
        })
    }

    /// The value of a key now or, with `version`, in an earlier version of the same file.
    pub fn value(
        &self,
        project_id: i64,
        path: &str,
        key: &str,
        version: Option<i64>,
    ) -> Result<Zeroizing<String>> {
        let file = self.shown_file(project_id, path)?;
        let entries = match version {
            None => file.entries(),
            Some(version) => parse(&self.version(file.id, version)?),
        };
        let entry = entries.into_iter().find(|e| e.key == key);
        Ok(Zeroizing::new(entry.ok_or(Error::NotFound)?.value))
    }

    /// Everything in an env file exactly as it was saved, comments included.
    pub fn file_text(&self, project_id: i64, path: &str) -> Result<Zeroizing<String>> {
        Ok(self.shown_file(project_id, path)?.text())
    }

    /// What changed in one env file over time, newest first.
    pub fn history(&self, project_id: i64, path: &str) -> Result<Vec<HistoryEntry>> {
        let files = self.files(project_id)?;
        let file = files.iter().find(|f| f.rel_path == path);
        let file = file.ok_or(Error::NotFound)?;
        let mut query = self.db.prepare(
            "SELECT id, content, saved_at FROM versions WHERE file_id = ?1 ORDER BY id DESC",
        )?;
        let mut rows = query.query([file.id])?;
        let mut snapshots = vec![(None, file.updated_at, file.entries())];
        while let Some(row) = rows.next()? {
            let sealed: Vec<u8> = row.get(1)?;
            let content = self.cipher.open(&sealed, &context(file.id))?;
            snapshots.push((Some(row.get(0)?), row.get(2)?, parse(&content)));
        }
        Ok(history::compare(&snapshots))
    }

    pub fn set_allowed_empty(
        &self,
        project_id: i64,
        path: &str,
        key: &str,
        allow: bool,
    ) -> Result<()> {
        let mut allowed = self.allowed_empty(project_id)?;
        let entry = (view::split(path).0.to_string(), key.to_string());
        allowed.retain(|a| *a != entry);
        if allow {
            allowed.push(entry);
        }
        let plain = Zeroizing::new(serde_json::to_vec(&allowed)?);
        let sealed = self.cipher.seal(&plain, &allowed_context(project_id))?;
        let changed = self.db.execute(
            "UPDATE projects SET allowed_empty = ?2 WHERE id = ?1",
            params![project_id, sealed],
        )?;
        if changed == 0 {
            return Err(Error::NotFound);
        }
        Ok(())
    }

    /// Everything with values of its own, for exporting: env files and the copies made here.
    pub fn files_with_values(&self, project_id: i64) -> Result<Vec<StoredFile>> {
        let mut files = self.files(project_id)?;
        files.retain(|f| !f.template);
        Ok(files)
    }

    /// Env files that came from the project's folder.
    pub fn real_files(&self, project_id: i64) -> Result<Vec<StoredFile>> {
        let mut files = self.files_with_values(project_id)?;
        files.retain(|f| !f.copy);
        Ok(files)
    }

    /// The file behind a path in the window. A project without an env file shows its example file.
    fn shown_file(&self, project_id: i64, path: &str) -> Result<StoredFile> {
        let mut files = self.files(project_id)?;
        let dir = view::split(path).0;
        let example = |f: &StoredFile| f.template && view::split(&f.rel_path).0 == dir;
        let found = files.iter().position(|f| f.rel_path == path);
        let found = found.or_else(|| files.iter().position(example));
        Ok(files.swap_remove(found.ok_or(Error::NotFound)?))
    }

    fn allowed_empty(&self, project_id: i64) -> Result<AllowedEmpty> {
        let sealed: Option<Vec<u8>> = self
            .db
            .query_row(
                "SELECT allowed_empty FROM projects WHERE id = ?1",
                [project_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(Error::NotFound)?;
        match sealed {
            None => Ok(Vec::new()),
            Some(sealed) => {
                let plain = self.cipher.open(&sealed, &allowed_context(project_id))?;
                Ok(serde_json::from_slice(&plain)?)
            }
        }
    }

    fn version(&self, file_id: i64, version: i64) -> Result<Zeroizing<Vec<u8>>> {
        let sealed: Vec<u8> = self
            .db
            .query_row(
                "SELECT content FROM versions WHERE id = ?1 AND file_id = ?2",
                [version, file_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(Error::NotFound)?;
        self.cipher.open(&sealed, &context(file_id))
    }

    fn files(&self, project_id: i64) -> Result<Vec<StoredFile>> {
        let mut query = self.db.prepare(
            "SELECT id, rel_path, template, content, present, updated_at, \
             (SELECT count(*) FROM versions WHERE file_id = files.id), copy, draft IS NOT NULL \
             FROM files WHERE project_id = ?1 ORDER BY rel_path",
        )?;
        let mut rows = query.query([project_id])?;
        let mut files = Vec::new();
        while let Some(row) = rows.next()? {
            let id = row.get(0)?;
            let sealed: Vec<u8> = row.get(3)?;
            files.push(StoredFile {
                id,
                rel_path: row.get(1)?,
                template: row.get(2)?,
                content: self.cipher.open(&sealed, &context(id))?,
                present: row.get(4)?,
                updated_at: row.get(5)?,
                earlier_versions: row.get(6)?,
                copy: row.get(7)?,
                unsaved: row.get(8)?,
            });
        }
        Ok(files)
    }
}

impl StoredFile {
    pub fn entries(&self) -> Vec<env_file::Entry> {
        parse(&self.content)
    }

    pub fn text(&self) -> Zeroizing<String> {
        let text = String::from_utf8_lossy(&self.content);
        // A byte order mark would become part of the first key once pasted.
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        Zeroizing::new(text.to_string())
    }
}

fn parse(content: &[u8]) -> Vec<env_file::Entry> {
    env_file::parse(&String::from_utf8_lossy(content))
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub(crate) fn context(file_id: i64) -> String {
    format!("file:{file_id}")
}

fn allowed_context(project_id: i64) -> String {
    format!("allowed-empty:{project_id}")
}

fn refresh_on_disk(tx: &Transaction) -> Result<bool> {
    let mut query = tx.prepare("SELECT id, path, on_disk FROM projects")?;
    let rows = query
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<Vec<(i64, String, bool)>>>()?;
    let mut changed = false;
    for (id, path, was_on_disk) in rows {
        let on_disk = Path::new(&path).is_dir();
        if on_disk != was_on_disk {
            tx.execute(
                "UPDATE projects SET on_disk = ?2 WHERE id = ?1",
                params![id, on_disk],
            )?;
            changed = true;
        }
    }
    Ok(changed)
}

/// Returns the project's id and whether anything changed. A folder without env files is only worth
/// saving when its repository has some, because those can be restored to it.
fn save_project(tx: &Transaction, found: &FoundProject) -> Result<Option<(i64, bool)>> {
    let path = text(&found.path);
    let remote = found.remote.as_ref().map(Remote::as_str);

    let known: Option<(i64, Option<String>)> = tx
        .query_row(
            "SELECT id, remote FROM projects WHERE path = ?1",
            [&path],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((id, old_remote)) = known {
        let changed = old_remote.as_deref() != remote;
        if changed {
            tx.execute(
                "UPDATE projects SET remote = ?2 WHERE id = ?1",
                params![id, remote],
            )?;
        }
        return Ok(Some((id, changed)));
    }

    // A fresh clone of a repo whose old folder is gone takes over what was saved for it.
    let returning: Option<i64> = tx
        .query_row(
            "SELECT id FROM projects WHERE on_disk = 0 AND remote = ?1 COLLATE NOCASE \
             ORDER BY id DESC LIMIT 1",
            [remote],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = returning {
        tx.execute(
            "UPDATE projects SET path = ?2, remote = ?3, on_disk = 1 WHERE id = ?1",
            params![id, path, remote],
        )?;
        return Ok(Some((id, true)));
    }

    if found.files.is_empty() {
        let query = "SELECT EXISTS (SELECT 1 FROM projects JOIN files ON project_id = projects.id \
                     WHERE remote = ?1 COLLATE NOCASE AND template = 0 AND copy = 0)";
        if !tx.query_row(query, [remote], |row| row.get(0))? {
            return Ok(None);
        }
    }
    tx.execute(
        "INSERT INTO projects (path, remote) VALUES (?1, ?2)",
        params![path, remote],
    )?;
    Ok(Some((tx.last_insert_rowid(), true)))
}

fn save_file(tx: &Transaction, cipher: &Cipher, project: i64, found: &FoundFile) -> Result<bool> {
    let known: Option<(i64, Vec<u8>, bool)> = tx
        .query_row(
            "SELECT id, content, present FROM files WHERE project_id = ?1 AND rel_path = ?2",
            params![project, found.rel_path],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;

    let Some((id, sealed, present)) = known else {
        let file = NewFile {
            project,
            rel_path: &found.rel_path,
            template: found.kind == EnvKind::Template,
            copy: false,
            content: &found.content,
            updated_at: found.modified_ms,
        };
        insert_file(tx, cipher, &file)?;
        return Ok(true);
    };

    if *cipher.open(&sealed, &context(id))? == *found.content {
        if !present {
            tx.execute("UPDATE files SET present = 1 WHERE id = ?1", [id])?;
        }
        return Ok(!present);
    }
    replace_content(tx, cipher, id, &found.content, found.modified_ms)?;
    tx.execute("UPDATE files SET present = 1 WHERE id = ?1", [id])?;
    Ok(true)
}

pub(crate) fn insert_file(tx: &Transaction, cipher: &Cipher, file: &NewFile) -> Result<()> {
    tx.execute(
        "INSERT INTO files (project_id, rel_path, template, copy, present, content, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, x'', ?6)",
        params![
            file.project,
            file.rel_path,
            file.template,
            file.copy,
            !file.copy,
            file.updated_at
        ],
    )?;
    let id = tx.last_insert_rowid();
    let sealed = cipher.seal(file.content, &context(id))?;
    tx.execute(
        "UPDATE files SET content = ?2 WHERE id = ?1",
        params![id, sealed],
    )?;
    Ok(())
}

/// Saves new contents and keeps the old ones as an earlier version.
pub(crate) fn replace_content(
    tx: &Transaction,
    cipher: &Cipher,
    id: i64,
    content: &[u8],
    updated_at: i64,
) -> Result<()> {
    tx.execute(
        "INSERT INTO versions (file_id, content, saved_at) \
         SELECT id, content, updated_at FROM files WHERE id = ?1",
        [id],
    )?;
    tx.execute(
        "DELETE FROM versions WHERE file_id = ?1 AND id NOT IN \
         (SELECT id FROM versions WHERE file_id = ?1 ORDER BY id DESC LIMIT ?2)",
        params![id, MAX_VERSIONS],
    )?;
    tx.execute(
        "UPDATE files SET content = ?2, updated_at = ?3 WHERE id = ?1",
        params![id, cipher.seal(content, &context(id))?, updated_at],
    )?;
    Ok(())
}

/// Only a definite "not found" counts. A folder that can't be read right now changes nothing.
fn mark_missing_files(tx: &Transaction, seen: &HashMap<i64, Vec<&str>>) -> Result<bool> {
    let mut query = tx.prepare(
        "SELECT files.id, project_id, projects.path, rel_path FROM files \
         JOIN projects ON projects.id = project_id WHERE present = 1 AND on_disk = 1",
    )?;
    let rows = query
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<Vec<(i64, i64, String, String)>>>()?;
    let mut changed = false;
    for (id, project, folder, rel_path) in rows {
        if seen
            .get(&project)
            .is_some_and(|files| files.contains(&rel_path.as_str()))
        {
            continue;
        }
        let missing = std::fs::metadata(Path::new(&folder).join(&rel_path))
            .is_err_and(|e| e.kind() == ErrorKind::NotFound);
        if missing {
            tx.execute("UPDATE files SET present = 0 WHERE id = ?1", [id])?;
            changed = true;
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::random_key;
    use crate::scanner::scan;
    use std::fs;

    struct Fixture {
        dir: tempfile::TempDir,
        store: Store,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir(dir.path().join("code")).unwrap();
            let cipher = Cipher::new(&random_key().unwrap());
            let store = Store::open(&dir.path().join("test.db"), cipher).unwrap();
            Fixture { dir, store }
        }
        fn code(&self) -> PathBuf {
            self.dir.path().join("code")
        }
        fn write(&self, path: &str, content: &str) {
            let path = self.code().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        fn repo(&self, folder: &str, remote: &str) {
            self.write(
                &format!("{folder}/.git/config"),
                &format!("[remote \"origin\"]\nurl = {remote}\n"),
            );
        }
        fn sync(&mut self) -> bool {
            self.apply().changed
        }
        fn apply(&mut self) -> Applied {
            let excluded = self.store.excluded().unwrap();
            let found = scan(&self.code(), &excluded);
            self.store.apply(&found).unwrap()
        }
        fn only(&self) -> Project {
            let mut projects = self.store.projects().unwrap();
            assert_eq!(projects.len(), 1);
            projects.remove(0)
        }
    }

    #[test]
    fn saves_projects_and_notices_only_real_changes() {
        let mut f = Fixture::new();
        f.repo("shop", "https://token@github.com/acme/shop.git");
        f.write("shop/.env", "TOKEN=first");
        assert!(f.sync());
        assert!(!f.sync());

        let project = f.only();
        assert_eq!(project.remote.unwrap().as_str(), "github.com/acme/shop");
        assert_eq!(
            f.store
                .value(project.id, ".env", "TOKEN", None)
                .unwrap()
                .as_str(),
            "first"
        );
        assert_eq!(project.files[0].earlier_versions, 0);

        f.write("shop/.env", "TOKEN=second");
        assert!(f.sync());
        let project = f.only();
        assert_eq!(
            f.store
                .value(project.id, ".env", "TOKEN", None)
                .unwrap()
                .as_str(),
            "second"
        );
        assert_eq!(project.files[0].earlier_versions, 1);
    }

    #[test]
    fn keeps_values_after_the_file_or_folder_is_deleted() {
        let mut f = Fixture::new();
        f.repo("shop", "git@github.com:acme/shop.git");
        f.write("shop/.env", "TOKEN=kept");
        f.sync();

        fs::remove_file(f.code().join("shop/.env")).unwrap();
        assert!(f.sync());
        let project = f.only();
        assert!(project.on_disk && !project.files[0].present);

        fs::remove_dir_all(f.code().join("shop")).unwrap();
        assert!(f.sync());
        let project = f.only();
        assert!(!project.on_disk);
        assert_eq!(
            f.store
                .value(project.id, ".env", "TOKEN", None)
                .unwrap()
                .as_str(),
            "kept"
        );
    }

    #[test]
    fn fresh_clone_takes_over_what_was_saved() {
        let mut f = Fixture::new();
        f.repo("shop", "git@github.com:acme/shop.git");
        f.write("shop/.env", "TOKEN=kept");
        f.sync();
        fs::remove_dir_all(f.code().join("shop")).unwrap();
        f.sync();

        f.repo("work/shop-new", "https://github.com/Acme/Shop");
        f.write("work/shop-new/.env.example", "TOKEN=");
        assert!(f.sync());
        let project = f.only();
        assert!(project.on_disk && project.path.ends_with("work/shop-new"));
        assert_eq!(
            f.store
                .value(project.id, ".env", "TOKEN", None)
                .unwrap()
                .as_str(),
            "kept"
        );
    }

    #[test]
    fn two_live_clones_of_one_repo_stay_separate() {
        let mut f = Fixture::new();
        for name in ["shop", "shop-two"] {
            f.repo(name, "git@github.com:acme/shop.git");
            f.write(&format!("{name}/.env"), &format!("NAME={name}"));
        }
        f.sync();
        assert_eq!(f.store.projects().unwrap().len(), 2);
    }

    #[test]
    fn projects_without_a_remote_never_merge() {
        let mut f = Fixture::new();
        f.write("one/.env", "A=1");
        f.sync();
        fs::remove_dir_all(f.code().join("one")).unwrap();
        f.write("two/.env", "A=2");
        f.sync();
        assert_eq!(f.store.projects().unwrap().len(), 2);
    }

    #[test]
    fn nothing_secret_reaches_the_disk_in_plain_text() {
        let mut f = Fixture::new();
        f.repo("shop", "https://ghp_remotesecret@github.com/acme/shop.git");
        f.write("shop/.env", "STRIPE_KEY=sk_plaintextsecret");
        f.sync();
        f.write("shop/.env", "STRIPE_KEY=sk_plaintextsecret_two");
        f.sync();
        for entry in fs::read_dir(f.dir.path()).unwrap().flatten() {
            if entry.file_type().unwrap().is_file() {
                let bytes = fs::read(entry.path()).unwrap();
                for secret in ["plaintextsecret", "STRIPE_KEY", "remotesecret"] {
                    let leaked = bytes.windows(secret.len()).any(|w| w == secret.as_bytes());
                    assert!(!leaked, "{secret} in {:?}", entry.path());
                }
            }
        }
    }

    #[test]
    fn history_shows_what_changed_and_what_it_was_before() {
        let mut f = Fixture::new();
        for content in ["A=1\nB=1", "A=2\nB=1", "A=2\nC=1", "# note\nA=2\nC=1"] {
            f.write("app/.env", content);
            f.sync();
        }
        let id = f.only().id;
        let history = f.store.history(id, ".env").unwrap();
        let changes: Vec<String> = history
            .iter()
            .map(|e| {
                let keys = e.changes.iter().map(|c| format!("{:?} {}", c.kind, c.key));
                keys.collect::<Vec<_>>().join(", ")
            })
            .collect();
        assert_eq!(changes, ["", "Removed B, Added C", "Changed A", ""]);
        assert!(history[3].before.is_none());

        let before = |entry: usize, key: &str| {
            let version = history[entry].before;
            f.store.value(id, ".env", key, version).unwrap().to_string()
        };
        assert_eq!(before(1, "B"), "1");
        assert_eq!(before(2, "A"), "1");
    }

    #[test]
    fn copies_a_whole_file_the_way_it_was_written() {
        let mut f = Fixture::new();
        let text = "# shop\nDB_URL=\"postgres://a b\"\nKEY='one\ntwo'\n\nEMPTY=\n";
        f.write("app/.env", &format!("\u{feff}{text}"));
        f.write("app/.env.local", "DEBUG=1");
        f.write("fresh/.env.example", "PORT=4000\n");
        f.sync();
        let copy = |project: &str, file: &str| {
            let id = f.store.project_id(&f.code().join(project)).unwrap();
            let text = f.store.file_text(id.unwrap(), file);
            text.map(|text| text.to_string())
        };
        assert_eq!(copy("app", ".env").unwrap(), text);
        assert_eq!(copy("app", ".env.local").unwrap(), "DEBUG=1");
        assert_eq!(copy("fresh", ".env").unwrap(), "PORT=4000\n");
        assert!(matches!(copy("app", "web/.env"), Err(Error::NotFound)));
    }

    #[test]
    fn copies_live_only_here_and_leave_the_project_alone() {
        let mut f = Fixture::new();
        f.repo("shop", "git@github.com:acme/shop.git");
        f.write("shop/.env.example", "TOKEN=\nURL=\n");
        f.write("shop/.env", "TOKEN=local\n");
        f.sync();
        let id = f.only().id;
        let copy = f.store.duplicate(id, ".env", " Production ", 5).unwrap();
        assert_eq!(copy, "Production");
        let text = "# live\nTOKEN=live\nURL=\n";
        f.store.save_copy(id, &copy, text, 6).unwrap();
        f.store.save_copy(id, &copy, text, 7).unwrap();

        // A scan neither changes the copy nor reports it, and the folder never gets it.
        assert!(!f.sync());
        assert_eq!(f.store.file_text(id, &copy).unwrap().as_str(), text);
        assert_eq!(
            f.store.file_text(id, ".env").unwrap().as_str(),
            "TOKEN=local\n"
        );
        assert!(!f.code().join("shop/Production").exists());
        let files = f.only().files;
        let seen: Vec<_> = files.iter().map(|f| (f.path.as_str(), f.copy)).collect();
        assert_eq!(seen, [(".env", false), ("Production", true)]);
        // Only the project's own env counts for what is missing.
        assert_eq!(view::missing_count(&files), 1);
        assert_eq!(files[1].earlier_versions, 1);
        assert_eq!(f.store.history(id, &copy).unwrap()[0].at, 6);

        // Restoring brings back the env file, not the copy.
        fs::remove_file(f.code().join("shop/.env")).unwrap();
        f.sync();
        assert_eq!(f.store.offer(id).unwrap().unwrap().files, [".env"]);
        assert_eq!(f.store.files_with_values(id).unwrap().len(), 2);

        f.store.delete_files(id, &[copy]).unwrap();
        assert_eq!(f.only().files.len(), 1);
    }

    #[test]
    fn copies_need_a_plain_new_name_and_nothing_else_can_be_edited() {
        let mut f = Fixture::new();
        f.repo("app", "git@github.com:acme/app.git");
        f.write("app/web/.env", "A=1");
        f.sync();
        let id = f.only().id;
        let mut copy = |name: &str| f.store.duplicate(id, "web/.env", name, 1);
        for name in ["", "  ", ".env.production", "a/b", "a\nb", &"x".repeat(41)] {
            assert!(matches!(copy(name), Err(Error::CopyName)), "{name}");
        }
        assert_eq!(copy("Staging").unwrap(), "web/Staging");
        assert!(matches!(copy("staging"), Err(Error::CopyExists(_))));

        let edit = f.store.save_copy(id, "web/.env", "A=2", 2);
        assert!(matches!(edit, Err(Error::NotFound)));
        let delete = f.store.delete_files(id, &["web/.env".into()]);
        assert!(matches!(delete, Err(Error::NotFound)));
        let huge = "A".repeat(1024 * 1024 + 1);
        let edit = f.store.save_copy(id, "web/Staging", &huge, 2);
        assert!(matches!(edit, Err(Error::CopyTooLarge)));
    }

    #[test]
    fn unsaved_edits_survive_a_restart_until_they_are_saved_or_dropped() {
        let mut f = Fixture::new();
        f.write("app/.env", "A=1");
        f.sync();
        let id = f.only().id;
        let copy = f.store.duplicate(id, ".env", "Production", 1).unwrap();
        let unsaved = |f: &Fixture| f.only().files.iter().any(|f| f.unsaved);
        assert!(!unsaved(&f));
        f.store
            .save_draft(id, &copy, Some("A=draftsecret"))
            .unwrap();
        assert!(!f.sync());

        // The file on disk is what a restarted app starts from.
        let path = f.dir.path().join("test.db");
        for file in [path.clone(), path.with_extension("db-wal")] {
            let bytes = fs::read(file).unwrap();
            assert!(!bytes.windows(11).any(|w| w == b"draftsecret"));
        }
        let draft = |f: &Fixture| f.store.draft(id, &copy).unwrap().map(|d| d.to_string());
        assert_eq!(draft(&f).as_deref(), Some("A=draftsecret"));
        assert!(unsaved(&f));
        assert_eq!(f.store.file_text(id, &copy).unwrap().as_str(), "A=1");

        f.store.save_copy(id, &copy, "A=2", 2).unwrap();
        assert_eq!(draft(&f), None);
        f.store.save_draft(id, &copy, Some("A=3")).unwrap();
        f.store.save_draft(id, &copy, None).unwrap();
        assert!(draft(&f).is_none() && !unsaved(&f));
        let elsewhere = f.store.save_draft(id, ".env", Some("A=3"));
        assert!(matches!(elsewhere, Err(Error::NotFound)));
    }

    #[test]
    fn a_renamed_env_file_can_be_deleted_so_it_is_not_offered_forever() {
        let mut f = Fixture::new();
        f.repo("shop", "git@github.com:acme/shop.git");
        f.write("shop/.env", "A=1");
        f.write("shop/.env.staging", "A=2");
        f.sync();
        let id = f.only().id;
        let staging = [".env.staging".to_string()];
        let still_there = f.store.delete_files(id, &staging);
        assert!(matches!(still_there, Err(Error::NotFound)));

        let old = f.code().join("shop/.env.staging");
        fs::rename(old, f.code().join("shop/.env.stage")).unwrap();
        f.sync();
        assert_eq!(f.store.offer(id).unwrap().unwrap().files, staging);
        // All or nothing.
        let mixed = [staging[0].clone(), ".env".into()];
        assert!(f.store.delete_files(id, &mixed).is_err());
        assert_eq!(f.only().files.len(), 3);
        f.store.delete_files(id, &staging).unwrap();
        assert!(!f.sync());
        assert!(f.store.offer(id).unwrap().is_none());
        assert_eq!(f.only().files.len(), 2);
    }

    #[test]
    fn a_project_goes_with_its_last_env_file() {
        let mut f = Fixture::new();
        f.repo("shop", "git@github.com:acme/shop.git");
        f.write("shop/.env", "A=1");
        f.write("api/.env", "A=1");
        f.write("api/.env.example", "A=");
        f.sync();
        let id = |f: &Fixture, name: &str| f.store.project_id(&f.code().join(name)).unwrap();
        let (shop, api) = (id(&f, "shop").unwrap(), id(&f, "api").unwrap());
        for name in ["shop", "api"] {
            fs::remove_file(f.code().join(name).join(".env")).unwrap();
        }
        f.sync();
        for project in [shop, api] {
            f.store.delete_files(project, &[".env".into()]).unwrap();
        }
        // The example file in the other one still says which keys it needs.
        assert_eq!((id(&f, "shop"), id(&f, "api")), (None, Some(api)));
        assert!(!f.sync());
        assert_eq!(id(&f, "shop"), None);
    }

    #[test]
    fn versions_cannot_be_read_through_another_project() {
        let mut f = Fixture::new();
        f.write("one/.env", "A=1");
        f.write("two/.env", "A=9");
        f.sync();
        f.write("one/.env", "A=2");
        f.sync();
        let projects = f.store.projects().unwrap();
        let id = |name: &str| projects.iter().find(|p| p.path.ends_with(name)).unwrap().id;
        let version = f.store.history(id("one"), ".env").unwrap()[0].before;
        assert!(version.is_some());
        let stolen = f.store.value(id("two"), ".env", "A", version);
        assert!(matches!(stolen, Err(Error::NotFound)));
    }

    #[test]
    fn allowing_empty_is_remembered_encrypted_and_undone() {
        let mut f = Fixture::new();
        f.write("app/.env.example", "OPTIONAL_KEY=\nPORT=4000");
        f.sync();
        let missing = |f: &Fixture| view::missing_count(&f.only().files);
        let id = f.only().id;
        assert_eq!(missing(&f), 1);
        f.store
            .set_allowed_empty(id, ".env", "OPTIONAL_KEY", true)
            .unwrap();
        f.sync();
        assert_eq!(missing(&f), 0);
        let db = fs::read(f.dir.path().join("test.db-wal")).unwrap();
        assert!(!db.windows(12).any(|w| w == b"OPTIONAL_KEY"));
        f.store
            .set_allowed_empty(id, ".env", "OPTIONAL_KEY", false)
            .unwrap();
        assert_eq!(missing(&f), 1);
        assert_eq!(
            f.store.value(id, ".env", "PORT", None).unwrap().as_str(),
            "4000"
        );
    }

    #[test]
    fn opens_a_database_from_the_first_release() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.db");
        let key = random_key().unwrap();
        let old = Connection::open(&path).unwrap();
        old.execute_batch(SCHEMA).unwrap();
        let sealed = Cipher::new(&key).seal(b"TOKEN=kept", "file:1").unwrap();
        old.execute_batch("INSERT INTO projects (path) VALUES ('/gone/app')")
            .unwrap();
        old.execute(
            "INSERT INTO files (project_id, rel_path, template, content, updated_at) \
             VALUES (1, '.env', 0, ?1, 5)",
            [sealed],
        )
        .unwrap();
        drop(old);
        for _ in 0..2 {
            let store = Store::open(&path, Cipher::new(&key)).unwrap();
            assert_eq!(
                store.value(1, ".env", "TOKEN", None).unwrap().as_str(),
                "kept"
            );
            store.set_allowed_empty(1, ".env", "X", true).unwrap();
        }
    }

    #[test]
    fn offers_once_and_only_when_a_clone_is_complete() {
        let mut f = Fixture::new();
        f.repo("shop", "git@github.com:acme/shop.git");
        f.write("shop/.env", "TOKEN=kept\nEMPTY=");
        f.write("shop/api/.env", "PORT=1");
        assert!(f.apply().offers.is_empty());

        f.repo("second", "https://github.com/acme/shop");
        f.repo("unrelated", "https://github.com/acme/blog");
        let applied = f.apply();
        assert!(applied.offers.is_empty());
        assert_eq!(applied.unfinished, [f.code().join("second")]);
        f.write("second/.git/index", "");
        let applied = f.apply();
        assert_eq!(applied.offers.len(), 1);
        // The clone has no `api` folder, so that file has nowhere to go.
        assert_eq!(applied.offers[0].files, [".env"]);
        assert_eq!(applied.offers[0].values, 1);
        assert_eq!(applied.offers[0].from, Some(f.code().join("shop")));
        assert!(f.apply().offers.is_empty());
        assert_eq!(f.store.projects().unwrap().len(), 2);

        // It counts as a fresh clone again after it was gone. Nothing was saved, so it leaves no trace.
        fs::remove_dir_all(f.code().join("second")).unwrap();
        f.apply();
        assert_eq!(f.store.projects().unwrap().len(), 1);
        f.repo("second", "https://github.com/acme/shop");
        f.write("second/.git/index", "");
        assert_eq!(f.apply().offers.len(), 1);
    }

    #[test]
    fn excluded_projects_keep_what_was_saved_until_told_to_forget_it() {
        let mut f = Fixture::new();
        f.repo("shop", "git@github.com:acme/shop.git");
        f.write("shop/.env", "TOKEN=first");
        f.sync();
        let id = f.only().id;
        let folder = f.code().join("shop");
        f.store.exclude(&folder, 1).unwrap();
        f.write("shop/.env", "TOKEN=second");
        f.sync();
        assert!(f.only().excluded);
        let token = |f: &Fixture| {
            f.store
                .value(id, ".env", "TOKEN", None)
                .unwrap()
                .to_string()
        };
        assert_eq!(token(&f), "first");
        fs::remove_file(folder.join(".env")).unwrap();
        f.write("shop/.git/index", "");
        assert!(f.apply().offers.is_empty());
        assert!(f.store.offer(id).unwrap().is_none());

        f.store.include(&folder).unwrap();
        assert_eq!(f.apply().offers.len(), 1);
        f.store.forget(id).unwrap();
        assert!(f.store.is_empty().unwrap());
    }
}
