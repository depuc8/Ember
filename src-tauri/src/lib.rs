mod catalog;
mod chat;
mod commands;
mod db;
mod downloads;
mod error;
mod helpers;
mod libraries;
mod logging;
mod opds;
mod paths;
mod retrieval;
mod settings;
mod supervisor;
mod timeutil;
mod viewer;
mod zim;

use std::sync::Arc;

use tauri::{App, Emitter, Manager, RunEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use catalog::Catalog;
use chat::finder::LibraryFinder;
use chat::{Chat, ChatDelta, ChatSources};
use db::{ChatMessage, Db};
use downloads::engine::RetryPolicy;
use downloads::{DownloadInfo, Downloads};
use error::{AppError, AppResult};
use helpers::Helpers;
use libraries::Libraries;
use paths::AppPaths;
use retrieval::Retriever;
use settings::Settings;
use supervisor::{ServiceId, ServiceState, ServiceStatus};
use viewer::ViewerProxy;

/// Event carrying a `ServiceStatus` every time a helper changes state.
const SERVICE_STATUS_EVENT: &str = "service:status";
/// Event sent, with no payload, when the library list or its metadata changed.
const LIBRARIES_CHANGED_EVENT: &str = "libraries:changed";
/// Event sent, with no payload, when a download is added, removed or changes state.
const DOWNLOADS_CHANGED_EVENT: &str = "downloads:changed";
/// Event carrying a `DownloadInfo` with live numbers while a transfer runs.
const DOWNLOAD_PROGRESS_EVENT: &str = "download:progress";
/// Event carrying a `ChatDelta`: the next piece of the answer being written.
const CHAT_DELTA_EVENT: &str = "chat:delta";
/// Event carrying `ChatSources` once an answer knows what it draws on.
const CHAT_SOURCES_EVENT: &str = "chat:sources";
/// Event carrying the final `ChatMessage` when an answer ends, however it ends.
const CHAT_FINISHED_EVENT: &str = "chat:finished";

/// How long to wait for the UI to announce itself before showing the window regardless.
const SHOW_WINDOW_FALLBACK: std::time::Duration = std::time::Duration::from_secs(4);

/// Show the main window. Safe to call more than once.
fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
    }
}

/// Called by the UI after its first paint.
#[tauri::command]
fn frontend_ready(app: tauri::AppHandle) {
    show_main_window(&app);
}

/// Everything the commands work with.
struct Backend {
    db: Arc<Db>,
    helpers: Arc<Helpers>,
    libraries: Arc<Libraries>,
    catalog: Arc<Catalog>,
    downloads: Downloads,
    viewer: Arc<ViewerProxy>,
    chat: Chat,
}

pub fn run() {
    logging::log_panics();
    let app = tauri::Builder::default()
        // First, so a second launch hands over before anything else starts:
        // two copies would share the database and run two sets of helpers.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            log::info!("Ember was launched again; showing the open window");
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(logging::plugin())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            frontend_ready,
            commands::diagnostics::report_ui_error,
            commands::diagnostics::open_log_folder,
            commands::helpers::service_statuses,
            commands::helpers::service_logs,
            commands::helpers::start_service,
            commands::helpers::stop_service,
            commands::helpers::restart_service,
            commands::helpers::setup_report,
            commands::helpers::recheck_setup,
            commands::helpers::choose_setup_file,
            commands::helpers::reset_setup_file,
            commands::helpers::open_setup_folder,
            commands::helpers::set_reader_only,
            commands::library::list_libraries,
            commands::library::add_library_files,
            commands::library::remove_library,
            commands::library::set_active_library,
            commands::library::choose_download_dir,
            commands::library::catalog_search,
            commands::library::catalog_filters,
            commands::library::list_downloads,
            commands::library::start_download,
            commands::library::pause_download,
            commands::library::resume_download,
            commands::library::cancel_download,
            commands::viewer::viewer_info,
            commands::viewer::set_viewer_dark,
            commands::viewer::list_bookmarks,
            commands::viewer::add_bookmark,
            commands::viewer::remove_bookmark,
            commands::viewer::list_history,
            commands::viewer::record_visit,
            commands::viewer::remove_history_entry,
            commands::viewer::clear_history,
            commands::viewer::saved_tabs,
            commands::viewer::save_tabs,
            commands::viewer::open_external,
            commands::chat::chat_state,
            commands::chat::list_conversations,
            commands::chat::open_conversation,
            commands::chat::start_new_chat,
            commands::chat::send_chat_message,
            commands::chat::set_chat_sources,
            commands::chat::stop_chat,
            commands::chat::delete_conversation,
            commands::settings::get_settings,
            commands::settings::save_settings,
            commands::settings::select_model,
        ])
        .setup(|app| {
            match init(app) {
                Ok(backend) => {
                    let helpers = backend.helpers.clone();
                    app.manage(backend.db);
                    app.manage(backend.viewer);
                    app.manage(backend.chat);
                    app.manage(backend.helpers);
                    app.manage(backend.libraries);
                    app.manage(backend.catalog);
                    app.manage(backend.downloads);
                    // Start the helpers in the background; the window does
                    // not wait for them.
                    tauri::async_runtime::spawn(async move {
                        if let Err(error) = helpers.sync().await {
                            log::error!("could not start the helpers: {error}");
                        }
                    });
                    // The window is created hidden and shown by the UI once
                    // it has drawn itself (`frontend_ready`), so it never
                    // appears blank. If the UI fails to load, show it anyway
                    // rather than leave the app invisible.
                    let handle = app.handle().clone();
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(SHOW_WINDOW_FALLBACK).await;
                        show_main_window(&handle);
                    });
                }
                Err(error) => fail_to_start(app, &error),
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to start Ember");

    app.run(|app, event| {
        if let RunEvent::Exit = event {
            // An answer being written is stopped; its text so far is kept.
            if let Some(chat) = app.try_state::<Chat>() {
                tauri::async_runtime::block_on(chat.stop_current());
            }
            // Partial downloads are kept and show up as paused next time.
            if let Some(downloads) = app.try_state::<Downloads>() {
                tauri::async_runtime::block_on(downloads.shutdown());
            }
            if let Some(helpers) = app.try_state::<Arc<Helpers>>() {
                tauri::async_runtime::block_on(helpers.shutdown());
            }
        }
    });
}

