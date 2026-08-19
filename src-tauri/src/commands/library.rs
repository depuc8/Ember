//! Commands for the library sidebar: archives, the online catalog and downloads.

use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

use crate::catalog::{Catalog, CatalogFilters, CatalogPage, CatalogQuery};
use crate::db::LibrarySource;
use crate::downloads::{DownloadInfo, Downloads};
use crate::error::AppResult;
use crate::libraries::{Libraries, Library, LibraryList};

type LibrariesState<'a> = State<'a, Arc<Libraries>>;

// --- archives ----------------------------------------------------------------

#[tauri::command]
pub fn list_libraries(libraries: LibrariesState<'_>) -> AppResult<LibraryList> {
    libraries.list()
}

#[derive(Debug, Serialize)]
pub struct AddFailure {
    pub path: String,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct AddOutcome {
    pub added: Vec<Library>,
    /// Files that were picked but could not be added, with the reason.
    pub failed: Vec<AddFailure>,
}

/// Let the user pick ZIM files to add. Returns `None` if they cancelled.
#[tauri::command]
pub async fn add_library_files(
    app: AppHandle,
    libraries: LibrariesState<'_>,
) -> AppResult<Option<AddOutcome>> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("Add ZIM archives")
        .add_filter("ZIM archive", &["zim"])
        .pick_files(move |files| {
            let _ = sender.send(files);
        });
    let Some(files) = receiver.await.ok().flatten() else {
        return Ok(None);
    };

    let mut outcome = AddOutcome {
        added: Vec::new(),
        failed: Vec::new(),
    };
    for file in files {
        let shown = file.to_string();
        let added = match file.into_path() {
            Ok(path) => libraries
                .add_file(&path, LibrarySource::File)
                .await
                .map_err(|e| e.to_string()),
            Err(e) => Err(format!("that file cannot be used: {e}")),
        };
        match added {
            Ok(library) => outcome.added.push(library),
            Err(message) => outcome.failed.push(AddFailure {
                path: shown,
                message,
            }),
        }
    }
    Ok(Some(outcome))
}

#[tauri::command]
pub async fn remove_library(
    libraries: LibrariesState<'_>,
    id: String,
    delete_file: bool,
) -> AppResult<()> {
    libraries.remove(&id, delete_file).await
}

#[tauri::command]
pub fn set_active_library(libraries: LibrariesState<'_>, id: String) -> AppResult<()> {
    libraries.set_active(&id)
}

// --- download folder ---------------------------------------------------------

/// Let the user pick the folder downloads are saved to. Returns the new
/// folder, or `None` if they cancelled.
#[tauri::command]
pub async fn choose_download_dir(
    app: AppHandle,
    libraries: LibrariesState<'_>,
) -> AppResult<Option<String>> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("Choose where downloads are saved")
        .set_directory(libraries.download_dir()?)
        .pick_folder(move |folder| {
            let _ = sender.send(folder);
        });
    let Some(folder) = receiver.await.ok().flatten() else {
        return Ok(None);
    };
    let path: PathBuf = folder
        .into_path()
        .map_err(|e| crate::error::AppError::msg(format!("that folder cannot be used: {e}")))?;
    libraries.set_download_dir(&path).await?;
    Ok(Some(path.display().to_string()))
}

// --- catalog -----------------------------------------------------------------

#[tauri::command]
pub async fn catalog_search(
    catalog: State<'_, Arc<Catalog>>,
    query: CatalogQuery,
) -> AppResult<CatalogPage> {
    catalog.search(&query).await
}

#[tauri::command]
pub async fn catalog_filters(catalog: State<'_, Arc<Catalog>>) -> AppResult<CatalogFilters> {
    catalog.filters().await
}

// --- downloads ---------------------------------------------------------------

#[tauri::command]
pub fn list_downloads(downloads: State<'_, Downloads>) -> AppResult<Vec<DownloadInfo>> {
    downloads.list()
}

/// Download a book that a catalog search in this session returned.
#[tauri::command]
pub fn start_download(
    catalog: State<'_, Arc<Catalog>>,
    downloads: State<'_, Downloads>,
    id: String,
) -> AppResult<()> {
    downloads.start(&catalog.download_request(&id)?)
}

#[tauri::command]
pub async fn pause_download(downloads: State<'_, Downloads>, id: String) -> AppResult<()> {
    downloads.pause(&id).await
}

#[tauri::command]
pub fn resume_download(downloads: State<'_, Downloads>, id: String) -> AppResult<()> {
    downloads.resume(&id)
}

#[tauri::command]
pub async fn cancel_download(downloads: State<'_, Downloads>, id: String) -> AppResult<()> {
    downloads.cancel(&id).await
}
