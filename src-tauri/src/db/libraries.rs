use rusqlite::{params, OptionalExtension, Row};

use super::Db;
use crate::error::AppResult;
use crate::timeutil;

/// How an archive came to be in the library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LibrarySource {
    /// Picked from somewhere on disk. Ember never deletes these.
    File,
    /// Found in one of Ember's own library folders.
    Folder,
    /// Downloaded by Ember from the catalog.
    Download,
}

impl LibrarySource {
    fn as_str(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Folder => "folder",
            Self::Download => "download",
        }
    }

    fn parse(value: &str) -> Self {
        match value {
            "folder" => Self::Folder,
            "download" => Self::Download,
            _ => Self::File,
        }
    }
}

/// What kiwix-serve reported about an archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryMeta {
    /// The name the archive is served under: `/content/<book_name>/…`.
    pub book_name: String,
    pub title: String,
    pub description: String,
    pub languages: Vec<String>,
    pub category: String,
    pub creator: String,
    pub publisher: String,
    pub published_at: Option<String>,
    pub article_count: Option<u64>,
    pub media_count: Option<u64>,
    pub has_fulltext_index: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryRow {
    /// The UUID from the ZIM header.
    pub id: String,
    pub path: String,
    pub source: LibrarySource,
    /// Removed from the list by the user while its file stays in a folder
    /// Ember scans. Kept so the scan does not bring it back.
    pub ignored: bool,
    pub added_at: String,
    /// `None` until kiwix-serve has reported on the archive.
    pub meta: Option<LibraryMeta>,
    /// When the metadata was read.
    pub metadata_at: Option<String>,
    /// Why kiwix-serve could not serve the archive, if it could not.
    pub error: Option<String>,
}

const COLUMNS: &str = "id, path, source, ignored, added_at, book_name, title, description, \
     languages, category, creator, publisher, published_at, article_count, media_count, \
     has_fulltext_index, metadata_at, error";

fn read_row(row: &Row<'_>) -> rusqlite::Result<LibraryRow> {
    let book_name: Option<String> = row.get(5)?;
    let meta = match book_name {
        None => None,
        Some(book_name) => Some(LibraryMeta {
            book_name,
            title: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
            description: row.get::<_, Option<String>>(7)?.unwrap_or_default(),
            languages: row
                .get::<_, Option<String>>(8)?
                .unwrap_or_default()
                .split(',')
                .filter(|code| !code.is_empty())
                .map(str::to_owned)
                .collect(),
            category: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
            creator: row.get::<_, Option<String>>(10)?.unwrap_or_default(),
            publisher: row.get::<_, Option<String>>(11)?.unwrap_or_default(),
            published_at: row.get(12)?,
            article_count: row.get::<_, Option<i64>>(13)?.map(|n| n.max(0) as u64),
            media_count: row.get::<_, Option<i64>>(14)?.map(|n| n.max(0) as u64),
            has_fulltext_index: row.get(15)?,
        }),
    };
    Ok(LibraryRow {
        id: row.get(0)?,
        path: row.get(1)?,
        source: LibrarySource::parse(&row.get::<_, String>(2)?),
        ignored: row.get(3)?,
        added_at: row.get(4)?,
        meta,
        metadata_at: row.get(16)?,
        error: row.get(17)?,
    })
}

impl Db {
    /// Every archive, in the order they were added, including ignored ones.
    pub fn all_libraries(&self) -> AppResult<Vec<LibraryRow>> {
        self.with(|conn| {
            let mut stmt = conn.prepare(&format!(
                "SELECT {COLUMNS} FROM libraries ORDER BY added_at, rowid"
            ))?;
            let rows = stmt.query_map([], read_row)?;
            rows.collect()
        })
    }

