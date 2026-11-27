//! Finding the files the helpers need: the two binaries and a model.
//!
//! Each is looked for at the path the user chose, if they chose one, and
//! otherwise in its default folder under the app data directory. Nothing is
//! guessed: a chosen path that has gone missing is reported, not silently
//! replaced by a default.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupItemId {
    KiwixServe,
    LlamaServer,
    Model,
}

/// One file Ember needs, and whether it was found.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SetupItem {
    pub id: SetupItemId,
    /// Short name, e.g. "kiwix-serve".
    pub title: String,
    /// What it is for, in a few words.
    pub purpose: String,
    pub ok: bool,
    /// The file in use, when found.
    pub path: Option<String>,
    /// The file name to look for, e.g. "kiwix-serve.exe" or "a .gguf file".
    pub expected_name: String,
    /// The folder to put it in.
    pub expected_dir: String,
    /// The path the user picked, if they picked one.
    pub custom_path: Option<String>,
    /// What is wrong, when not found.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SetupReport {
    pub items: Vec<SetupItem>,
    /// kiwix-serve is present: libraries can be opened and read.
    pub reader_ready: bool,
    /// llama-server and a model are present: chat can work.
    pub chat_ready: bool,
    /// The user chose to carry on without chat.
    pub reader_only: bool,
}

/// The file name of a helper binary on this platform.
pub fn binary_file_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_owned()
    }
}

/// Locate a helper binary.
pub fn resolve_binary(
    custom: Option<&Path>,
    bin_dir: &Path,
    base_name: &str,
) -> Result<PathBuf, String> {
    let file_name = binary_file_name(base_name);
    let path = match custom {
        Some(custom) => {
            if !custom.is_file() {
                return Err(format!(
                    "The chosen file no longer exists: {}",
                    custom.display()
                ));
            }
            custom.to_path_buf()
        }
        None => {
            let default = bin_dir.join(&file_name);
            if !default.is_file() {
                return Err(format!(
                    "{file_name} was not found in {}",
                    bin_dir.display()
                ));
            }
            default
        }
    };
    if !is_executable(&path) {
        return Err(format!(
            "{} is not marked as executable. Run: chmod +x \"{}\"",
            path.display(),
            path.display()
        ));
    }
    Ok(path)
}

/// The `.gguf` models in `models_dir`, sorted by name. Multimodal projector
/// files (`mmproj-*`) ship alongside models but cannot be chatted with.
pub fn list_models(models_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(models_dir) else {
        return Vec::new();
    };
    let mut models: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && is_model_file(path))
        .collect();
    models.sort();
    models
}

fn is_model_file(path: &Path) -> bool {
    let is_gguf = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gguf"));
    let is_projector = path.file_name().is_some_and(|name| {
        name.to_string_lossy()
            .to_ascii_lowercase()
            .starts_with("mmproj")
    });
    is_gguf && !is_projector
}

/// Locate the model to load: the chosen one, else the first in `models_dir`.
pub fn resolve_model(custom: Option<&Path>, models_dir: &Path) -> Result<PathBuf, String> {
    if let Some(custom) = custom {
        if !custom.is_file() {
            return Err(format!(
                "The chosen model no longer exists: {}",
                custom.display()
            ));
        }
        return Ok(custom.to_path_buf());
    }
    list_models(models_dir)
        .into_iter()
        .next()
        .ok_or_else(|| format!("No .gguf model was found in {}", models_dir.display()))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|meta| meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(_path: &Path) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn touch(path: &Path, executable: bool) {
        fs::write(path, b"x").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if executable { 0o755 } else { 0o644 };
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }
        #[cfg(not(unix))]
        let _ = executable;
    }

    #[test]
    fn finds_a_binary_in_the_default_folder() {
        let dir = tempfile::tempdir().unwrap();
        let expected = dir.path().join(binary_file_name("kiwix-serve"));
        touch(&expected, true);
        assert_eq!(
            resolve_binary(None, dir.path(), "kiwix-serve"),
            Ok(expected)
        );
    }

    #[test]
    fn a_missing_binary_names_the_file_and_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let problem = resolve_binary(None, dir.path(), "llama-server").unwrap_err();
        assert_eq!(
            problem,
            format!(
                "{} was not found in {}",
                binary_file_name("llama-server"),
                dir.path().display()
            )
        );
    }

    #[test]
    fn a_directory_with_the_right_name_is_not_a_binary() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(binary_file_name("kiwix-serve"))).unwrap();
        assert!(resolve_binary(None, dir.path(), "kiwix-serve").is_err());
    }

    #[test]
    fn a_custom_path_wins_over_the_default_folder() {
        let dir = tempfile::tempdir().unwrap();
        touch(&dir.path().join(binary_file_name("kiwix-serve")), true);
        let custom = dir.path().join("my-kiwix");
        touch(&custom, true);
        assert_eq!(
            resolve_binary(Some(&custom), dir.path(), "kiwix-serve"),
            Ok(custom)
        );
    }

    #[test]
    fn a_custom_path_that_vanished_is_reported_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        // A perfectly good default exists, but the user chose another file.
        touch(&dir.path().join(binary_file_name("kiwix-serve")), true);
        let gone = dir.path().join("gone");
        let problem = resolve_binary(Some(&gone), dir.path(), "kiwix-serve").unwrap_err();
        assert_eq!(
            problem,
            format!("The chosen file no longer exists: {}", gone.display())
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_binary_without_the_executable_bit_says_how_to_fix_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kiwix-serve");
        touch(&path, false);
        let problem = resolve_binary(None, dir.path(), "kiwix-serve").unwrap_err();
        assert!(problem.contains("not marked as executable"), "{problem}");
        assert!(problem.contains("chmod +x"), "{problem}");
    }

    #[test]
    fn lists_gguf_models_sorted_and_skips_everything_else() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "zeta.gguf",
            "alpha.GGUF",
            "mmproj-alpha.gguf",
            "notes.txt",
            "half.gguf.part",
        ] {
            touch(&dir.path().join(name), false);
        }
        fs::create_dir(dir.path().join("folder.gguf")).unwrap();

        let names: Vec<_> = list_models(dir.path())
            .into_iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["alpha.GGUF", "zeta.gguf"]);
    }

    #[test]
    fn listing_a_folder_that_does_not_exist_is_empty_not_an_error() {
        assert!(list_models(Path::new("/definitely/not/here")).is_empty());
    }

    #[test]
    fn the_first_model_is_used_when_none_was_chosen() {
        let dir = tempfile::tempdir().unwrap();
        touch(&dir.path().join("b.gguf"), false);
        touch(&dir.path().join("a.gguf"), false);
        assert_eq!(
            resolve_model(None, dir.path()),
            Ok(dir.path().join("a.gguf"))
        );
    }

    #[test]
    fn no_model_names_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            resolve_model(None, dir.path()).unwrap_err(),
            format!("No .gguf model was found in {}", dir.path().display())
        );
    }

    #[test]
    fn a_chosen_model_that_vanished_is_reported_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        touch(&dir.path().join("a.gguf"), false);
        let gone = dir.path().join("gone.gguf");
        assert_eq!(
            resolve_model(Some(&gone), dir.path()).unwrap_err(),
            format!("The chosen model no longer exists: {}", gone.display())
        );
    }
}
