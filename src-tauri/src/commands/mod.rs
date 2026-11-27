//! The commands the UI can call. Native dialogs and "open folder" are done
//! here in Rust, limited to the files and folders Ember owns, so the webview
//! itself is granted no file-system or shell access.

pub mod chat;
pub mod diagnostics;
pub mod helpers;
pub mod library;
pub mod settings;
pub mod viewer;
