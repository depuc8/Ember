//! Commands for the article viewer: where pages are served, bookmarks,
//! history, saved tabs and handing web links to the system browser.

use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use crate::db::{keys, Bookmark, Db, HistoryEntry, SavedTab, HISTORY_LIMIT};
use crate::error::{AppError, AppResult};
use crate::viewer::ViewerProxy;

type DbState<'a> = State<'a, Arc<Db>>;

#[derive(Debug, Serialize)]
pub struct ViewerInfo {
    /// Origin article URLs are built on, e.g. `http://127.0.0.1:43210`.
    pub origin: String,
    /// Whether articles are shown with the dark rendering.
    pub dark: bool,
}

#[tauri::command]
pub fn viewer_info(proxy: State<'_, Arc<ViewerProxy>>, db: DbState<'_>) -> AppResult<ViewerInfo> {
    Ok(ViewerInfo {
        origin: proxy.origin(),
        dark: db.get_setting(keys::VIEWER_DARK)?.as_deref() == Some("1"),
    })
}

#[tauri::command]
pub fn set_viewer_dark(
    proxy: State<'_, Arc<ViewerProxy>>,
    db: DbState<'_>,
    dark: bool,
) -> AppResult<()> {
    db.set_setting(keys::VIEWER_DARK, if dark { "1" } else { "0" })?;
    proxy.set_dark(dark);
    Ok(())
}

// --- bookmarks ---------------------------------------------------------------

#[tauri::command]
pub fn list_bookmarks(db: DbState<'_>) -> AppResult<Vec<Bookmark>> {
    db.bookmarks()
}

#[tauri::command]
pub fn add_bookmark(
    db: DbState<'_>,
    library_id: String,
    path: String,
    title: String,
) -> AppResult<Bookmark> {
    db.add_bookmark(&library_id, &path, &title)
}

#[tauri::command]
pub fn remove_bookmark(db: DbState<'_>, id: i64) -> AppResult<()> {
    db.remove_bookmark(id)
}

// --- history -----------------------------------------------------------------

#[tauri::command]
pub fn list_history(db: DbState<'_>) -> AppResult<Vec<HistoryEntry>> {
    db.history(HISTORY_LIMIT)
}

#[tauri::command]
pub fn record_visit(
    db: DbState<'_>,
    library_id: String,
    path: String,
    title: String,
) -> AppResult<()> {
    db.record_visit(&library_id, &path, &title)
}

#[tauri::command]
pub fn remove_history_entry(db: DbState<'_>, id: i64) -> AppResult<()> {
    db.remove_history_entry(id)
}

#[tauri::command]
pub fn clear_history(db: DbState<'_>) -> AppResult<()> {
    db.clear_history()
}

// --- tabs --------------------------------------------------------------------

#[tauri::command]
pub fn saved_tabs(db: DbState<'_>) -> AppResult<Vec<SavedTab>> {
    db.saved_tabs()
}

#[tauri::command]
pub fn save_tabs(db: DbState<'_>, tabs: Vec<SavedTab>) -> AppResult<()> {
    db.save_tabs(&tabs)
}

// --- web links ---------------------------------------------------------------

/// Open a link to the live internet in the system browser. The UI asks the
/// user first; this only checks that it really is a web or mail address.
#[tauri::command]
pub fn open_external(app: AppHandle, url: String) -> AppResult<()> {
    let checked = check_external_url(&url)?;
    app.opener()
        .open_url(checked, None::<&str>)
        .map_err(|e| AppError::msg(format!("The link could not be opened: {e}")))
}

/// Accept only `http`, `https` and `mailto` addresses, so a page cannot get
/// a local file or another program opened through this.
fn check_external_url(url: &str) -> AppResult<String> {
    let parsed = reqwest::Url::parse(url.trim())
        .map_err(|_| AppError::msg("That is not a valid web address."))?;
    match parsed.scheme() {
        "http" | "https" if parsed.host_str().is_some() => Ok(parsed.to_string()),
        "mailto" => Ok(parsed.to_string()),
        other => Err(AppError::msg(format!(
            "Links of type \"{other}\" are not opened."
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_and_mail_addresses_are_accepted() {
        assert_eq!(
            check_external_url("https://ts.wikipedia.org/wiki/Mati").unwrap(),
            "https://ts.wikipedia.org/wiki/Mati"
        );
        assert_eq!(
            check_external_url("  http://example.org  ").unwrap(),
            "http://example.org/"
        );
        assert!(check_external_url("mailto:someone@example.org").is_ok());
    }

    #[test]
    fn anything_that_is_not_a_web_or_mail_address_is_refused() {
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,<script>1</script>",
            "ssh://host",
            "/usr/bin/xterm",
            "not a url",
            "",
            "https://",
        ] {
            assert!(check_external_url(bad).is_err(), "should refuse {bad:?}");
        }
    }
}
