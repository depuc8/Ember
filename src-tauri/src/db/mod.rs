//! The SQLite database: opening, schema migrations, and moving aside a
//! database file that does not belong to this version of Ember.

mod chat;
mod downloads;
mod libraries;
mod settings;
mod viewer;

pub use chat::{
    ChatMessage, ChatRole, ConversationSummary, Grounding, MessageSource, MessageStatus,
};
pub use downloads::{DownloadRow, DownloadState, NewDownload};
pub use libraries::{LibraryMeta, LibraryRow, LibrarySource};
pub use settings::keys;
pub use viewer::{Bookmark, HistoryEntry, SavedTab, HISTORY_LIMIT};

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use rusqlite::{Connection, OpenFlags};

use crate::error::{AppError, AppResult};
use crate::timeutil;

/// Stored in the database header (`PRAGMA application_id`) so Ember can tell
/// its own database from any other SQLite file with the same name. "EMBR".
pub const APPLICATION_ID: i32 = 0x454D_4252;

/// Schema migrations, applied in order. The index of the last applied one,
/// plus one, is stored in `PRAGMA user_version`. Only ever append to this
/// list, and only add a table in the milestone that starts using it.
const MIGRATIONS: &[&str] = &[
    // 1: key/value settings
    "CREATE TABLE settings (
        key        TEXT PRIMARY KEY NOT NULL,
        value      TEXT NOT NULL,
        updated_at TEXT NOT NULL
     ) STRICT, WITHOUT ROWID;",
    // 2: the ZIM archives in the library. `id` is the UUID from the ZIM
    // header. The metadata columns hold what kiwix-serve last reported and
    // stay NULL until it has.
    "CREATE TABLE libraries (
        id                 TEXT PRIMARY KEY NOT NULL,
        path               TEXT NOT NULL UNIQUE,
        source             TEXT NOT NULL CHECK (source IN ('file', 'folder', 'download')),
        ignored            INTEGER NOT NULL DEFAULT 0,
        added_at           TEXT NOT NULL,
        book_name          TEXT,
        title              TEXT,
        description        TEXT,
        languages          TEXT,
        category           TEXT,
        creator            TEXT,
        publisher          TEXT,
        published_at       TEXT,
        article_count      INTEGER,
        media_count        INTEGER,
        has_fulltext_index INTEGER,
        metadata_at        TEXT,
        error              TEXT
     ) STRICT;",
    // 3: downloads that are not finished. A finished download becomes a row
    // in `libraries`; a cancelled one is deleted.
    "CREATE TABLE downloads (
        id          TEXT PRIMARY KEY NOT NULL,
        url         TEXT NOT NULL,
        file_name   TEXT NOT NULL,
        dest_dir    TEXT NOT NULL,
        title       TEXT NOT NULL,
        total_bytes INTEGER,
        sha256      TEXT,
        state       TEXT NOT NULL CHECK (state IN ('downloading', 'paused', 'failed')),
        error       TEXT,
        created_at  TEXT NOT NULL,
        updated_at  TEXT NOT NULL
     ) STRICT;",
    // 4: the article viewer. A page is identified by the library it is in
    // and its path inside that library, so entries survive a renamed file
    // or a kiwix-serve restart.
    "CREATE TABLE bookmarks (
        id         INTEGER PRIMARY KEY,
        library_id TEXT NOT NULL,
        path       TEXT NOT NULL,
        title      TEXT NOT NULL,
        created_at TEXT NOT NULL,
        UNIQUE (library_id, path)
     ) STRICT;
     CREATE TABLE history (
        id         INTEGER PRIMARY KEY,
        library_id TEXT NOT NULL,
        path       TEXT NOT NULL,
        title      TEXT NOT NULL,
        visited_at TEXT NOT NULL
     ) STRICT;
     CREATE INDEX history_by_time ON history (visited_at DESC, id DESC);
     CREATE TABLE tabs (
        position   INTEGER PRIMARY KEY,
        library_id TEXT NOT NULL,
        path       TEXT NOT NULL,
        title      TEXT NOT NULL,
        active     INTEGER NOT NULL DEFAULT 0
     ) STRICT;",
    // 5: chat. An assistant message is created empty when its answer
    // starts and filled in as it is written.
    "CREATE TABLE conversations (
        id         TEXT PRIMARY KEY NOT NULL,
        title      TEXT NOT NULL,
        created_at TEXT NOT NULL,
        updated_at TEXT NOT NULL
     ) STRICT;
     CREATE TABLE messages (
        id              INTEGER PRIMARY KEY,
        conversation_id TEXT NOT NULL REFERENCES conversations (id) ON DELETE CASCADE,
        role            TEXT NOT NULL CHECK (role IN ('user', 'assistant')),
        content         TEXT NOT NULL,
        status          TEXT NOT NULL CHECK (status IN ('complete', 'streaming', 'stopped', 'error')),
        error           TEXT,
        created_at      TEXT NOT NULL
     ) STRICT;
     CREATE INDEX messages_by_conversation ON messages (conversation_id, id);",
    // 6: citations. How each answer was grounded, and the numbered sources
    // it was given, so its source cards come back with the conversation.
    "ALTER TABLE messages ADD COLUMN grounding TEXT
        CHECK (grounding IN ('sources', 'none_found', 'unavailable', 'off'));
     CREATE TABLE message_sources (
        message_id    INTEGER NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
        number        INTEGER NOT NULL,
        library_id    TEXT NOT NULL,
        library_title TEXT NOT NULL,
        path          TEXT NOT NULL,
        title         TEXT NOT NULL,
        excerpt       TEXT NOT NULL,
        PRIMARY KEY (message_id, number)
     ) STRICT;",
];

