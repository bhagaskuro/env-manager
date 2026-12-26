//! Takes the projects from an export into this app, for example on a new computer.
//!
//! Nothing that is saved here gets lost: a newer env file replaces an older one, which goes to its
//! history, and an older one is left out.

use std::path::{Component, MAIN_SEPARATOR, Path, PathBuf};

use dunce::canonicalize;
use rusqlite::{OptionalExtension, Transaction, params};
use serde::Serialize;
use zeroize::Zeroizing;

use crate::copies::{MAX_BYTES, is_copy_name};
use crate::crypto::Cipher;
use crate::env_file::{self, EnvKind, classify};
use crate::error::{Error, Result};
use crate::export::{self, ExportFile, ExportProject};
use crate::git::Remote;
use crate::store::{NewFile, Store, context, insert_file, replace_content};
use crate::view::split;

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Imported {
    /// Projects that got something.
    pub projects: usize,
    /// Env files that are new here, or newer than what was saved.
    pub files: usize,
    /// Env files that say something else here, and stayed that way.
    pub kept: usize,
}

struct NewContent<'a> {
    path: &'a str,
    copy: bool,
    text: Zeroizing<String>,
    updated_at: i64,
}

struct Saved {
    id: i64,
    content: Zeroizing<Vec<u8>>,
    updated_at: i64,
    /// The file is in the project's folder, and the next scan reads it again.
    in_use: bool,
}

impl Store {
    pub fn import(&mut self, projects: &[ExportProject]) -> Result<Imported> {
        let tx = self.db.transaction()?;
        let mut imported = Imported::default();
        let mut taken = Vec::new();
        for project in projects {
            let files: Vec<_> = project.files.iter().map(check).collect::<Result<_>>()?;
            let id = home(&tx, &self.cipher, project, &files, &taken)?;
            taken.push(id);
            let before = imported.files;
            for file in &files {
                let content = file.text.as_bytes();
                match saved(&tx, &self.cipher, id, file.path)? {
                    None => insert_file(
                        &tx,
                        &self.cipher,
                        &NewFile {
                            project: id,
                            rel_path: file.path,
                            template: false,
                            copy: file.copy,
                            content,
                            updated_at: file.updated_at,
                        },
                    )?,
                    Some(old) if *old.content == *content => continue,
                    Some(old) if old.in_use || old.updated_at >= file.updated_at => {
                        imported.kept += 1;
                        continue;
                    }
                    Some(old) => {
                        replace_content(&tx, &self.cipher, old.id, content, file.updated_at)?;
                    }
                }
                imported.files += 1;
            }
            if imported.files > before {
                imported.projects += 1;
                // The open window shows what a folder lacks. One notification for each would be a lot.
                tx.execute("UPDATE projects SET offered = on_disk WHERE id = ?1", [id])?;
            }
        }
        tx.commit()?;
        Ok(imported)
    }
}

/// An export can be edited by hand or come from anyone, so it doesn't get to pick any path.
fn check(file: &ExportFile) -> Result<NewContent<'_>> {
    let name = split(&file.path).1;
    let is_name = match file.copy {
        true => is_copy_name(name),
        false => classify(name) == Some(EnvKind::Real),
    };
    let parts = Path::new(&file.path).components();
    let is_plain = parts.clone().all(|p| matches!(p, Component::Normal(_)))
        && parts.collect::<PathBuf>().to_str() == Some(&file.path);

    // The text has the comments too. The values win when someone changed those.
    let text = match &file.text {
        Some(text) if env_file::parse(text) == file.values => text.clone(),
        _ => env_file::write(&file.values),
    };
    let text = Zeroizing::new(text);
    let is_complete = env_file::parse(&text) == file.values;
    if !is_name || !is_plain || !is_complete || text.len() > MAX_BYTES {
        return Err(Error::NotAnExport);
    }
    Ok(NewContent {
        path: &file.path,
        copy: file.copy,
        text,
        updated_at: export::from_date(&file.updated_at)?,
    })
}

