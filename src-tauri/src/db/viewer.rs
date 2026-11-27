use rusqlite::{params, Row};
use serde::{Deserialize, Serialize};

use super::Db;
use crate::error::AppResult;
use crate::timeutil;

/// How many visited pages are kept. Older ones are dropped as new ones arrive.
pub const HISTORY_LIMIT: usize = 1000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Bookmark {
    pub id: i64,
    pub library_id: String,
    /// Path of the page inside its library, e.g. `A/Water`.
    pub path: String,
    pub title: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub library_id: String,
    pub path: String,
    pub title: String,
    pub visited_at: String,
}

/// One tab as it is saved between runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTab {
    pub library_id: String,
    pub path: String,
    pub title: String,
    /// The tab that was selected. At most one.
    pub active: bool,
}

fn read_bookmark(row: &Row<'_>) -> rusqlite::Result<Bookmark> {
    Ok(Bookmark {
        id: row.get(0)?,
        library_id: row.get(1)?,
        path: row.get(2)?,
        title: row.get(3)?,
        created_at: row.get(4)?,
    })
}

fn read_history(row: &Row<'_>) -> rusqlite::Result<HistoryEntry> {
    Ok(HistoryEntry {
        id: row.get(0)?,
        library_id: row.get(1)?,
        path: row.get(2)?,
        title: row.get(3)?,
        visited_at: row.get(4)?,
    })
}

impl Db {
    // --- bookmarks -----------------------------------------------------------

