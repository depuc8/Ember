//! Ember's own log: a file in the system's log folder that survives the
//! run, so a problem can be looked into after the fact.
//!
//! Helper output is kept separately, in memory, for the log drawer. This log
//! holds what Ember itself notices: failures in the background, errors the
//! UI reports, and panics.

use std::path::PathBuf;

use log::LevelFilter;
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_log::{RotationStrategy, Target, TargetKind, TimezoneStrategy};

/// The log file's name, without its extension.
const FILE_NAME: &str = "ember";
/// When the file passes this size it is set aside and a new one started.
const MAX_FILE_BYTES: u128 = 2 * 1024 * 1024;
/// How many set-aside files are kept, besides the current one.
const KEEP_FILES: usize = 4;

/// The logging plugin: Ember's messages at `info` and above, other crates'
/// only when they warn. Debug builds also print to the terminal.
pub fn plugin<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
    let mut targets = vec![Target::new(TargetKind::LogDir {
        file_name: Some(FILE_NAME.into()),
    })];
    if cfg!(debug_assertions) {
        targets.push(Target::new(TargetKind::Stderr));
    }
    tauri_plugin_log::Builder::new()
        .clear_targets()
        .targets(targets)
        .level(LevelFilter::Warn)
        .level_for("ember_lib", LevelFilter::Info)
        .max_file_size(MAX_FILE_BYTES)
        .rotation_strategy(RotationStrategy::KeepSome(KEEP_FILES))
        .timezone_strategy(TimezoneStrategy::UseLocal)
        .build()
}

/// Write panics to the log as well as to stderr, where nobody sees them in
/// an installed app.
pub fn log_panics() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!(" at {}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown cause".to_owned());
        let thread = std::thread::current();
        log::error!(
            "panic in thread {}{location}: {message}",
            thread.name().unwrap_or("unnamed")
        );
        previous(info);
    }));
}

/// The folder the log files are written to.
pub fn log_dir<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    app.path().app_log_dir().ok()
}
