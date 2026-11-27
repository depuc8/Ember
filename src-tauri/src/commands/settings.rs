//! Commands for the Settings dialog.
//!
//! Helper binary paths are changed with the setup commands
//! (`choose_setup_file`, `reset_setup_file`), which the setup screen uses too.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use tauri::State;

use crate::db::Db;
use crate::error::AppResult;
use crate::helpers::setup::SetupReport;
use crate::helpers::Helpers;
use crate::settings::{Settings, CONTEXT_SIZES};
use crate::supervisor::{ServiceId, ServiceState};

#[derive(Debug, Serialize)]
pub struct ModelFile {
    pub path: String,
    pub file_name: String,
    pub size_bytes: Option<u64>,
}

/// Everything the Settings dialog shows.
#[derive(Debug, Serialize)]
pub struct SettingsView {
    pub settings: Settings,
    pub defaults: Settings,
    pub context_sizes: Vec<u32>,
    /// The `.gguf` files in the models folder.
    pub models: Vec<ModelFile>,
    /// The model in use, if one can be found. It may be outside the folder.
    pub model: Option<ModelFile>,
    pub models_dir: String,
    /// The helper programs and where they were found.
    pub setup: SetupReport,
}

fn model_file(path: &Path) -> ModelFile {
    ModelFile {
        path: path.display().to_string(),
        file_name: path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        size_bytes: std::fs::metadata(path).ok().map(|meta| meta.len()),
    }
}

fn view(helpers: &Helpers, db: &Db) -> AppResult<SettingsView> {
    Ok(SettingsView {
        settings: Settings::load(db)?,
        defaults: Settings::default(),
        context_sizes: CONTEXT_SIZES.to_vec(),
        models: helpers
            .model_files()
            .iter()
            .map(|path| model_file(path))
            .collect(),
        model: helpers.current_model()?.as_deref().map(model_file),
        models_dir: helpers
            .expected_dir(crate::helpers::setup::SetupItemId::Model)
            .display()
            .to_string(),
        setup: helpers.setup_report()?,
    })
}

/// Bring a running model in line with the settings: restarted if its model
/// or context size changed, left alone if not. A model that is stopped, or
/// not installed, stays as it is; the change applies when it next starts.
async fn apply_to_running_model(helpers: &Helpers) -> AppResult<()> {
    let state = helpers.status(ServiceId::Llm).state;
    if matches!(state, ServiceState::Starting | ServiceState::Ready) {
        helpers.start(ServiceId::Llm).await?;
    }
    Ok(())
}

#[tauri::command]
pub fn get_settings(
    helpers: State<'_, Arc<Helpers>>,
    db: State<'_, Arc<Db>>,
) -> AppResult<SettingsView> {
    view(&helpers, &db)
}

/// Store new settings. If the context size changed, a running model
/// restarts with it; otherwise nothing is restarted.
#[tauri::command]
pub async fn save_settings(
    helpers: State<'_, Arc<Helpers>>,
    db: State<'_, Arc<Db>>,
    settings: Settings,
) -> AppResult<SettingsView> {
    settings.save(&db)?;
    apply_to_running_model(&helpers).await?;
    view(&helpers, &db)
}

/// Load one of the models in the models folder.
#[tauri::command]
pub async fn select_model(
    helpers: State<'_, Arc<Helpers>>,
    db: State<'_, Arc<Db>>,
    path: String,
) -> AppResult<SettingsView> {
    helpers.select_model(&PathBuf::from(path))?;
    apply_to_running_model(&helpers).await?;
    view(&helpers, &db)
}
