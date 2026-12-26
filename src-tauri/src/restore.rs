//! Writes saved env files back into a project's folder. Only files that aren't there are written,
//! so nothing of the user's is ever replaced.

use std::fs;
use std::io::{self, ErrorKind, Write};
use std::path::{Component, Path, PathBuf};

use dunce::canonicalize;
use rusqlite::{OptionalExtension, params};

use crate::error::{Error, Result};
use crate::git::is_checked_out;
use crate::store::Store;
use crate::system;
use crate::view::{StoredFile, split};

/// Saved env files that a project's folder doesn't have.
#[derive(Debug, Clone)]
pub struct Offer {
    pub project: i64,
    pub folder: PathBuf,
    pub files: Vec<String>,
    /// Keys with a value in those files.
    pub values: usize,
    pub updated_at: i64,
    /// Set when the files were saved from another clone of the same repository.
    pub from: Option<PathBuf>,
}

impl Store {
    /// What could be written to the project's folder right now, if anything.
    pub fn offer(&self, project: i64) -> Result<Option<Offer>> {
        Ok(self.restorable(project)?.map(|(offer, _)| offer))
    }

    /// The offer for a folder without any env file, which is how a fresh clone looks.
    pub fn offer_for_folder(&self, folder: &Path) -> Result<Option<Offer>> {
        let query = "SELECT id FROM projects WHERE path = ?1 AND NOT EXISTS \
                     (SELECT 1 FROM files WHERE project_id = projects.id AND template = 0 AND present = 1)";
        let path = folder.to_string_lossy();
        let id = self.db.query_row(query, [path], |row| row.get(0));
        match id.optional()? {
            Some(id) if is_checked_out(folder) => self.offer(id),
            _ => Ok(None),
        }
    }

    /// Writes the offered files and returns their paths inside the project.
    pub fn restore(&self, project: i64) -> Result<Vec<String>> {
        let (offer, files) = self.restorable(project)?.ok_or(Error::NothingToRestore)?;
        let mut written = Vec::new();
        for file in files {
            let Some(target) = target(&offer.folder, &file.rel_path) else {
                continue;
            };
            match write_new(&target, &file.content) {
                Ok(()) => written.push(file.rel_path),
                // Someone else made the file in the meantime. Theirs stays.
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
        if written.is_empty() {
            return Err(Error::NothingToRestore);
        }
        Ok(written)
    }

    fn restorable(&self, id: i64) -> Result<Option<(Offer, Vec<StoredFile>)>> {
        let query = "SELECT path, remote, on_disk FROM projects WHERE id = ?1";
        let row = self.db.query_row(query, [id], |row| {
            Ok((row.get::<_, String>(0)?, row.get(1)?, row.get(2)?))
        });
        let (path, remote, on_disk): (String, Option<String>, bool) =
            row.optional()?.ok_or(Error::NotFound)?;
        let folder = PathBuf::from(path);
        if !on_disk || self.is_excluded(&folder)? {
            return Ok(None);
        }

        let mut from = None;
        let mut files = self.real_files(id)?;
        if files.is_empty()
            && let Some((other, other_folder)) = self.other_clone(id, remote.as_deref())?
        {
            files = self.real_files(other)?;
            from = Some(other_folder);
        }
        files.retain(|f| target(&folder, &f.rel_path).is_some());
        if files.is_empty() {
            return Ok(None);
        }
        let has_value = |f: &StoredFile| f.entries().iter().filter(|e| !e.value.is_empty()).count();
        let offer = Offer {
            project: id,
            folder,
            files: files.iter().map(|f| f.rel_path.clone()).collect(),
            values: files.iter().map(has_value).sum(),
            updated_at: files.iter().map(|f| f.updated_at).max().unwrap_or(0),
            from,
        };
        Ok(Some((offer, files)))
    }

    /// Another clone of the same repository with saved env files. The latest change wins.
    fn other_clone(&self, id: i64, remote: Option<&str>) -> Result<Option<(i64, PathBuf)>> {
        let query = "SELECT projects.id, path FROM projects JOIN files ON project_id = projects.id \
                     WHERE projects.id != ?1 AND remote = ?2 COLLATE NOCASE AND template = 0 AND copy = 0 \
                     GROUP BY projects.id ORDER BY max(updated_at) DESC LIMIT 1";
        let found = self.db.query_row(query, params![id, remote], |row| {
            Ok((row.get(0)?, row.get::<_, String>(1)?.into()))
        });
        Ok(found.optional()?)
    }
}

/// Where a saved file would go, or `None` when it can't: the file is there already, its folder
/// isn't, or a link in the project leads somewhere else.
fn target(project: &Path, rel_path: &str) -> Option<PathBuf> {
    let (dir, name) = split(rel_path);
    let is_plain = |path: &str| {
        let mut parts = Path::new(path).components();
        // On Windows a colon would write into a hidden part of another file, and a backslash would
        // lead to another folder.
        !(cfg!(windows) && path.contains([':', '\\']))
            && parts.all(|part| matches!(part, Component::Normal(_)))
    };
    if name.is_empty() || !is_plain(rel_path) {
        return None;
    }
    let parent = canonicalize(project.join(dir)).ok()?;
    if !parent.starts_with(canonicalize(project).ok()?) {
        return None;
    }
    let path = parent.join(name);
    let is_free = fs::symlink_metadata(&path).is_err_and(|e| e.kind() == ErrorKind::NotFound);
    is_free.then_some(path)
}

/// Fails when the file exists, even as a broken link. Only the user can read the new file.
fn write_new(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut file = system::create_private(path, false)?;
    let written = file.write_all(content).and_then(|()| file.sync_all());
    if written.is_err() {
        let _ = fs::remove_file(path);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A link that needs no special rights, as a clone could bring along.
    fn link(to: &Path, from: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, from).unwrap();
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .args([from, to])
                .output()
                .unwrap()
                .status
                .success()
        );
    }

    #[test]
    fn never_replaces_a_file_or_leaves_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("shop");
        fs::create_dir_all(project.join("api")).unwrap();
        fs::create_dir(dir.path().join("elsewhere")).unwrap();
        fs::write(project.join(".env"), "MINE=1").unwrap();
        link(&dir.path().join("nowhere"), &project.join(".env.link"));
        link(&dir.path().join("elsewhere"), &project.join("web"));

        for taken in [
            ".env",
            ".env.link",
            "web/.env",
            "gone/.env",
            "../.env",
            "/.env",
            "",
        ] {
            assert!(target(&project, taken).is_none(), "{taken}");
        }
        for elsewhere in ["api\\.env", "C:.env", "api/.env:hidden"] {
            assert_eq!(target(&project, elsewhere).is_none(), cfg!(windows));
        }
        let api = target(&project, "api/.env").unwrap();
        write_new(&api, b"A=1").unwrap();
        assert_eq!(fs::read(&api).unwrap(), b"A=1");
        assert!(write_new(&api, b"A=2").is_err());
        assert!(write_new(&project.join(".env.link"), b"A=2").is_err());
        assert_eq!(fs::read(&api).unwrap(), b"A=1");
    }
}
