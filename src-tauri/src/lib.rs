mod commands;
mod db;
mod error;
mod helpers;
mod paths;
mod supervisor;
mod timeutil;

use std::sync::Arc;

use tauri::{App, Emitter, Manager, RunEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use db::Db;
use error::{AppError, AppResult};
use helpers::Helpers;
use paths::AppPaths;
use supervisor::ServiceStatus;

/// Event carrying a `ServiceStatus` every time a helper changes state.
const SERVICE_STATUS_EVENT: &str = "service:status";

pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            commands::service_statuses,
            commands::service_logs,
            commands::start_service,
            commands::stop_service,
            commands::restart_service,
            commands::setup_report,
            commands::recheck_setup,
            commands::choose_setup_file,
            commands::reset_setup_file,
            commands::open_setup_folder,
            commands::set_reader_only,
        ])
        .setup(|app| {
            match init(app) {
                Ok(helpers) => {
                    app.manage(helpers.clone());
                    // Start the helpers in the background; the window does
                    // not wait for them.
                    tauri::async_runtime::spawn(async move {
                        if let Err(error) = helpers.sync().await {
                            eprintln!("ember: could not start the helpers: {error}");
                        }
                    });
                    // The window is created hidden so it never shows before
                    // the backend it talks to exists.
                    if let Some(window) = app.get_webview_window("main") {
                        window.show()?;
                    }
                }
                Err(error) => fail_to_start(app, &error),
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to start Ember");

    app.run(|app, event| {
        if let RunEvent::Exit = event {
            if let Some(helpers) = app.try_state::<Arc<Helpers>>() {
                tauri::async_runtime::block_on(helpers.shutdown());
            }
        }
    });
}

/// Everything the backend needs before the window is shown.
fn init(app: &App) -> AppResult<Arc<Helpers>> {
    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| AppError::msg(format!("could not find the app data folder: {e}")))?;
    let paths = AppPaths::new(data_dir);
    paths.ensure_dirs()?;

    let opened = Db::open(&paths.db_path())?;
    if let Some(backup) = &opened.backed_up_to {
        eprintln!(
            "ember: {} was not an Ember database and was moved to {}",
            paths.db_path().display(),
            backup.display()
        );
    }

    let handle = app.handle().clone();
    let runtime = tauri::async_runtime::handle().inner().clone();
    let helpers = Helpers::new(
        paths,
        Arc::new(opened.db),
        runtime,
        move |status: &ServiceStatus| {
            let _ = handle.emit(SERVICE_STATUS_EVENT, status);
        },
    )?;
    Ok(Arc::new(helpers))
}

/// Tell the user why Ember cannot start, then quit. The main window stays
/// hidden: without a backend it could only show errors.
fn fail_to_start(app: &App, error: &AppError) {
    eprintln!("ember: failed to start: {error}");
    let handle = app.handle().clone();
    app.dialog()
        .message(format!("Ember could not start.\n\n{error}"))
        .title("Ember")
        .kind(MessageDialogKind::Error)
        .show(move |_| handle.exit(1));
}
