use std::io;
use std::path::PathBuf;

/// Where Ember keeps its files. Everything hangs off the per-user app data
/// directory that Tauri resolves from the app identifier.
#[derive(Debug, Clone)]
pub struct AppPaths {
    data_dir: PathBuf,
}

impl AppPaths {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
        }
    }

    /// Default location of the helper binaries.
    pub fn bin_dir(&self) -> PathBuf {
        self.data_dir.join("bin")
    }

    /// Default location of `.gguf` model files.
    pub fn models_dir(&self) -> PathBuf {
        self.data_dir.join("models")
    }

    /// Default location of ZIM archives: downloads go here unless the user
    /// picks another folder, and archives found here are listed automatically.
    pub fn libraries_dir(&self) -> PathBuf {
        self.data_dir.join("libraries")
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("ember.db")
    }

    /// Files Ember generates for kiwix-serve.
    pub fn kiwix_dir(&self) -> PathBuf {
        self.data_dir.join("kiwix")
    }

    /// Create the directories users are told to put files into, so the
    /// folder named on the setup screen always exists.
    pub fn ensure_dirs(&self) -> io::Result<()> {
        for dir in [
            self.data_dir.clone(),
            self.bin_dir(),
            self.models_dir(),
            self.libraries_dir(),
            self.kiwix_dir(),
        ] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }
}
