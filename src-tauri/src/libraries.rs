//! The user's library of ZIM archives.
//!
//! Ember decides which files are in the library; kiwix-serve is the source
//! of everything said about them. The only things read from a file directly
//! are its ZIM signature and UUID. Title, language, article count and
//! whether there is a full-text index are taken from kiwix-serve's catalog
//! once it is serving the file, and never from the file name.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;

use crate::db::{keys, Db, LibraryMeta, LibraryRow, LibrarySource};
use crate::error::{AppError, AppResult};
use crate::helpers::Helpers;
use crate::opds::{self, Feed};
use crate::paths::AppPaths;
use crate::supervisor::{ServiceId, ServiceState};
use crate::zim;

const UNREADABLE: &str =
    "kiwix-serve could not read this archive. It may be damaged or incomplete.";

/// One archive as shown in the sidebar.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Library {
    /// The UUID from the ZIM header.
    pub id: String,
    pub path: String,
    pub file_name: String,
    pub source: LibrarySource,
    pub added_at: String,
    /// True for archives Ember downloaded or that sit in one of its own
    /// folders. Only these may be deleted from disk when removed.
    pub managed: bool,
    pub file_exists: bool,
    pub size_bytes: Option<u64>,

    // Reported by kiwix-serve; `None` until it has served the archive once.
    pub book_name: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub languages: Vec<String>,
    pub category: Option<String>,
    pub creator: Option<String>,
    pub publisher: Option<String>,
    pub published_at: Option<String>,
    pub article_count: Option<u64>,
    pub media_count: Option<u64>,
    pub has_fulltext_index: Option<bool>,
    pub metadata_at: Option<String>,

    /// Why the archive cannot be served, if it cannot.
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LibraryList {
    pub libraries: Vec<Library>,
    /// The library the viewer and chat use by default.
    pub active_id: Option<String>,
    /// Where catalog downloads are saved.
    pub download_dir: String,
}

pub struct Libraries {
    db: Arc<Db>,
    helpers: Arc<Helpers>,
    paths: AppPaths,
    /// Called after anything about the library list changed.
    on_change: Box<dyn Fn() + Send + Sync>,
    /// One metadata refresh at a time.
    refreshing: tokio::sync::Mutex<()>,
}

impl Libraries {
    pub fn new(
        db: Arc<Db>,
        helpers: Arc<Helpers>,
        paths: AppPaths,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self {
            db,
            helpers,
            paths,
            on_change: Box::new(on_change),
            refreshing: tokio::sync::Mutex::new(()),
        }
    }

    // --- folders -------------------------------------------------------------

    /// Where catalog downloads are saved.
    pub fn download_dir(&self) -> AppResult<PathBuf> {
        Ok(self
            .db
            .get_setting(keys::DOWNLOAD_DIR)?
            .map(PathBuf::from)
            .unwrap_or_else(|| self.paths.libraries_dir()))
    }

    /// The folders whose archives are listed automatically.
    fn managed_dirs(&self) -> AppResult<Vec<PathBuf>> {
        let mut dirs = vec![self.paths.libraries_dir()];
        let download_dir = self.download_dir()?;
        if !dirs.contains(&download_dir) {
            dirs.push(download_dir);
        }
        Ok(dirs)
    }

    fn in_managed_dir(&self, path: &Path) -> AppResult<bool> {
        Ok(self
            .managed_dirs()?
            .iter()
            .any(|dir| path.parent() == Some(dir.as_path())))
    }

    /// Save downloads to `dir` from now on, and list the archives already in it.
    pub async fn set_download_dir(&self, dir: &Path) -> AppResult<()> {
        std::fs::create_dir_all(dir)?;
        let probe = dir.join(".ember-write-test");
        std::fs::write(&probe, b"")
            .and_then(|_| std::fs::remove_file(&probe))
            .map_err(|e| AppError::msg(format!("{} is not writable: {e}", dir.display())))?;

        if dir == self.paths.libraries_dir() {
            self.db.delete_setting(keys::DOWNLOAD_DIR)?;
        } else {
            self.db
                .set_setting(keys::DOWNLOAD_DIR, &dir.display().to_string())?;
        }
        self.scan_folders()?;
        self.serve().await
    }

