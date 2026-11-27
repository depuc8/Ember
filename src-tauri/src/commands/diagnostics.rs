//! Commands for Ember's own log.

use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;

use crate::error::{AppError, AppResult};
use crate::logging;

/// Longest error report kept from the UI, so a runaway stack cannot fill the log.
const MAX_REPORT_CHARS: usize = 8000;

/// Record an error the UI caught: a panel that failed to draw, or an
/// unhandled exception or rejection.
#[tauri::command]
pub fn report_ui_error(message: String, detail: Option<String>) {
    let mut text = message;
    if let Some(detail) = detail.filter(|d| !d.trim().is_empty()) {
        text.push('\n');
        text.push_str(&detail);
    }
    if let Some((cut, _)) = text.char_indices().nth(MAX_REPORT_CHARS) {
        text.truncate(cut);
        text.push('…');
    }
    log::error!("UI: {text}");
}

/// Open the folder Ember's log files are in.
#[tauri::command]
pub fn open_log_folder(app: AppHandle) -> AppResult<()> {
    let dir = logging::log_dir(&app)
        .ok_or_else(|| AppError::msg("The log folder could not be found."))?;
    std::fs::create_dir_all(&dir)?;
    app.opener()
        .open_path(dir.display().to_string(), None::<&str>)
        .map_err(|e| AppError::msg(format!("could not open {}: {e}", dir.display())))
}
