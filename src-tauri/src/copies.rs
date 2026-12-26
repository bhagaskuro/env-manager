//! Copies of env files that exist only in this app, for example with the values for production.
//! They are never written to the project's folder, and a scan never changes them.

use rusqlite::{OptionalExtension, params};
use zeroize::Zeroizing;

use crate::error::{Error, Result};
use crate::store::{NewFile, Store, context, insert_file, replace_content};
use crate::view::split;

const MAX_NAME: usize = 40;
/// The same limit that files on disk have.
pub(crate) const MAX_BYTES: usize = 1024 * 1024;

/// Names on disk start with `.env`. Without the dot, a copy can never be mistaken for one.
pub(crate) fn is_copy_name(name: &str) -> bool {
    let length = name.chars().count();
    let is_plain = !name.starts_with('.') && !name.contains(['/', ':']);
    length > 0 && length <= MAX_NAME && is_plain && !name.contains(char::is_control)
}

impl Store {
    /// Copies what an env file says now under a name of its own, and returns the copy's path.
    pub fn duplicate(
        &mut self,
        project: i64,
        path: &str,
        name: &str,
        now_ms: i64,
    ) -> Result<String> {
        let name = name.trim();
        if !is_copy_name(name) {
            return Err(Error::CopyName);
        }
        let content = self.file_text(project, path)?;
        let rel_path = format!("{}{name}", split(path).0);

        let tx = self.db.transaction()?;
        let query = "SELECT EXISTS (SELECT 1 FROM files \
                     WHERE project_id = ?1 AND rel_path = ?2 COLLATE NOCASE)";
        if tx.query_row(query, params![project, rel_path], |row| row.get(0))? {
            return Err(Error::CopyExists(name.to_string()));
        }
        let copy = NewFile {
            project,
            rel_path: &rel_path,
            template: false,
            copy: true,
            content: content.as_bytes(),
            updated_at: now_ms,
        };
        insert_file(&tx, &self.cipher, &copy)?;
        tx.commit()?;
        Ok(rel_path)
    }

    /// Replaces what a copy says. The version before it goes to its history, and edits that were
    /// kept until now are done with.
    pub fn save_copy(&mut self, project: i64, path: &str, text: &str, now_ms: i64) -> Result<()> {
        if text.len() > MAX_BYTES {
            return Err(Error::CopyTooLarge);
        }
        let tx = self.db.transaction()?;
        let query = "SELECT id, content FROM files \
                     WHERE project_id = ?1 AND rel_path = ?2 AND copy = 1";
        let saved = tx.query_row(query, params![project, path], |row| {
            Ok((row.get(0)?, row.get::<_, Vec<u8>>(1)?))
        });
        let (id, sealed) = saved.optional()?.ok_or(Error::NotFound)?;
        if *self.cipher.open(&sealed, &context(id))? != *text.as_bytes() {
            replace_content(&tx, &self.cipher, id, text.as_bytes(), now_ms)?;
        }
        tx.execute("UPDATE files SET draft = NULL WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    /// Keeps edits of a copy that aren't saved yet, so they are still there after a restart.
    /// `None` drops them.
    pub fn save_draft(&self, project: i64, path: &str, text: Option<&str>) -> Result<()> {
        if text.is_some_and(|text| text.len() > MAX_BYTES) {
            return Err(Error::CopyTooLarge);
        }
        let (id, _) = self.draft_row(project, path)?;
        let sealed = text.map(|text| self.cipher.seal(text.as_bytes(), &draft_context(id)));
        self.db.execute(
            "UPDATE files SET draft = ?2 WHERE id = ?1",
            params![id, sealed.transpose()?],
        )?;
        Ok(())
    }

    pub fn draft(&self, project: i64, path: &str) -> Result<Option<Zeroizing<String>>> {
        let (id, sealed) = self.draft_row(project, path)?;
        let Some(sealed) = sealed else {
            return Ok(None);
        };
        let plain = self.cipher.open(&sealed, &draft_context(id))?;
        let text = String::from_utf8_lossy(&plain).into_owned();
        Ok(Some(Zeroizing::new(text)))
    }

    fn draft_row(&self, project: i64, path: &str) -> Result<(i64, Option<Vec<u8>>)> {
        let query = "SELECT id, draft FROM files \
                     WHERE project_id = ?1 AND rel_path = ?2 AND copy = 1";
        let row = self.db.query_row(query, params![project, path], |row| {
            Ok((row.get(0)?, row.get(1)?))
        });
        row.optional()?.ok_or(Error::NotFound)
    }
}

fn draft_context(file_id: i64) -> String {
    format!("draft:{file_id}")
}