/// The project that these files belong to: the one in the same folder, or another clone of the
/// repository that has nothing different in them. Without either it becomes a new project.
fn home(
    tx: &Transaction,
    cipher: &Cipher,
    project: &ExportProject,
    files: &[NewContent],
    taken: &[i64],
) -> Result<i64> {
    let folder = folder(&project.folder)?;
    let path = folder.to_string_lossy();
    let query = "SELECT id FROM projects WHERE path = ?1";
    let same_folder = tx.query_row(query, [&path], |row| row.get(0));
    if let Some(id) = same_folder.optional()? {
        return Ok(id);
    }

    let remote = project.repository.as_deref().and_then(Remote::parse);
    let remote = remote.as_ref().map(Remote::as_str);
    let mut query = tx.prepare(
        "SELECT id FROM projects WHERE remote = ?1 COLLATE NOCASE ORDER BY on_disk DESC, id",
    )?;
    let clones = query.query_map([remote], |row| row.get(0))?;
    for id in clones.collect::<rusqlite::Result<Vec<i64>>>()? {
        let mut fits = !taken.contains(&id);
        for file in files {
            let old = saved(tx, cipher, id, file.path)?;
            fits &= old.is_none_or(|old| *old.content == *file.text.as_bytes());
        }
        if fits {
            return Ok(id);
        }
    }

    tx.execute(
        "INSERT INTO projects (path, remote, on_disk) VALUES (?1, ?2, ?3)",
        params![path, remote, folder.is_dir()],
    )?;
    Ok(tx.last_insert_rowid())
}

fn saved(tx: &Transaction, cipher: &Cipher, project: i64, path: &str) -> Result<Option<Saved>> {
    let query = "SELECT files.id, content, updated_at, present = 1 AND on_disk = 1 FROM files \
                 JOIN projects ON projects.id = project_id WHERE project_id = ?1 AND rel_path = ?2";
    let row = tx.query_row(query, params![project, path], |row| {
        Ok((
            row.get(0)?,
            row.get::<_, Vec<u8>>(1)?,
            row.get(2)?,
            row.get(3)?,
        ))
    });
    let Some((id, sealed, updated_at, in_use)) = row.optional()? else {
        return Ok(None);
    };
    Ok(Some(Saved {
        id,
        content: cipher.open(&sealed, &context(id))?,
        updated_at,
        in_use,
    }))
}

