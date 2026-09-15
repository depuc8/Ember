use rusqlite::{params, OptionalExtension};

use super::Db;
use crate::error::AppResult;
use crate::timeutil;

/// Names of the rows in the `settings` table.
pub mod keys {
    /// Custom path to the kiwix-serve binary. Absent: use `<app data>/bin/`.
    pub const KIWIX_SERVE_PATH: &str = "kiwix_serve_path";
    /// Custom path to the llama-server binary. Absent: use `<app data>/bin/`.
    pub const LLAMA_SERVER_PATH: &str = "llama_server_path";
    /// The chosen `.gguf` model. Absent: use the first one in `<app data>/models/`.
    pub const MODEL_PATH: &str = "model_path";
    /// "1" once the user chose to carry on without chat on the setup screen.
    pub const READER_ONLY: &str = "reader_only";
    /// Id of the library the viewer and chat use by default.
    pub const ACTIVE_LIBRARY: &str = "active_library";
    /// Folder catalog downloads are saved to. Absent: `<app data>/libraries/`.
    pub const DOWNLOAD_DIR: &str = "download_dir";
    /// "1" while articles are shown with the dark rendering.
    pub const VIEWER_DARK: &str = "viewer_dark";
    /// Id of the conversation showing in the chat panel. Absent: a new chat.
    pub const ACTIVE_CONVERSATION: &str = "active_conversation";
    /// Which libraries answers draw on: "active", "all" or "off". Absent: "active".
    pub const CHAT_SOURCES: &str = "chat_sources";
}

impl Db {
    pub fn get_setting(&self, key: &str) -> AppResult<Option<String>> {
        self.with(|conn| {
            conn.query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
        })
    }

    pub fn set_setting(&self, key: &str, value: &str) -> AppResult<()> {
        let now = timeutil::now_rfc3339();
        self.with(|conn| {
            conn.execute(
                "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
                params![key, value, now],
            )
        })?;
        Ok(())
    }

    pub fn delete_setting(&self, key: &str) -> AppResult<()> {
        self.with(|conn| conn.execute("DELETE FROM settings WHERE key = ?1", params![key]))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::format_description::well_known::Rfc3339;
    use time::OffsetDateTime;

    #[test]
    fn a_missing_setting_reads_as_none() {
        let db = Db::open_in_memory();
        assert_eq!(db.get_setting("nope").unwrap(), None);
    }

    #[test]
    fn settings_round_trip_and_overwrite() {
        let db = Db::open_in_memory();
        db.set_setting(keys::MODEL_PATH, "/models/a.gguf").unwrap();
        db.set_setting(keys::MODEL_PATH, "/models/b.gguf").unwrap();
        assert_eq!(
            db.get_setting(keys::MODEL_PATH).unwrap().as_deref(),
            Some("/models/b.gguf")
        );
    }

    #[test]
    fn deleting_a_setting_removes_it() {
        let db = Db::open_in_memory();
        db.set_setting(keys::READER_ONLY, "1").unwrap();
        db.delete_setting(keys::READER_ONLY).unwrap();
        assert_eq!(db.get_setting(keys::READER_ONLY).unwrap(), None);
        // Deleting something that is not there is not an error.
        db.delete_setting(keys::READER_ONLY).unwrap();
    }

    #[test]
    fn updated_at_is_a_real_rfc3339_timestamp() {
        let db = Db::open_in_memory();
        db.set_setting("k", "v").unwrap();
        let stamp: String = db
            .with(|conn| {
                conn.query_row("SELECT updated_at FROM settings WHERE key = 'k'", [], |r| {
                    r.get(0)
                })
            })
            .unwrap();
        OffsetDateTime::parse(&stamp, &Rfc3339).expect("updated_at parses as RFC 3339");
    }
}
