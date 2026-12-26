//! Which editors may talk to the app, and which ones are installed on this computer.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::params;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::error::{Error, Result};
use crate::store::Store;
use crate::system;

const INSTALL_LIMIT: Duration = Duration::from_secs(60);
const TOKEN_CONTEXT: &str = "editor-token";

/// Editors that have no extension, but work through the code folder like everything else.
const WITHOUT_EXTENSION: [&str; 16] = [
    "Android Studio",
    "CLion",
    "DataGrip",
    "Fleet",
    "GoLand",
    "IntelliJ IDEA",
    "Nova",
    "PhpStorm",
    "PyCharm",
    "Rider",
    "RubyMine",
    "RustRover",
    "Sublime Text",
    "WebStorm",
    "Xcode",
    "Zed",
];

/// The numbers are stored in the database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Has asked, and the user hasn't answered.
    Waiting = 0,
    Allowed = 1,
    Refused = 2,
}

impl Access {
    fn from_stored(value: i64) -> Self {
        match value {
            1 => Access::Allowed,
            2 => Access::Refused,
            _ => Access::Waiting,
        }
    }
}

impl Store {
    /// Whether the extension in `app` may connect. Each installed extension has its own random
    /// token, so another program inside the same editor can't use its permission.
    pub fn editor_access(&self, app: &str, token: &str) -> Result<Access> {
        let mut query = self
            .db
            .prepare("SELECT id, access, token FROM editors WHERE app = ?1")?;
        let rows = query
            .query_map([app], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get::<_, Option<Vec<u8>>>(2)?))
            })?
            .collect::<rusqlite::Result<Vec<(i64, i64, _)>>>()?;
        let mut unclaimed = None;
        for (id, access, sealed) in rows {
            match sealed {
                Some(sealed) => {
                    if *self.cipher.open(&sealed, TOKEN_CONTEXT)? == token.as_bytes() {
                        return Ok(Access::from_stored(access));
                    }
                }
                None => unclaimed = Some(id),
            }
        }

        let sealed = self.cipher.seal(token.as_bytes(), TOKEN_CONTEXT)?;
        if let Some(id) = unclaimed {
            // The user connected this editor from the app, and this is its first visit.
            self.db.execute(
                "UPDATE editors SET token = ?2 WHERE id = ?1",
                params![id, sealed],
            )?;
            return Ok(Access::Allowed);
        }
        self.db.execute(
            "DELETE FROM editors WHERE app = ?1 AND access = ?2",
            params![app, Access::Waiting as i64],
        )?;
        self.db.execute(
            "INSERT INTO editors (app, access, token) VALUES (?1, ?2, ?3)",
            params![app, Access::Waiting as i64, sealed],
        )?;
        Ok(Access::Waiting)
    }

    /// Every editor that is known, with the state that matters most to the user.
    pub fn known_editors(&self) -> Result<Vec<(String, Access)>> {
        let mut query = self
            .db
            .prepare("SELECT app, min(access) FROM editors GROUP BY app ORDER BY app")?;
        let rows = query.query_map([], |row| {
            Ok((row.get(0)?, Access::from_stored(row.get(1)?)))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn allow_editor(&self, app: &str) -> Result<()> {
        let updated = self.db.execute(
            "UPDATE editors SET access = ?2 WHERE app = ?1",
            params![app, Access::Allowed as i64],
        )?;
        if updated == 0 {
            self.db.execute(
                "INSERT INTO editors (app, access) VALUES (?1, ?2)",
                params![app, Access::Allowed as i64],
            )?;
        }
        Ok(())
    }

    pub fn refuse_editor(&self, app: &str) -> Result<()> {
        self.db.execute(
            "DELETE FROM editors WHERE app = ?1 AND token IS NULL",
            [app],
        )?;
        self.db.execute(
            "UPDATE editors SET access = ?2 WHERE app = ?1",
            params![app, Access::Refused as i64],
        )?;
        Ok(())
    }
}

pub struct Installed {
    pub app: PathBuf,
    pub name: String,
    /// The editor's own command, which can install extensions. `None` without extension support.
    pub command: Option<PathBuf>,
}

/// What anything built on VS Code says about itself. New editors are recognised by it, without being
/// listed here.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Product {
    /// The name of its command.
    pub application_name: String,
    /// The name of its program.
    #[cfg(windows)]
    pub name_short: String,
    #[cfg(windows)]
    pub name_long: String,
}

impl Product {
    pub fn read(resources: &Path) -> Option<Product> {
        let product = fs::read(resources.join("product.json")).ok()?;
        serde_json::from_slice(&product).ok()
    }
}

pub fn is_known(name: &str) -> bool {
    WITHOUT_EXTENSION
        .iter()
        .any(|known| name.starts_with(known))
}

/// Looks for editors in the usual places. Those that can be connected come first.
pub fn installed() -> Vec<Installed> {
    let mut found = system::editors::find();
    found.sort_by_key(|editor| (editor.command.is_none(), editor.name.to_lowercase()));
    found
}

/// Installs the extension with the editor's own command. Its windows don't have to be closed.
pub fn install_extension(editor: &Installed, package: &Path) -> Result<()> {
    let failed = |reason: String| Error::Extension {
        editor: editor.name.clone(),
        reason,
    };
    let Some(command) = &editor.command else {
        return Err(failed("it doesn’t support extensions.".into()));
    };
    let mut child = system::editors::command(command)
        .arg("--install-extension")
        .arg(package)
        .arg("--force")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| failed(e.to_string()))?;

    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > INSTALL_LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(failed("it took too long.".into()));
        }
        thread::sleep(Duration::from_millis(100));
    };
    if status.success() {
        return Ok(());
    }
    let mut output = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        let _ = stderr.read_to_string(&mut output);
    }
    let reason = output.lines().rev().find(|line| !line.trim().is_empty());
    Err(failed(reason.unwrap_or("no reason given.").trim().into()))
}

/// A token as the extension sends it. Kept only as long as the connection lasts.
pub type Token = Zeroizing<String>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{Cipher, random_key};

    #[test]
    fn an_editor_waits_until_it_is_allowed_and_only_with_its_own_token() {
        let dir = tempfile::tempdir().unwrap();
        let cipher = Cipher::new(&random_key().unwrap());
        let store = Store::open(&dir.path().join("test.db"), cipher).unwrap();
        let access = |app: &str, token: &str| store.editor_access(app, token).unwrap();

        assert_eq!(access("/A/Cursor.app", "one"), Access::Waiting);
        assert_eq!(access("/A/Cursor.app", "one"), Access::Waiting);
        store.allow_editor("/A/Cursor.app").unwrap();
        assert_eq!(access("/A/Cursor.app", "one"), Access::Allowed);
        assert_eq!(access("/A/Cursor.app", "other"), Access::Waiting);
        assert_eq!(access("/A/Cursor.app", "one"), Access::Allowed);
        let known = store.known_editors().unwrap();
        assert_eq!(known, [("/A/Cursor.app".to_string(), Access::Waiting)]);
        store.refuse_editor("/A/Cursor.app").unwrap();
        assert_eq!(access("/A/Cursor.app", "one"), Access::Refused);

        // Connected from the app first: the first extension to show up claims the permission.
        store.allow_editor("/A/Code.app").unwrap();
        assert_eq!(access("/A/Code.app", "first"), Access::Allowed);
        assert_eq!(access("/A/Code.app", "second"), Access::Waiting);
        let bytes = fs::read(dir.path().join("test.db-wal")).unwrap();
        assert!(!bytes.windows(5).any(|w| w == b"first"));
    }
}
