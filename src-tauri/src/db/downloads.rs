use rusqlite::{params, OptionalExtension, Row};

use super::Db;
use crate::error::AppResult;
use crate::timeutil;

/// The states a download can be in between app runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadState {
    Downloading,
    Paused,
    Failed,
}

impl DownloadState {
    fn as_str(self) -> &'static str {
        match self {
            Self::Downloading => "downloading",
            Self::Paused => "paused",
            Self::Failed => "failed",
        }
    }

    fn parse(value: &str) -> Self {
        match value {
            "downloading" => Self::Downloading,
            "failed" => Self::Failed,
            _ => Self::Paused,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadRow {
    /// The UUID of the book in the catalog.
    pub id: String,
    /// Direct URL of the `.zim` file.
    pub url: String,
    pub file_name: String,
    pub dest_dir: String,
    pub title: String,
    pub total_bytes: Option<u64>,
    /// Expected checksum, once it has been fetched.
    pub sha256: Option<String>,
    pub state: DownloadState,
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

const COLUMNS: &str = "id, url, file_name, dest_dir, title, total_bytes, sha256, state, error, \
     created_at, updated_at";

fn read_row(row: &Row<'_>) -> rusqlite::Result<DownloadRow> {
    Ok(DownloadRow {
        id: row.get(0)?,
        url: row.get(1)?,
        file_name: row.get(2)?,
        dest_dir: row.get(3)?,
        title: row.get(4)?,
        total_bytes: row.get::<_, Option<i64>>(5)?.map(|n| n.max(0) as u64),
        sha256: row.get(6)?,
        state: DownloadState::parse(&row.get::<_, String>(7)?),
        error: row.get(8)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
    })
}

/// What is needed to start tracking a download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDownload<'a> {
    pub id: &'a str,
    pub url: &'a str,
    pub file_name: &'a str,
    pub dest_dir: &'a str,
    pub title: &'a str,
    pub total_bytes: Option<u64>,
}

impl Db {
    pub fn insert_download(&self, new: &NewDownload<'_>) -> AppResult<()> {
        let now = timeutil::now_rfc3339();
        self.with(|conn| {
            conn.execute(
                "INSERT INTO downloads
                    (id, url, file_name, dest_dir, title, total_bytes, state, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'downloading', ?7, ?7)",
                params![
                    new.id,
                    new.url,
                    new.file_name,
                    new.dest_dir,
                    new.title,
                    new.total_bytes.map(|n| n as i64),
                    now
                ],
            )
        })?;
        Ok(())
    }

    /// Unfinished downloads, oldest first.
    pub fn downloads(&self) -> AppResult<Vec<DownloadRow>> {
        self.with(|conn| {
            let mut stmt = conn.prepare(&format!(
                "SELECT {COLUMNS} FROM downloads ORDER BY created_at, rowid"
            ))?;
            let rows = stmt.query_map([], read_row)?;
            rows.collect()
        })
    }

    pub fn download(&self, id: &str) -> AppResult<Option<DownloadRow>> {
        self.with(|conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM downloads WHERE id = ?1"),
                params![id],
                read_row,
            )
            .optional()
        })
    }

    pub fn set_download_state(
        &self,
        id: &str,
        state: DownloadState,
        error: Option<&str>,
    ) -> AppResult<()> {
        let now = timeutil::now_rfc3339();
        self.with(|conn| {
            conn.execute(
                "UPDATE downloads SET state = ?2, error = ?3, updated_at = ?4 WHERE id = ?1",
                params![id, state.as_str(), error, now],
            )
        })?;
        Ok(())
    }

    /// Record facts learned from the server so a resume does not need to ask again.
    pub fn set_download_facts(
        &self,
        id: &str,
        total_bytes: Option<u64>,
        sha256: Option<&str>,
    ) -> AppResult<()> {
        self.with(|conn| {
            conn.execute(
                "UPDATE downloads SET
                    total_bytes = coalesce(?2, total_bytes),
                    sha256 = coalesce(?3, sha256)
                 WHERE id = ?1",
                params![id, total_bytes.map(|n| n as i64), sha256],
            )
        })?;
        Ok(())
    }

    pub fn delete_download(&self, id: &str) -> AppResult<()> {
        self.with(|conn| conn.execute("DELETE FROM downloads WHERE id = ?1", params![id]))?;
        Ok(())
    }

    /// A download still marked as running when the app starts was cut off
    /// by the app closing. Mark those as paused so they can be resumed.
    pub fn pause_interrupted_downloads(&self) -> AppResult<usize> {
        let now = timeutil::now_rfc3339();
        self.with(|conn| {
            conn.execute(
                "UPDATE downloads SET state = 'paused', error = NULL, updated_at = ?1
                 WHERE state = 'downloading'",
                params![now],
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new(id: &'static str) -> NewDownload<'static> {
        NewDownload {
            id,
            url: "https://download.kiwix.org/zim/wikipedia/x.zim",
            file_name: "x.zim",
            dest_dir: "/data/libraries",
            title: "Wikipedia",
            total_bytes: Some(1000),
        }
    }

    #[test]
    fn a_new_download_starts_as_downloading() {
        let db = Db::open_in_memory();
        db.insert_download(&new("a")).unwrap();
        let row = db.download("a").unwrap().unwrap();
        assert_eq!(row.state, DownloadState::Downloading);
        assert_eq!(row.total_bytes, Some(1000));
        assert_eq!(row.sha256, None);
        assert_eq!(row.error, None);
        assert_eq!(row.created_at, row.updated_at);
    }

    #[test]
    fn the_same_book_cannot_be_downloaded_twice_at_once() {
        let db = Db::open_in_memory();
        db.insert_download(&new("a")).unwrap();
        assert!(db.insert_download(&new("a")).is_err());
    }

    #[test]
    fn state_and_error_are_updated_together() {
        let db = Db::open_in_memory();
        db.insert_download(&new("a")).unwrap();
        db.set_download_state("a", DownloadState::Failed, Some("connection reset"))
            .unwrap();
        let row = db.download("a").unwrap().unwrap();
        assert_eq!(row.state, DownloadState::Failed);
        assert_eq!(row.error.as_deref(), Some("connection reset"));

        db.set_download_state("a", DownloadState::Downloading, None)
            .unwrap();
        let row = db.download("a").unwrap().unwrap();
        assert_eq!((row.state, row.error), (DownloadState::Downloading, None));
    }

    #[test]
    fn facts_fill_in_without_erasing_what_is_known() {
        let db = Db::open_in_memory();
        db.insert_download(&new("a")).unwrap();
        db.set_download_facts("a", None, Some("abc123")).unwrap();
        db.set_download_facts("a", Some(2000), None).unwrap();
        let row = db.download("a").unwrap().unwrap();
        assert_eq!(row.total_bytes, Some(2000));
        assert_eq!(row.sha256.as_deref(), Some("abc123"));
    }

    #[test]
    fn interrupted_downloads_become_paused_and_others_are_left_alone() {
        let db = Db::open_in_memory();
        for id in ["running", "paused", "failed"] {
            db.insert_download(&new(id)).unwrap();
        }
        db.set_download_state("paused", DownloadState::Paused, None)
            .unwrap();
        db.set_download_state("failed", DownloadState::Failed, Some("boom"))
            .unwrap();

        assert_eq!(db.pause_interrupted_downloads().unwrap(), 1);
        let states: Vec<_> = db
            .downloads()
            .unwrap()
            .into_iter()
            .map(|r| (r.id, r.state, r.error))
            .collect();
        assert_eq!(
            states,
            [
                ("running".to_owned(), DownloadState::Paused, None),
                ("paused".to_owned(), DownloadState::Paused, None),
                (
                    "failed".to_owned(),
                    DownloadState::Failed,
                    Some("boom".to_owned())
                ),
            ]
        );
    }

    #[test]
    fn deleting_removes_the_row() {
        let db = Db::open_in_memory();
        db.insert_download(&new("a")).unwrap();
        db.delete_download("a").unwrap();
        assert_eq!(db.download("a").unwrap(), None);
        assert!(db.downloads().unwrap().is_empty());
    }
}