    /// Bookmarks, newest first.
    pub fn bookmarks(&self) -> AppResult<Vec<Bookmark>> {
        self.with(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, library_id, path, title, created_at FROM bookmarks
                 ORDER BY created_at DESC, id DESC",
            )?;
            let rows = stmt.query_map([], read_bookmark)?;
            rows.collect()
        })
    }

    /// Bookmark a page. Bookmarking it again just updates the title.
    pub fn add_bookmark(&self, library_id: &str, path: &str, title: &str) -> AppResult<Bookmark> {
        let now = timeutil::now_rfc3339();
        self.with(|conn| {
            conn.execute(
                "INSERT INTO bookmarks (library_id, path, title, created_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (library_id, path) DO UPDATE SET title = excluded.title",
                params![library_id, path, title, now],
            )?;
            conn.query_row(
                "SELECT id, library_id, path, title, created_at FROM bookmarks
                 WHERE library_id = ?1 AND path = ?2",
                params![library_id, path],
                read_bookmark,
            )
        })
    }

    pub fn remove_bookmark(&self, id: i64) -> AppResult<()> {
        self.with(|conn| conn.execute("DELETE FROM bookmarks WHERE id = ?1", params![id]))?;
        Ok(())
    }

    // --- history -------------------------------------------------------------

    /// Visited pages, most recent first.
    pub fn history(&self, limit: usize) -> AppResult<Vec<HistoryEntry>> {
        self.with(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, library_id, path, title, visited_at FROM history
                 ORDER BY visited_at DESC, id DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![limit as i64], read_history)?;
            rows.collect()
        })
    }

    /// Record a visit. A page reports itself more than once while loading
    /// (its title can arrive late), so a visit to the page that is already
    /// the newest entry updates that entry instead of adding another.
    pub fn record_visit(&self, library_id: &str, path: &str, title: &str) -> AppResult<()> {
        let now = timeutil::now_rfc3339();
        self.with(|conn| {
            let newest: Option<(i64, String, String)> = conn
                .query_row(
                    "SELECT id, library_id, path FROM history ORDER BY visited_at DESC, id DESC LIMIT 1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .ok();
            match newest {
                Some((id, newest_library, newest_path))
                    if newest_library == library_id && newest_path == path =>
                {
                    conn.execute(
                        "UPDATE history SET title = ?2, visited_at = ?3 WHERE id = ?1",
                        params![id, title, now],
                    )?;
                }
                _ => {
                    conn.execute(
                        "INSERT INTO history (library_id, path, title, visited_at) VALUES (?1, ?2, ?3, ?4)",
                        params![library_id, path, title, now],
                    )?;
                    conn.execute(
                        "DELETE FROM history WHERE id NOT IN
                            (SELECT id FROM history ORDER BY visited_at DESC, id DESC LIMIT ?1)",
                        params![HISTORY_LIMIT as i64],
                    )?;
                }
            }
            Ok(())
        })
    }

    pub fn remove_history_entry(&self, id: i64) -> AppResult<()> {
        self.with(|conn| conn.execute("DELETE FROM history WHERE id = ?1", params![id]))?;
        Ok(())
    }

    pub fn clear_history(&self) -> AppResult<()> {
        self.with(|conn| conn.execute("DELETE FROM history", []))?;
        Ok(())
    }

    // --- tabs ----------------------------------------------------------------

    /// The tabs that were open last time, in order.
    pub fn saved_tabs(&self) -> AppResult<Vec<SavedTab>> {
        self.with(|conn| {
            let mut stmt =
                conn.prepare("SELECT library_id, path, title, active FROM tabs ORDER BY position")?;
            let rows = stmt.query_map([], |row| {
                Ok(SavedTab {
                    library_id: row.get(0)?,
                    path: row.get(1)?,
                    title: row.get(2)?,
                    active: row.get(3)?,
                })
            })?;
            rows.collect()
        })
    }

    /// Replace the saved tabs with `tabs`, all or nothing.
    pub fn save_tabs(&self, tabs: &[SavedTab]) -> AppResult<()> {
        self.with(|conn| {
            let tx = conn.unchecked_transaction()?;
            tx.execute("DELETE FROM tabs", [])?;
            // Only the first tab marked active is kept as such.
            let mut active_seen = false;
            for (position, tab) in tabs.iter().enumerate() {
                let active = tab.active && !active_seen;
                active_seen |= active;
                tx.execute(
                    "INSERT INTO tabs (position, library_id, path, title, active)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![position as i64, tab.library_id, tab.path, tab.title, active],
                )?;
            }
            tx.commit()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookmarks_are_listed_newest_first_and_are_unique_per_page() {
        let db = Db::open_in_memory();
        let water = db.add_bookmark("lib-1", "A/Water", "Water").unwrap();
        db.add_bookmark("lib-1", "A/Fire", "Fire").unwrap();
        db.add_bookmark("lib-2", "A/Water", "Water (other library)")
            .unwrap();

        // Bookmarking the same page again renames it instead of duplicating it.
        let again = db.add_bookmark("lib-1", "A/Water", "Water, H2O").unwrap();
        assert_eq!(again.id, water.id);
        assert_eq!(again.created_at, water.created_at);

        let listed = db.bookmarks().unwrap();
        assert_eq!(listed.len(), 3);
        assert!(listed.iter().any(|b| b.title == "Water, H2O"));
        assert!(!listed.iter().any(|b| b.title == "Water"));

        db.remove_bookmark(water.id).unwrap();
        db.remove_bookmark(water.id).unwrap();
        assert_eq!(db.bookmarks().unwrap().len(), 2);
    }

    #[test]
    fn a_page_reporting_itself_twice_is_one_visit_with_the_later_title() {
        let db = Db::open_in_memory();
        db.record_visit("lib", "A/Water", "").unwrap();
        db.record_visit("lib", "A/Water", "Water").unwrap();

        let history = db.history(10).unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].title, "Water");
        time::OffsetDateTime::parse(
            &history[0].visited_at,
            &time::format_description::well_known::Rfc3339,
        )
        .expect("visited_at is RFC 3339");
    }

    #[test]
    fn returning_to_a_page_later_is_a_new_visit() {
        let db = Db::open_in_memory();
        for path in ["A/Water", "A/Fire", "A/Water"] {
            db.record_visit("lib", path, path).unwrap();
        }
        let paths: Vec<_> = db
            .history(10)
            .unwrap()
            .into_iter()
            .map(|h| h.path)
            .collect();
        assert_eq!(paths, ["A/Water", "A/Fire", "A/Water"]);
        assert_eq!(db.history(2).unwrap().len(), 2);
    }

    #[test]
    fn the_same_path_in_another_library_is_a_different_page() {
        let db = Db::open_in_memory();
        db.record_visit("lib-1", "A/Water", "Water").unwrap();
        db.record_visit("lib-2", "A/Water", "Water").unwrap();
        assert_eq!(db.history(10).unwrap().len(), 2);
    }

    #[test]
    fn history_is_capped_keeping_the_newest() {
        let db = Db::open_in_memory();
        for i in 0..HISTORY_LIMIT + 25 {
            db.record_visit("lib", &format!("A/{i}"), "t").unwrap();
        }
        let history = db.history(usize::MAX >> 1).unwrap();
        assert_eq!(history.len(), HISTORY_LIMIT);
        assert_eq!(history[0].path, format!("A/{}", HISTORY_LIMIT + 24));
        assert_eq!(history.last().unwrap().path, "A/25");
    }

    #[test]
    fn history_entries_can_be_removed_one_by_one_or_all_at_once() {
        let db = Db::open_in_memory();
        db.record_visit("lib", "A/Water", "Water").unwrap();
        db.record_visit("lib", "A/Fire", "Fire").unwrap();
        let fire = db.history(10).unwrap()[0].id;

        db.remove_history_entry(fire).unwrap();
        assert_eq!(db.history(10).unwrap().len(), 1);
        db.clear_history().unwrap();
        assert!(db.history(10).unwrap().is_empty());
    }

    fn tab(path: &str, active: bool) -> SavedTab {
        SavedTab {
            library_id: "lib".to_owned(),
            path: path.to_owned(),
            title: path.to_owned(),
            active,
        }
    }

    #[test]
    fn tabs_are_saved_in_order_and_replaced_as_a_whole() {
        let db = Db::open_in_memory();
        assert!(db.saved_tabs().unwrap().is_empty());

        let first = vec![
            tab("A/One", false),
            tab("A/Two", true),
            tab("A/Three", false),
        ];
        db.save_tabs(&first).unwrap();
        assert_eq!(db.saved_tabs().unwrap(), first);

        let second = vec![tab("A/Only", true)];
        db.save_tabs(&second).unwrap();
        assert_eq!(db.saved_tabs().unwrap(), second);

        db.save_tabs(&[]).unwrap();
        assert!(db.saved_tabs().unwrap().is_empty());
    }

    #[test]
    fn at_most_one_saved_tab_is_active() {
        let db = Db::open_in_memory();
        db.save_tabs(&[tab("A/One", true), tab("A/Two", true)])
            .unwrap();
        let active: Vec<_> = db
            .saved_tabs()
            .unwrap()
            .into_iter()
            .map(|t| t.active)
            .collect();
        assert_eq!(active, [true, false]);
    }
}
