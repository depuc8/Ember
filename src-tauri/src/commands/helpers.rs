//! The commands the UI can call. Native dialogs and "open folder" are done
//! here in Rust, limited to the files and folders Ember owns, so the webview
//! itself is granted no file-system or shell access.

use std::sync::Arc;

use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use crate::error::{AppError, AppResult};
use crate::helpers::setup::{SetupItemId, SetupReport};
use crate::helpers::Helpers;
use crate::supervisor::{LogLine, ServiceId, ServiceStatus};

type HelpersState<'a> = State<'a, Arc<Helpers>>;

// --- services ----------------------------------------------------------------

#[tauri::command]
pub fn service_statuses(helpers: HelpersState<'_>) -> Vec<ServiceStatus> {
    helpers.statuses()
}

/// Log lines of `service` newer than sequence number `after`.
#[tauri::command]
pub fn service_logs(helpers: HelpersState<'_>, service: ServiceId, after: u64) -> Vec<LogLine> {
    helpers.logs(service, after)
}

#[tauri::command]
pub async fn start_service(helpers: HelpersState<'_>, service: ServiceId) -> AppResult<()> {
    helpers.start(service).await
}

#[tauri::command]
pub async fn stop_service(helpers: HelpersState<'_>, service: ServiceId) -> AppResult<()> {
    helpers.stop(service).await;
    Ok(())
}

#[tauri::command]
pub async fn restart_service(helpers: HelpersState<'_>, service: ServiceId) -> AppResult<()> {
    helpers.restart(service).await
}

// --- setup -------------------------------------------------------------------

#[tauri::command]
pub fn setup_report(helpers: HelpersState<'_>) -> AppResult<SetupReport> {
    helpers.setup_report()
}

/// Look at the disk again and start whatever can now run.
#[tauri::command]
pub async fn recheck_setup(helpers: HelpersState<'_>) -> AppResult<SetupReport> {
    helpers.sync().await
}

/// Let the user pick the file for `item` with a native dialog. Returns
/// `None` if they cancelled.
#[tauri::command]
pub async fn choose_setup_file(
    app: AppHandle,
    helpers: HelpersState<'_>,
    item: SetupItemId,
) -> AppResult<Option<SetupReport>> {
    let mut dialog = app
        .dialog()
        .file()
        .set_directory(helpers.expected_dir(item));
    dialog = match item {
        SetupItemId::KiwixServe => dialog.set_title("Choose the kiwix-serve program"),
        SetupItemId::LlamaServer => dialog.set_title("Choose the llama-server program"),
        SetupItemId::Model => dialog
            .set_title("Choose a model")
            .add_filter("GGUF model", &["gguf"]),
    };

    let (sender, receiver) = tokio::sync::oneshot::channel();
    dialog.pick_file(move |file| {
        let _ = sender.send(file);
    });
    let Some(file) = receiver.await.ok().flatten() else {
        return Ok(None);
    };
    let path = file
        .into_path()
        .map_err(|e| AppError::msg(format!("that file cannot be used: {e}")))?;

    helpers.set_custom_path(item, Some(&path.display().to_string()))?;
    helpers.sync().await.map(Some)
}

/// Forget the file the user picked for `item` and go back to the default folder.
#[tauri::command]
pub async fn reset_setup_file(
    helpers: HelpersState<'_>,
    item: SetupItemId,
) -> AppResult<SetupReport> {
    helpers.set_custom_path(item, None)?;
    helpers.sync().await
}

/// Open the folder `item` belongs in, in the system file manager.
#[tauri::command]
pub fn open_setup_folder(
    app: AppHandle,
    helpers: HelpersState<'_>,
    item: SetupItemId,
) -> AppResult<()> {
    let dir = helpers.expected_dir(item);
    std::fs::create_dir_all(&dir)?;
    app.opener()
        .open_path(dir.display().to_string(), None::<&str>)
        .map_err(|e| AppError::msg(format!("could not open {}: {e}", dir.display())))
}

#[tauri::command]
pub fn set_reader_only(helpers: HelpersState<'_>, enabled: bool) -> AppResult<SetupReport> {
    helpers.set_reader_only(enabled)?;
    helpers.setup_report()
}