/// Everything the backend needs before the window is shown.
fn init(app: &App) -> AppResult<Backend> {
    log::info!(
        "Ember {} starting on {} {}",
        app.package_info().version,
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| AppError::msg(format!("could not find the app data folder: {e}")))?;
    let paths = AppPaths::new(data_dir);
    paths.ensure_dirs()?;

    let opened = Db::open(&paths.db_path())?;
    if let Some(backup) = &opened.backed_up_to {
        log::warn!(
            "{} was not an Ember database and was moved to {}",
            paths.db_path().display(),
            backup.display()
        );
    }
    let db = Arc::new(opened.db);
    let runtime = tauri::async_runtime::handle().inner().clone();

    // Status changes go to the UI as events, and to a task that reads the
    // metadata of the archives whenever kiwix-serve comes up.
    let (status_sender, mut status_receiver) = tokio::sync::mpsc::unbounded_channel();
    let handle = app.handle().clone();
    let helpers = Arc::new(Helpers::new(
        paths.clone(),
        db.clone(),
        runtime.clone(),
        move |status: &ServiceStatus| {
            let _ = handle.emit(SERVICE_STATUS_EVENT, status);
            let _ = status_sender.send(status.clone());
        },
    )?);

    let handle = app.handle().clone();
    let libraries = Arc::new(Libraries::new(
        db.clone(),
        helpers.clone(),
        paths,
        move || {
            let _ = handle.emit(LIBRARIES_CHANGED_EVENT, ());
        },
    ));
    // Before kiwix-serve is first started, so it starts once with everything.
    libraries.scan_folders()?;

    let reader = libraries.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(status) = status_receiver.recv().await {
            if status.service == ServiceId::Kiwix && status.state == ServiceState::Ready {
                if let Err(error) = reader.refresh_metadata().await {
                    log::warn!("could not read library metadata: {error}");
                }
            }
        }
    });

    // The viewer's own address: stable for the whole run, whatever port
    // kiwix-serve happens to be on.
    let kiwix = helpers.clone();
    let viewer = {
        let _in_runtime = runtime.enter();
        let dark = db.get_setting(db::keys::VIEWER_DARK)?.as_deref() == Some("1");
        let upstream = Arc::new(move || {
            let status = kiwix.status(ServiceId::Kiwix);
            status.port.filter(|_| status.state == ServiceState::Ready)
        });
        Arc::new(ViewerProxy::start(upstream, dark)?)
    };

    // Library search for answers goes straight to kiwix-serve, not through
    // the viewer proxy.
    let kiwix = helpers.clone();
    let retriever = Retriever::new(
        helpers.http().clone(),
        Arc::new(move || {
            let status = kiwix.status(ServiceId::Kiwix);
            status
                .port
                .filter(|_| status.state == ServiceState::Ready)
                .map(|port| format!("http://127.0.0.1:{port}"))
        }),
    );
    let finder = Arc::new(LibraryFinder {
        retriever,
        libraries: libraries.clone(),
    });

    let model = helpers.clone();
    let (sources_handle, delta_handle, finished_handle) = (
        app.handle().clone(),
        app.handle().clone(),
        app.handle().clone(),
    );
    let chat = Chat::new(
        db.clone(),
        Arc::new(move || model.llm_endpoint()),
        finder,
        runtime.clone(),
        {
            let db = db.clone();
            Arc::new(move || Settings::load(&db).unwrap_or_default())
        },
        move |sources: &ChatSources| {
            let _ = sources_handle.emit(CHAT_SOURCES_EVENT, sources);
        },
        move |delta: &ChatDelta| {
            let _ = delta_handle.emit(CHAT_DELTA_EVENT, delta);
        },
        move |message: &ChatMessage| {
            let _ = finished_handle.emit(CHAT_FINISHED_EVENT, message);
        },
    )?;

    let catalog = Arc::new(Catalog::new()?);
    let (progress_handle, change_handle) = (app.handle().clone(), app.handle().clone());
    let downloads = Downloads::new(
        db.clone(),
        libraries.clone(),
        catalog.http().clone(),
        runtime,
        RetryPolicy::default(),
        move |info: &DownloadInfo| {
            let _ = progress_handle.emit(DOWNLOAD_PROGRESS_EVENT, info);
        },
        move || {
            let _ = change_handle.emit(DOWNLOADS_CHANGED_EVENT, ());
        },
    )?;

    Ok(Backend {
        db,
        helpers,
        libraries,
        catalog,
        downloads,
        viewer,
        chat,
    })
}

/// Tell the user why Ember cannot start, then quit. The main window stays
/// hidden: without a backend it could only show errors.
fn fail_to_start(app: &App, error: &AppError) {
    log::error!("failed to start: {error}");
    let handle = app.handle().clone();
    app.dialog()
        .message(format!("Ember could not start.\n\n{error}"))
        .title("Ember")
        .kind(MessageDialogKind::Error)
        .show(move |_| handle.exit(1));
}