    pub fn library(&self, id: &str) -> AppResult<Option<LibraryRow>> {
        self.with(|conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM libraries WHERE id = ?1"),
                params![id],
                read_row,
            )
            .optional()
        })
    }

    pub fn library_by_path(&self, path: &str) -> AppResult<Option<LibraryRow>> {
        self.with(|conn| {
            conn.query_row(
                &format!("SELECT {COLUMNS} FROM libraries WHERE path = ?1"),
                params![path],
                read_row,
            )
            .optional()
        })
    }

    pub fn insert_library(&self, id: &str, path: &str, source: LibrarySource) -> AppResult<()> {
        let now = timeutil::now_rfc3339();
        self.with(|conn| {
            conn.execute(
                "INSERT INTO libraries (id, path, source, added_at) VALUES (?1, ?2, ?3, ?4)",
                params![id, path, source.as_str(), now],
            )
        })?;
        Ok(())
    }

    pub fn delete_library(&self, id: &str) -> AppResult<()> {
        self.with(|conn| conn.execute("DELETE FROM libraries WHERE id = ?1", params![id]))?;
        Ok(())
    }

    pub fn set_library_ignored(&self, id: &str, ignored: bool) -> AppResult<()> {
        self.with(|conn| {
            conn.execute(
                "UPDATE libraries SET ignored = ?2 WHERE id = ?1",
                params![id, ignored],
            )
        })?;
        Ok(())
    }

    /// Point an archive at a new location, for a file that was moved.
    pub fn set_library_path(&self, id: &str, path: &str, source: LibrarySource) -> AppResult<()> {
        self.with(|conn| {
            conn.execute(
                "UPDATE libraries SET path = ?2, source = ?3 WHERE id = ?1",
                params![id, path, source.as_str()],
            )
        })?;
        Ok(())
    }

    /// Store what kiwix-serve reported, and clear any earlier error.
    pub fn set_library_metadata(&self, id: &str, meta: &LibraryMeta) -> AppResult<()> {
        let now = timeutil::now_rfc3339();
        self.with(|conn| {
            conn.execute(
                "UPDATE libraries SET
                    book_name = ?2, title = ?3, description = ?4, languages = ?5, category = ?6,
                    creator = ?7, publisher = ?8, published_at = ?9, article_count = ?10,
                    media_count = ?11, has_fulltext_index = ?12, metadata_at = ?13, error = NULL
                 WHERE id = ?1",
                params![
                    id,
                    meta.book_name,
                    meta.title,
                    meta.description,
                    meta.languages.join(","),
                    meta.category,
                    meta.creator,
                    meta.publisher,
                    meta.published_at,
                    meta.article_count.map(|n| n as i64),
                    meta.media_count.map(|n| n as i64),
                    meta.has_fulltext_index,
                    now,
                ],
            )
        })?;
        Ok(())
    }

    pub fn set_library_error(&self, id: &str, error: Option<&str>) -> AppResult<()> {
        self.with(|conn| {
            conn.execute(
                "UPDATE libraries SET error = ?2 WHERE id = ?1",
                params![id, error],
            )
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> LibraryMeta {
        LibraryMeta {
            book_name: "wikipedia_ts_all_maxi_2026-07".to_owned(),
            title: "Wikipedia".to_owned(),
            description: "offline version of Wikipedia in Tsonga".to_owned(),
            languages: vec!["tso".to_owned()],
            category: "wikipedia".to_owned(),
            creator: "Wikipedia".to_owned(),
            publisher: "openZIM".to_owned(),
            published_at: Some("2026-07-06T00:00:00Z".to_owned()),
            article_count: Some(1368),
            media_count: Some(1533),
            has_fulltext_index: Some(true),
        }
    }

    #[test]
    fn a_new_library_has_no_metadata_until_it_is_reported() {
        let db = Db::open_in_memory();
        db.insert_library("id-1", "/z/a.zim", LibrarySource::File)
            .unwrap();

        let row = db.library("id-1").unwrap().unwrap();
        assert_eq!(row.path, "/z/a.zim");
        assert_eq!(row.source, LibrarySource::File);
        assert!(!row.ignored);
        assert_eq!(row.meta, None);
        assert_eq!(row.metadata_at, None);
        assert_eq!(row.error, None);
        time::OffsetDateTime::parse(
            &row.added_at,
            &time::format_description::well_known::Rfc3339,
        )
        .expect("added_at is RFC 3339");
    }

    #[test]
    fn metadata_round_trips_and_clears_an_earlier_error() {
        let db = Db::open_in_memory();
        db.insert_library("id-1", "/z/a.zim", LibrarySource::Download)
            .unwrap();
        db.set_library_error("id-1", Some("kiwix-serve could not read it"))
            .unwrap();
        db.set_library_metadata("id-1", &meta()).unwrap();

        let row = db.library("id-1").unwrap().unwrap();
        assert_eq!(row.meta, Some(meta()));
        assert!(row.metadata_at.is_some());
        assert_eq!(row.error, None);
        assert_eq!(row.source, LibrarySource::Download);
    }

    #[test]
    fn unknown_values_stay_unknown() {
        let db = Db::open_in_memory();
        db.insert_library("id-1", "/z/a.zim", LibrarySource::File)
            .unwrap();
        let sparse = LibraryMeta {
            languages: vec!["eng".to_owned(), "fra".to_owned()],
            published_at: None,
            article_count: None,
            media_count: None,
            has_fulltext_index: None,
            ..meta()
        };
        db.set_library_metadata("id-1", &sparse).unwrap();
        assert_eq!(db.library("id-1").unwrap().unwrap().meta, Some(sparse));
    }

    #[test]
    fn the_same_archive_or_path_cannot_be_added_twice() {
        let db = Db::open_in_memory();
        db.insert_library("id-1", "/z/a.zim", LibrarySource::File)
            .unwrap();
        assert!(db
            .insert_library("id-1", "/z/copy.zim", LibrarySource::File)
            .is_err());
        assert!(db
            .insert_library("id-2", "/z/a.zim", LibrarySource::File)
            .is_err());
        assert_eq!(db.all_libraries().unwrap().len(), 1);
    }

    #[test]
    fn lists_in_the_order_added_and_finds_by_path() {
        let db = Db::open_in_memory();
        for (id, path) in [("b", "/z/b.zim"), ("a", "/z/a.zim"), ("c", "/z/c.zim")] {
            db.insert_library(id, path, LibrarySource::Folder).unwrap();
        }
        let ids: Vec<_> = db
            .all_libraries()
            .unwrap()
            .into_iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(ids, ["b", "a", "c"]);
        assert_eq!(db.library_by_path("/z/a.zim").unwrap().unwrap().id, "a");
        assert_eq!(db.library_by_path("/z/nope.zim").unwrap(), None);
        assert_eq!(db.library("nope").unwrap(), None);
    }

    #[test]
    fn ignoring_moving_and_deleting() {
        let db = Db::open_in_memory();
        db.insert_library("id-1", "/z/a.zim", LibrarySource::Folder)
            .unwrap();

        db.set_library_ignored("id-1", true).unwrap();
        assert!(db.library("id-1").unwrap().unwrap().ignored);
        db.set_library_ignored("id-1", false).unwrap();
        assert!(!db.library("id-1").unwrap().unwrap().ignored);

        db.set_library_path("id-1", "/elsewhere/a.zim", LibrarySource::File)
            .unwrap();
        let row = db.library("id-1").unwrap().unwrap();
        assert_eq!(
            (row.path.as_str(), row.source),
            ("/elsewhere/a.zim", LibrarySource::File)
        );

        db.delete_library("id-1").unwrap();
        assert_eq!(db.library("id-1").unwrap(), None);
        db.delete_library("id-1").unwrap();
    }
}