/// `~` is the home folder of whoever imports, so the same projects match on a new computer. A folder
/// from another system can't exist here, but it still names the project.
fn folder(text: &str) -> Result<PathBuf> {
    let is_drive =
        matches!(text.as_bytes(), [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic());
    let (root, inside) = if let Some(inside) = text.strip_prefix("~/") {
        (std::env::home_dir().ok_or(Error::NotLocal)?, inside)
    } else if let Some(inside) = text.strip_prefix('/') {
        (PathBuf::from("/"), inside)
    } else if is_drive {
        let root = format!("{}{MAIN_SEPARATOR}", &text[..2]);
        (PathBuf::from(root), &text[3..])
    } else if let Some(inside) = text.strip_prefix(r"\\") {
        // Not as a real network path: Windows would log in to whatever server a file names.
        (PathBuf::from("/"), inside)
    } else {
        return Err(Error::NotAnExport);
    };
    let is_windows = is_drive || text.starts_with('\\');
    // One part at a time, so each system puts its own separators in between.
    let mut path = root;
    for part in inside.split(|c| c == '/' || is_windows && c == '\\') {
        let mut parts = Path::new(part).components();
        let (Some(Component::Normal(_)), None) = (parts.next(), parts.next()) else {
            return Err(Error::NotAnExport);
        };
        path.push(part);
    }
    if text.starts_with('/') {
        path = PathBuf::from(text);
    }
    Ok(canonicalize(&path).unwrap_or(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::random_key;
    use crate::env_file::parse;
    use crate::scanner::scan;
    use std::fs;

    struct Mac {
        dir: tempfile::TempDir,
        store: Store,
    }

    impl Mac {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            fs::create_dir(dir.path().join("code")).unwrap();
            let cipher = Cipher::new(&random_key().unwrap());
            let store = Store::open(&dir.path().join("test.db"), cipher).unwrap();
            Mac { dir, store }
        }
        fn code(&self) -> PathBuf {
            canonicalize(self.dir.path()).unwrap().join("code")
        }
        fn project(&self, name: &str, env: Option<&str>) {
            let folder = self.code().join(name);
            fs::create_dir_all(folder.join(".git")).unwrap();
            let config = "[remote \"origin\"]\nurl = git@github.com:acme/shop.git\n";
            fs::write(folder.join(".git/config"), config).unwrap();
            fs::write(folder.join(".git/index"), "").unwrap();
            fs::write(folder.join(".env.example"), "TOKEN=").unwrap();
            if let Some(env) = env {
                fs::write(folder.join(".env"), env).unwrap();
            }
        }
        fn sync(&mut self) -> usize {
            let found = scan(&self.code(), &[]);
            self.store.apply(&found).unwrap().offers.len()
        }
        fn id(&self, name: &str) -> Option<i64> {
            self.store.project_id(&self.code().join(name)).unwrap()
        }
        fn text(&self, name: &str, file: &str) -> String {
            let id = self.id(name).unwrap();
            self.store.file_text(id, file).unwrap().to_string()
        }
        fn count(&self) -> usize {
            self.store.projects().unwrap().len()
        }
    }

    const DAY: i64 = 24 * 60 * 60 * 1000;

    fn file(path: &str, text: &str, day: i64) -> ExportFile {
        ExportFile {
            path: path.into(),
            updated_at: export::date(day * DAY),
            copy: !split(path).1.starts_with('.'),
            text: Some(text.into()),
            values: parse(text),
        }
    }
    /// From a folder that doesn't exist on this Mac.
    fn shop(files: Vec<ExportFile>) -> ExportProject {
        ExportProject {
            name: "shop".into(),
            repository: Some("https://github.com/acme/shop".into()),
            folder: "/old-mac/shop".into(),
            files,
        }
    }
    fn counts(projects: usize, files: usize, kept: usize) -> Imported {
        Imported {
            projects,
            files,
            kept,
        }
    }

    #[test]
    fn a_later_clone_on_the_new_mac_gets_its_env_offered() {
        let mut mac = Mac::new();
        let files = vec![
            file(".env", "# keep me\nTOKEN='a b'\n", 1),
            file("Production", "TOKEN=live\n", 1),
        ];
        let export = [shop(files)];
        assert_eq!(mac.store.import(&export).unwrap(), counts(1, 2, 0));
        assert_eq!(mac.store.import(&export).unwrap(), counts(0, 0, 0));
        assert!(!mac.store.projects().unwrap()[0].on_disk);

        mac.project("shop", None);
        assert_eq!(mac.sync(), 1);
        assert_eq!(mac.count(), 1);
        mac.store.restore(mac.id("shop").unwrap()).unwrap();
        let written = fs::read_to_string(mac.code().join("shop/.env")).unwrap();
        assert_eq!(written, "# keep me\nTOKEN='a b'\n");
        assert_eq!(mac.text("shop", "Production"), "TOKEN=live\n");
    }

    #[test]
    fn a_clone_that_is_already_here_takes_the_files_over() {
        let mut mac = Mac::new();
        mac.project("shop-here", None);
        mac.sync();
        let export = [shop(vec![file(".env", "TOKEN=1", 1)])];
        for expected in [counts(1, 1, 0), counts(0, 0, 0)] {
            assert_eq!(mac.store.import(&export).unwrap(), expected);
            // The window shows what the folder lacks, so there is no notification.
            assert_eq!(mac.sync(), 0);
            assert_eq!(mac.count(), 1);
        }
        let id = mac.id("shop-here").unwrap();
        assert_eq!(mac.store.offer(id).unwrap().unwrap().files, [".env"]);
    }

    #[test]
    fn values_that_differ_are_never_lost() {
        let mut mac = Mac::new();
        mac.project("shop-here", Some("TOKEN=mine"));
        mac.sync();
        // Another clone with other values stays a project of its own.
        let first = [shop(vec![file(".env", "TOKEN=old", 10)])];
        assert_eq!(mac.store.import(&first).unwrap(), counts(1, 1, 0));
        mac.sync();
        assert_eq!(mac.count(), 2);
        assert_eq!(mac.text("shop-here", ".env"), "TOKEN=mine");

        let imported = mac.store.project_id(Path::new("/old-mac/shop")).unwrap();
        let text = |mac: &Mac| {
            let text = mac.store.file_text(imported.unwrap(), ".env").unwrap();
            text.to_string()
        };
        let older = [shop(vec![file(".env", "TOKEN=older", 9)])];
        assert_eq!(mac.store.import(&older).unwrap(), counts(0, 0, 1));
        assert_eq!(text(&mac), "TOKEN=old");
        let newer = [shop(vec![file(".env", "TOKEN=newer", 11)])];
        assert_eq!(mac.store.import(&newer).unwrap(), counts(1, 1, 0));
        assert_eq!(text(&mac), "TOKEN=newer");
        let history = mac.store.history(imported.unwrap(), ".env").unwrap();
        assert_eq!(history.len(), 2);
    }

    #[test]
    fn a_file_in_the_folder_is_not_replaced_by_a_newer_one() {
        let mut mac = Mac::new();
        mac.project("shop", Some("TOKEN=on-disk"));
        mac.sync();
        let mut project = shop(vec![file(".env", "TOKEN=x", 40_000)]);
        project.folder = mac.code().join("shop").display().to_string();
        assert_eq!(mac.store.import(&[project]).unwrap(), counts(0, 0, 1));
        assert_eq!(mac.text("shop", ".env"), "TOKEN=on-disk");
    }

    #[test]
    fn two_clones_in_one_export_stay_two() {
        let mut mac = Mac::new();
        mac.project("shop-here", None);
        mac.sync();
        let mut second = shop(vec![file(".env.local", "DEBUG=1", 1)]);
        second.folder = "/old-mac/shop-two".into();
        let export = [shop(vec![file(".env", "TOKEN=1", 1)]), second];
        assert_eq!(mac.store.import(&export).unwrap(), counts(2, 2, 0));
        assert_eq!(mac.count(), 2);
    }

    #[test]
    fn values_edited_by_hand_win_from_the_text() {
        let mut edited = file(".env", "# note\nTOKEN=before", 1);
        edited.values = parse("TOKEN=\"it's after\"");
        assert_eq!(*check(&edited).unwrap().text, "TOKEN=\"it's after\"\n");
        edited.text = None;
        assert_eq!(*check(&edited).unwrap().text, "TOKEN=\"it's after\"\n");
    }

    #[test]
    fn refuses_paths_that_no_export_has_and_then_changes_nothing() {
        let mut mac = Mac::new();
        let paths = [
            "../.env",
            "/.env",
            "a/../.env",
            "a//.env",
            ".zshrc",
            "",
            "a:b",
            ".env.example",
        ];
        for path in paths {
            let mut bad = file(path, "A=1", 1);
            bad.copy = path == "a:b";
            let export = [shop(vec![file(".env", "A=1", 1), bad])];
            let result = mac.store.import(&export);
            assert!(matches!(result, Err(Error::NotAnExport)), "{path}");
        }
        for folder in ["shop", "/a/../b", "~/../b", "", "C:shop", r"C:\a\..\b"] {
            let mut project = shop(vec![file(".env", "A=1", 1)]);
            project.folder = folder.into();
            assert!(mac.store.import(&[project]).is_err(), "{folder}");
        }
        assert!(mac.store.is_empty().unwrap());
    }

    #[test]
    fn folders_from_another_system_keep_the_name_of_their_project() {
        let home = std::env::home_dir().unwrap();
        assert_eq!(folder("~/a b/shop").unwrap(), home.join("a b").join("shop"));
        for text in [
            "/Volumes/Code/shop",
            r"D:\Code\shop",
            r"\\nas\Work\Code\shop",
        ] {
            let path = folder(text).unwrap();
            assert!(!path.to_string_lossy().starts_with(r"\\"), "{text}");
            assert_eq!(path.file_name().unwrap(), "shop", "{text}");
            assert_eq!(
                path.parent().unwrap().file_name().unwrap(),
                "Code",
                "{text}"
            );
        }
    }
}
