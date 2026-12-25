//! Copies of env files that exist only in this app, for example with the values for production.
//! They are never written to the project's folder, and a scan never changes them.

use rusqlite::{OptionalExtension, params};

use crate::error::{Error, Result};
use crate::store::{NewFile, Store, context, insert_file, replace_content};
use crate::view::split;

const MAX_NAME: usize = 40;
/// The same limit that files on disk have.
const MAX_BYTES: usize = 1024 * 1024;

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
        // Names on disk start with `.env`. Without the dot, a copy can never be mistaken for one.
        let is_plain = !name.starts_with('.') && !name.contains(['/', ':']);
        let length = name.chars().count();
        if length == 0 || length > MAX_NAME || !is_plain || name.contains(char::is_control) {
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

    /// Replaces what a copy says. The version before it goes to its history.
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
        tx.commit()?;
        Ok(())
    }

    /// Deletes a copy with its history.
    pub fn delete_copy(&self, project: i64, path: &str) -> Result<()> {
        let query = "DELETE FROM files WHERE project_id = ?1 AND rel_path = ?2 AND copy = 1";
        if self.db.execute(query, params![project, path])? == 0 {
            return Err(Error::NotFound);
        }
        self.clear_log()
    }
}