pub struct Db {
    conn: Mutex<Connection>,
}

pub struct Opened {
    pub db: Db,
    /// Set when an unrelated database was found at the path and moved aside.
    pub backed_up_to: Option<PathBuf>,
}

impl Db {
    /// Open (creating if needed) the database at `path` and bring its schema
    /// up to date. A file that is not an Ember database, such as one left by
    /// an earlier incompatible build, is renamed rather than touched.
    pub fn open(path: &Path) -> AppResult<Opened> {
        let backed_up_to = if is_foreign_database(path) {
            Some(move_aside(path)?)
        } else {
            None
        };

        let mut conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        migrate(&mut conn)?;

        Ok(Opened {
            db: Db {
                conn: Mutex::new(conn),
            },
            backed_up_to,
        })
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Db {
        let mut conn = Connection::open_in_memory().expect("in-memory database opens");
        conn.pragma_update(None, "foreign_keys", true)
            .expect("foreign keys can be enabled");
        migrate(&mut conn).expect("migrations apply");
        Db {
            conn: Mutex::new(conn),
        }
    }

    fn with<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> AppResult<T> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        Ok(f(&conn)?)
    }
}

fn migrate(conn: &mut Connection) -> AppResult<()> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let current = usize::try_from(current).unwrap_or(usize::MAX);
    if current > MIGRATIONS.len() {
        return Err(AppError::msg(format!(
            "the database was written by a newer version of Ember (schema {current}, this build understands {})",
            MIGRATIONS.len()
        )));
    }

    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (index + 1) as i64)?;
        tx.pragma_update(None, "application_id", APPLICATION_ID)?;
        tx.commit()?;
    }
    Ok(())
}

/// True if a file exists at `path` that Ember must not adopt: a SQLite
/// database carrying someone else's tables, or a file that is not a database
/// at all. A missing or empty file is fine to use.
fn is_foreign_database(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    let inspect = || -> rusqlite::Result<bool> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let application_id: i32 = conn.query_row("PRAGMA application_id", [], |row| row.get(0))?;
        if application_id == APPLICATION_ID {
            return Ok(false);
        }
        let tables: i64 = conn.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
            [],
            |row| row.get(0),
        )?;
        Ok(tables > 0)
    };
    // A file SQLite cannot read as a database is foreign by definition.
    inspect().unwrap_or(true)
}