    /// Add archives that appeared in Ember's folders since the last look.
    /// Returns how many were added. Does not restart kiwix-serve.
    pub fn scan_folders(&self) -> AppResult<usize> {
        let mut added = 0;
        for dir in self.managed_dirs()? {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut files: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    path.is_file()
                        && path
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("zim"))
                })
                .collect();
            files.sort();

            for file in files {
                let path = file.display().to_string();
                if self.db.library_by_path(&path)?.is_some() {
                    // Already listed, or removed by the user and ignored.
                    continue;
                }
                let Ok(header) = zim::read_header(&file) else {
                    continue;
                };
                match self.db.library(&header.uuid)? {
                    None => {
                        self.db
                            .insert_library(&header.uuid, &path, LibrarySource::Folder)?;
                        added += 1;
                    }
                    // The archive is known but its file is gone: it was moved here.
                    Some(known) if !Path::new(&known.path).is_file() => {
                        self.db
                            .set_library_path(&header.uuid, &path, LibrarySource::Folder)?;
                    }
                    // A second copy of an archive that is already listed.
                    Some(_) => {}
                }
            }
        }
        Ok(added)
    }

    // --- the list ------------------------------------------------------------

    pub fn list(&self) -> AppResult<LibraryList> {
        let mut libraries = Vec::new();
        for row in self.db.all_libraries()? {
            if !row.ignored {
                libraries.push(self.describe(row)?);
            }
        }

        let chosen = self.db.get_setting(keys::ACTIVE_LIBRARY)?;
        let active_id = chosen
            .filter(|id| libraries.iter().any(|library| &library.id == id))
            .or_else(|| libraries.first().map(|library| library.id.clone()));

        Ok(LibraryList {
            libraries,
            active_id,
            download_dir: self.download_dir()?.display().to_string(),
        })
    }

    fn describe(&self, row: LibraryRow) -> AppResult<Library> {
        let path = Path::new(&row.path);
        let size_bytes = std::fs::metadata(path)
            .ok()
            .filter(|meta| meta.is_file())
            .map(|meta| meta.len());
        let file_exists = size_bytes.is_some();
        let managed = row.source == LibrarySource::Download || self.in_managed_dir(path)?;
        let meta = row.meta;

        Ok(Library {
            file_name: path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| row.path.clone()),
            managed,
            file_exists,
            size_bytes,
            book_name: meta.as_ref().map(|m| m.book_name.clone()),
            title: meta.as_ref().map(|m| m.title.clone()),
            description: meta.as_ref().map(|m| m.description.clone()),
            languages: meta
                .as_ref()
                .map(|m| m.languages.clone())
                .unwrap_or_default(),
            category: meta.as_ref().map(|m| m.category.clone()),
            creator: meta.as_ref().map(|m| m.creator.clone()),
            publisher: meta.as_ref().map(|m| m.publisher.clone()),
            published_at: meta.as_ref().and_then(|m| m.published_at.clone()),
            article_count: meta.as_ref().and_then(|m| m.article_count),
            media_count: meta.as_ref().and_then(|m| m.media_count),
            has_fulltext_index: meta.as_ref().and_then(|m| m.has_fulltext_index),
            metadata_at: row.metadata_at,
            error: if file_exists {
                row.error
            } else {
                Some(format!("The file is no longer at {}", row.path))
            },
            id: row.id,
            path: row.path,
            source: row.source,
            added_at: row.added_at,
        })
    }

    fn listed(&self, id: &str) -> AppResult<Library> {
        let row = self
            .db
            .library(id)?
            .ok_or_else(|| AppError::msg("That library is no longer in the list."))?;
        self.describe(row)
    }

    /// Restart kiwix-serve on the current set of archives (a no-op if the
    /// set did not change) and tell the UI the list changed.
    async fn serve(&self) -> AppResult<()> {
        self.helpers.start(ServiceId::Kiwix).await?;
        (self.on_change)();
        Ok(())
    }

    // --- adding and removing -------------------------------------------------

    /// Add the archive at `path`. It is used where it is, not copied.
    pub async fn add_file(&self, path: &Path, source: LibrarySource) -> AppResult<Library> {
        let path = std::path::absolute(path)?;
        let display = path.display().to_string();
        let header = zim::read_header(&path)
            .map_err(|e| AppError::msg(format!("{display} cannot be added: {e}")))?;

        if let Some(known) = self.db.library(&header.uuid)? {
            if !known.ignored && known.path == display {
                return Err(AppError::msg("That archive is already in your library."));
            }
            if !known.ignored && Path::new(&known.path).is_file() {
                return Err(AppError::msg(format!(
                    "That archive is already in your library, as {}",
                    known.path
                )));
            }
            // It was removed earlier, or its file has moved: list it here.
            self.check_name_is_free(&path, &header.uuid)?;
            self.db.set_library_path(&header.uuid, &display, source)?;
            self.db.set_library_ignored(&header.uuid, false)?;
        } else {
            self.check_name_is_free(&path, &header.uuid)?;
            // A different archive now sits where a listed one used to be.
            if let Some(replaced) = self.db.library_by_path(&display)? {
                self.db.delete_library(&replaced.id)?;
            }
            self.db.insert_library(&header.uuid, &display, source)?;
        }

        self.serve().await?;
        self.listed(&header.uuid)
    }

    /// kiwix-serve addresses an archive by its file name without extension,
    /// so two listed archives cannot share one.
    pub(crate) fn check_name_is_free(&self, path: &Path, id: &str) -> AppResult<()> {
        let stem = path.file_stem();
        let clash =
            self.db.all_libraries()?.into_iter().find(|row| {
                !row.ignored && row.id != id && Path::new(&row.path).file_stem() == stem
            });
        match clash {
            None => Ok(()),
            Some(row) => Err(AppError::msg(format!(
                "Another archive with the same file name is already in your library ({}). \
                 Rename one of the files to add both.",
                row.path
            ))),
        }
    }

    /// Take an archive out of the library. With `delete_file`, also delete
    /// it from disk, which is only allowed for archives Ember manages.
    pub async fn remove(&self, id: &str, delete_file: bool) -> AppResult<()> {
        let library = self.listed(id)?;
        let path = PathBuf::from(&library.path);

        if delete_file {
            if !library.managed {
                return Err(AppError::msg(
                    "Ember only deletes archives it downloaded or that are in its own folder.",
                ));
            }
            // The file must not be open in kiwix-serve while it is deleted.
            self.helpers.stop(ServiceId::Kiwix).await;
            match std::fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    self.serve().await?;
                    return Err(AppError::msg(format!(
                        "{} could not be deleted: {e}",
                        path.display()
                    )));
                }
            }
            self.db.delete_library(id)?;
        } else if library.file_exists && self.in_managed_dir(&path)? {
            // Left in a folder Ember scans: remember not to list it again.
            self.db.set_library_ignored(id, true)?;
        } else {
            self.db.delete_library(id)?;
        }

        if self.db.get_setting(keys::ACTIVE_LIBRARY)?.as_deref() == Some(id) {
            self.db.delete_setting(keys::ACTIVE_LIBRARY)?;
        }
        self.serve().await
    }

    pub fn set_active(&self, id: &str) -> AppResult<()> {
        let known = self.db.library(id)?.filter(|row| !row.ignored);
        if known.is_none() {
            return Err(AppError::msg("That library is no longer in the list."));
        }
        self.db.set_setting(keys::ACTIVE_LIBRARY, id)?;
        (self.on_change)();
        Ok(())
    }

    // --- metadata ------------------------------------------------------------

    /// Ask the running kiwix-serve what it is serving and store the answer.
    /// Does nothing unless kiwix-serve is ready.
    pub async fn refresh_metadata(&self) -> AppResult<()> {
        let _one_at_a_time = self.refreshing.lock().await;

        let before = self.helpers.status(ServiceId::Kiwix);
        let (ServiceState::Ready, Some(port)) = (before.state, before.port) else {
            return Ok(());
        };

        // `count=-1` asks for every book in one page.
        let url = format!("http://127.0.0.1:{port}/catalog/v2/entries?count=-1");
        let response = self
            .helpers
            .http()
            .get(url)
            .send()
            .await
            .and_then(|response| response.error_for_status())
            .map_err(|e| AppError::msg(format!("kiwix-serve did not list its archives: {e}")))?;
        let body = response
            .text()
            .await
            .map_err(|e| AppError::msg(format!("kiwix-serve did not list its archives: {e}")))?;
        let feed = opds::parse_feed(&body).map_err(|e| AppError::msg(e.to_string()))?;

        // If kiwix-serve was restarted while we were asking, this answer
        // describes the old set of archives. The new instance will be asked
        // when it becomes ready.
        let after = self.helpers.status(ServiceId::Kiwix);
        if after.state != ServiceState::Ready || after.port != Some(port) {
            return Ok(());
        }

        self.apply_feed(&feed)?;
        (self.on_change)();
        Ok(())
    }

    /// Store the metadata in `feed`, matching books to archives by UUID. An
    /// archive whose file exists but which kiwix-serve left out is marked
    /// unreadable.
    fn apply_feed(&self, feed: &Feed) -> AppResult<()> {
        let by_id: HashMap<&str, &opds::Entry> = feed
            .entries
            .iter()
            .map(|entry| (entry.id.as_str(), entry))
            .collect();

        for row in self.db.all_libraries()? {
            if row.ignored || !Path::new(&row.path).is_file() {
                continue;
            }
            match by_id.get(row.id.as_str()) {
                Some(entry) => {
                    let Some(book_name) = entry.book_name() else {
                        continue;
                    };
                    self.db.set_library_metadata(
                        &row.id,
                        &LibraryMeta {
                            book_name: book_name.to_owned(),
                            title: entry.title.clone(),
                            description: entry.summary.clone(),
                            languages: entry.languages.clone(),
                            category: entry.category.clone(),
                            creator: entry.author.clone(),
                            publisher: entry.publisher.clone(),
                            published_at: entry.issued.clone(),
                            article_count: entry.article_count,
                            media_count: entry.media_count,
                            has_fulltext_index: entry.has_fulltext_index(),
                        },
                    )?;
                }
                None => self.db.set_library_error(&row.id, Some(UNREADABLE))?,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supervisor::ServiceStatus;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::runtime::Handle;

    struct Fixture {
        dir: tempfile::TempDir,
        libraries: Libraries,
        changes: Arc<AtomicUsize>,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let paths = AppPaths::new(dir.path().join("data"));
            paths.ensure_dirs().unwrap();
            let db = Arc::new(Db::open_in_memory());
            let helpers = Arc::new(
                Helpers::new(
                    paths.clone(),
                    db.clone(),
                    Handle::current(),
                    |_: &ServiceStatus| {},
                )
                .unwrap(),
            );
            let changes = Arc::new(AtomicUsize::new(0));
            let counter = changes.clone();
            let libraries = Libraries::new(db, helpers, paths, move || {
                counter.fetch_add(1, Ordering::SeqCst);
            });
            Self {
                dir,
                libraries,
                changes,
            }
        }

        /// A folder outside Ember's own, like the user's Downloads.
        fn elsewhere(&self) -> PathBuf {
            let dir = self.dir.path().join("elsewhere");
            std::fs::create_dir_all(&dir).unwrap();
            dir
        }

        fn own_folder(&self) -> PathBuf {
            self.dir.path().join("data").join("libraries")
        }

        fn ids(&self) -> Vec<String> {
            let list = self.libraries.list().unwrap();
            list.libraries.into_iter().map(|l| l.id).collect()
        }
    }

    /// Write a file that starts like a ZIM whose UUID is sixteen `seed` bytes.
    fn write_zim(path: &Path, seed: u8) -> String {
        let mut bytes = zim::MAGIC.to_vec();
        bytes.extend_from_slice(&[6, 0, 3, 0]);
        bytes.extend_from_slice(&[seed; 16]);
        bytes.extend_from_slice(&[0u8; 64]);
        std::fs::write(path, bytes).unwrap();
        let h = format!("{seed:02x}");
        format!(
            "{}-{}-{}-{}-{}",
            h.repeat(4),
            h.repeat(2),
            h.repeat(2),
            h.repeat(2),
            h.repeat(6)
        )
    }

    #[tokio::test]
    async fn adds_a_file_in_place_with_no_invented_metadata() {
        let f = Fixture::new();
        let path = f.elsewhere().join("wikipedia_en_all_maxi_2026-01.zim");
        let id = write_zim(&path, 0xab);

        let added = f
            .libraries
            .add_file(&path, LibrarySource::File)
            .await
            .unwrap();
        assert_eq!(added.id, id);
        assert_eq!(added.path, path.display().to_string());
        assert_eq!(added.file_name, "wikipedia_en_all_maxi_2026-01.zim");
        assert!(path.is_file(), "the file stays where it was");
        assert_eq!(added.size_bytes, Some(88));
        assert!(added.file_exists && !added.managed);

        // Nothing is derived from that very suggestive file name.
        assert_eq!(added.title, None);
        assert_eq!(added.languages, Vec::<String>::new());
        assert_eq!(added.article_count, None);
        assert_eq!(added.has_fulltext_index, None);
        assert_eq!(added.error, None);

        assert_eq!(f.changes.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn refuses_files_that_are_not_zim_archives() {
        let f = Fixture::new();
        let not_zim = f.elsewhere().join("notes.zim");
        std::fs::write(&not_zim, vec![0u8; 1024]).unwrap();

        let error = f
            .libraries
            .add_file(&not_zim, LibrarySource::File)
            .await
            .unwrap_err()
            .to_string();
        assert!(error.contains("notes.zim"), "{error}");
        assert!(error.contains("not a ZIM archive"), "{error}");

        let missing = f.elsewhere().join("missing.zim");
        assert!(f
            .libraries
            .add_file(&missing, LibrarySource::File)
            .await
            .is_err());
        assert!(f.ids().is_empty());
        assert_eq!(f.changes.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn refuses_the_same_archive_twice_even_under_another_name() {
        let f = Fixture::new();
        let first = f.elsewhere().join("a.zim");
        write_zim(&first, 1);
        f.libraries
            .add_file(&first, LibrarySource::File)
            .await
            .unwrap();

        let again = f
            .libraries
            .add_file(&first, LibrarySource::File)
            .await
            .unwrap_err();
        assert_eq!(
            again.to_string(),
            "That archive is already in your library."
        );

        let copy = f.elsewhere().join("copy-of-a.zim");
        write_zim(&copy, 1);
        let error = f
            .libraries
            .add_file(&copy, LibrarySource::File)
            .await
            .unwrap_err();
        assert!(
            error.to_string().contains("already in your library, as"),
            "{error}"
        );
        assert_eq!(f.ids().len(), 1);
    }

    #[tokio::test]
    async fn refuses_two_different_archives_with_the_same_file_name() {
        let f = Fixture::new();
        let first = f.elsewhere().join("wiki.zim");
        write_zim(&first, 1);
        f.libraries
            .add_file(&first, LibrarySource::File)
            .await
            .unwrap();

        let other_dir = f.dir.path().join("other");
        std::fs::create_dir_all(&other_dir).unwrap();
        let second = other_dir.join("wiki.zim");
        write_zim(&second, 2);
        let error = f
            .libraries
            .add_file(&second, LibrarySource::File)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("same file name"), "{error}");
        assert_eq!(f.ids().len(), 1);
    }

    #[tokio::test]
    async fn the_first_library_is_active_until_another_is_chosen() {
        let f = Fixture::new();
        assert_eq!(f.libraries.list().unwrap().active_id, None);

        let a = f.elsewhere().join("a.zim");
        let b = f.elsewhere().join("b.zim");
        let (id_a, id_b) = (write_zim(&a, 1), write_zim(&b, 2));
        f.libraries.add_file(&a, LibrarySource::File).await.unwrap();
        f.libraries.add_file(&b, LibrarySource::File).await.unwrap();
        assert_eq!(f.libraries.list().unwrap().active_id, Some(id_a.clone()));

        f.libraries.set_active(&id_b).unwrap();
        assert_eq!(f.libraries.list().unwrap().active_id, Some(id_b.clone()));

        // Removing the active one falls back to what is left.
        f.libraries.remove(&id_b, false).await.unwrap();
        assert_eq!(f.libraries.list().unwrap().active_id, Some(id_a));
        assert!(f.libraries.set_active(&id_b).is_err());
    }

    #[tokio::test]
    async fn removing_a_file_from_elsewhere_never_touches_it() {
        let f = Fixture::new();
        let path = f.elsewhere().join("a.zim");
        let id = write_zim(&path, 1);
        f.libraries
            .add_file(&path, LibrarySource::File)
            .await
            .unwrap();

        let error = f.libraries.remove(&id, true).await.unwrap_err();
        assert!(error.to_string().contains("only deletes"), "{error}");
        assert_eq!(
            f.ids(),
            std::slice::from_ref(&id),
            "a refused delete removes nothing"
        );

        f.libraries.remove(&id, false).await.unwrap();
        assert!(f.ids().is_empty());
        assert!(path.is_file());

        // It can simply be added again.
        f.libraries
            .add_file(&path, LibrarySource::File)
            .await
            .unwrap();
        assert_eq!(f.ids(), [id]);
    }

    #[tokio::test]
    async fn archives_in_embers_folder_are_picked_up_and_can_be_deleted() {
        let f = Fixture::new();
        let path = f.own_folder().join("a.zim");
        let id = write_zim(&path, 1);
        std::fs::write(f.own_folder().join("readme.txt"), b"not an archive").unwrap();
        std::fs::write(f.own_folder().join("broken.zim"), b"nope").unwrap();

        assert_eq!(f.libraries.scan_folders().unwrap(), 1);
        assert_eq!(
            f.libraries.scan_folders().unwrap(),
            0,
            "scanning twice adds nothing"
        );
        let listed = f.libraries.list().unwrap().libraries;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].source, LibrarySource::Folder);
        assert!(listed[0].managed);

        f.libraries.remove(&id, true).await.unwrap();
        assert!(!path.exists(), "the file was deleted on request");
        assert!(f.ids().is_empty());
        assert_eq!(f.libraries.scan_folders().unwrap(), 0);
    }

    #[tokio::test]
    async fn an_archive_removed_but_left_in_embers_folder_does_not_come_back() {
        let f = Fixture::new();
        let path = f.own_folder().join("a.zim");
        let id = write_zim(&path, 1);
        f.libraries.scan_folders().unwrap();

        f.libraries.remove(&id, false).await.unwrap();
        assert!(path.is_file(), "the file was kept");
        assert!(f.ids().is_empty());
        assert_eq!(f.libraries.scan_folders().unwrap(), 0);
        assert!(f.ids().is_empty(), "the scan must not list it again");

        // Adding it by hand brings it back.
        f.libraries
            .add_file(&path, LibrarySource::File)
            .await
            .unwrap();
        assert_eq!(f.ids(), [id]);
    }

    #[tokio::test]
    async fn a_missing_file_is_listed_with_the_reason_and_found_again_when_moved() {
        let f = Fixture::new();
        let old = f.elsewhere().join("a.zim");
        let id = write_zim(&old, 1);
        f.libraries
            .add_file(&old, LibrarySource::File)
            .await
            .unwrap();

        let new = f.own_folder().join("a.zim");
        std::fs::rename(&old, &new).unwrap();

        let listed = &f.libraries.list().unwrap().libraries[0];
        assert!(!listed.file_exists);
        assert_eq!(listed.size_bytes, None);
        assert!(listed.error.as_deref().unwrap().contains("no longer at"));

        assert_eq!(f.libraries.scan_folders().unwrap(), 0, "moved, not new");
        let listed = &f.libraries.list().unwrap().libraries[0];
        assert_eq!(listed.id, id);
        assert_eq!(listed.path, new.display().to_string());
        assert!(listed.file_exists && listed.error.is_none());
    }

    #[tokio::test]
    async fn changing_the_download_folder_lists_what_is_already_there() {
        let f = Fixture::new();
        let big_disk = f.dir.path().join("big-disk");
        std::fs::create_dir_all(&big_disk).unwrap();
        let id = write_zim(&big_disk.join("a.zim"), 1);

        assert_eq!(
            f.libraries.list().unwrap().download_dir,
            f.own_folder().display().to_string()
        );
        f.libraries.set_download_dir(&big_disk).await.unwrap();

        let list = f.libraries.list().unwrap();
        assert_eq!(list.download_dir, big_disk.display().to_string());
        assert_eq!(list.libraries.len(), 1);
        assert_eq!(list.libraries[0].id, id);
        assert!(list.libraries[0].managed);
    }

    #[tokio::test]
    async fn metadata_comes_from_what_kiwix_serve_reports() {
        let f = Fixture::new();
        // The two archives in the recorded kiwix-serve response, plus one
        // that kiwix-serve left out.
        let kcg = f.elsewhere().join("x.zim");
        let med = f.elsewhere().join("y.zim");
        let bad = f.elsewhere().join("z.zim");
        write_zim(&kcg, 1);
        write_zim(&med, 2);
        let bad_id = write_zim(&bad, 3);
        f.libraries
            .db
            .insert_library(
                "3e2460aa-0edf-7448-5221-3f00d30cd557",
                &kcg.display().to_string(),
                LibrarySource::File,
            )
            .unwrap();
        f.libraries
            .db
            .insert_library(
                "71b38aa8-a034-4525-b24f-77ada19c76a6",
                &med.display().to_string(),
                LibrarySource::File,
            )
            .unwrap();
        f.libraries
            .db
            .insert_library(&bad_id, &bad.display().to_string(), LibrarySource::File)
            .unwrap();

        let feed = opds::parse_feed(include_str!("opds/fixtures/local_entries.xml")).unwrap();
        f.libraries.apply_feed(&feed).unwrap();

        let list = f.libraries.list().unwrap().libraries;
        let wikipedia = &list[0];
        assert_eq!(wikipedia.title.as_deref(), Some("Wikipedia"));
        assert_eq!(wikipedia.languages, ["kcg"]);
        assert_eq!(wikipedia.article_count, Some(2625));
        assert_eq!(wikipedia.has_fulltext_index, Some(true));
        assert_eq!(
            wikipedia.book_name.as_deref(),
            Some("wikipedia_kcg_all_maxi_2026-07")
        );
        assert!(wikipedia.metadata_at.is_some());
        assert_eq!(wikipedia.error, None);

        assert_eq!(list[1].title.as_deref(), Some("Military Medicine"));
        assert_eq!(list[1].languages, ["eng"]);

        let unreadable = &list[2];
        assert_eq!(unreadable.title, None);
        assert_eq!(unreadable.error.as_deref(), Some(UNREADABLE));
    }
}
