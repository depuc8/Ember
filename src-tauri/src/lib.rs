mod db;
mod error;
mod helpers;
mod paths;
mod supervisor;
mod timeutil;

pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("failed to start Ember");
}