/// Rename the database (and its WAL companions) so nothing is lost, and
/// return the new path of the main file.
fn move_aside(path: &Path) -> AppResult<PathBuf> {
    let stamp = timeutil::now_file_stamp();
    let backup = with_suffix(path, &format!(".backup-{stamp}"));
    std::fs::rename(path, &backup)?;
    for companion in ["-wal", "-shm"] {
        let from = with_suffix(path, companion);
        if from.exists() {
            std::fs::rename(&from, with_suffix(&backup, companion))?;
        }
    }
    Ok(backup)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_TABLES: [&str; 9] = [
        "bookmarks",
        "conversations",
        "downloads",
        "history",
        "libraries",
        "message_sources",
        "messages",
        "settings",
        "tabs",
    ];

    fn table_names(conn: &Connection) -> Vec<String> {
        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .unwrap();
        let names = stmt.query_map([], |row| row.get(0)).unwrap();
        names.map(Result::unwrap).collect()
    }

    #[test]
    fn creates_a_fresh_database_with_the_ember_application_id() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ember.db");

        let opened = Db::open(&path).unwrap();
        assert!(opened.backed_up_to.is_none());

        opened
            .db
            .with(|conn| {
                let id: i32 = conn.query_row("PRAGMA application_id", [], |r| r.get(0))?;
                let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
                assert_eq!(id, APPLICATION_ID);
                assert_eq!(version, MIGRATIONS.len() as i64);
                assert_eq!(table_names(conn), ALL_TABLES);
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn reopening_keeps_data_and_makes_no_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ember.db");

        let first = Db::open(&path).unwrap();
        first.db.set_setting("answer", "42").unwrap();
        drop(first);

        let second = Db::open(&path).unwrap();
        assert!(second.backed_up_to.is_none());
        assert_eq!(
            second.db.get_setting("answer").unwrap().as_deref(),
            Some("42")
        );
        let backups = std::fs::read_dir(dir.path())
            .unwrap()
            .filter(|entry| {
                let name = entry.as_ref().unwrap().file_name();
                name.to_string_lossy().contains("backup")
            })
            .count();
        assert_eq!(backups, 0);
    }

    #[test]
    fn a_database_from_another_schema_is_moved_aside_intact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ember.db");

        // An old-style database: WAL mode, its own tables, no application id.
        {
            let old = Connection::open(&path).unwrap();
            old.pragma_update(None, "journal_mode", "WAL").unwrap();
            old.execute_batch(
                "CREATE TABLE libraries (id TEXT PRIMARY KEY, name TEXT);
                 INSERT INTO libraries VALUES ('1', 'wikipedia');",
            )
            .unwrap();
        }

        let opened = Db::open(&path).unwrap();
        let backup = opened.backed_up_to.expect("old database is backed up");
        assert!(backup
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("ember.db.backup-"));

        // The new database has Ember's schema and none of the old rows.
        opened
            .db
            .with(|conn| {
                assert_eq!(table_names(conn), ALL_TABLES);
                let rows: i64 =
                    conn.query_row("SELECT count(*) FROM libraries", [], |r| r.get(0))?;
                assert_eq!(rows, 0);
                Ok(())
            })
            .unwrap();

        // The backup still holds the old data.
        let old = Connection::open(&backup).unwrap();
        let name: String = old
            .query_row("SELECT name FROM libraries", [], |r| r.get(0))
            .unwrap();
        assert_eq!(name, "wikipedia");
    }

    #[test]
    fn a_file_that_is_not_a_database_is_moved_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ember.db");
        std::fs::write(&path, b"this is definitely not a sqlite file, just text").unwrap();

        let opened = Db::open(&path).unwrap();
        let backup = opened.backed_up_to.expect("garbage file is backed up");
        assert_eq!(
            std::fs::read(backup).unwrap(),
            b"this is definitely not a sqlite file, just text"
        );
    }

    #[test]
    fn an_empty_file_is_adopted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ember.db");
        std::fs::write(&path, b"").unwrap();

        let opened = Db::open(&path).unwrap();
        assert!(opened.backed_up_to.is_none());
    }

    #[test]
    fn a_database_from_a_newer_ember_is_refused_not_modified() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ember.db");
        drop(Db::open(&path).unwrap());
        {
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "user_version", 9_999).unwrap();
        }

        let err = Db::open(&path).err().expect("newer schema is refused");
        assert!(err.to_string().contains("newer version"), "{err}");
        assert!(path.exists(), "the database is left where it was");
    }
}
