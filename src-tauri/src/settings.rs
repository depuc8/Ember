//! The settings that tune the model and retrieval, stored in the database.
//!
//! Helper binary paths and the chosen model are stored separately, as part
//! of setup (see `helpers::setup`), because the setup screen edits them too.

use serde::{Deserialize, Serialize};

use crate::db::Db;
use crate::error::{AppError, AppResult};

/// Database keys for each setting.
mod keys {
    pub const CONTEXT_SIZE: &str = "context_size";
    pub const TEMPERATURE: &str = "temperature";
    pub const TOP_P: &str = "top_p";
    pub const MAX_TOKENS: &str = "max_tokens";
    pub const MAX_SOURCES: &str = "max_sources";
}

/// Context windows offered, in tokens.
pub const CONTEXT_SIZES: [u32; 6] = [2048, 4096, 8192, 16384, 32768, 65536];

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// The model's context window, in tokens. Changing it restarts the model.
    pub context_size: u32,
    /// 0 is predictable, higher is more varied.
    pub temperature: f32,
    /// Only the most likely tokens whose probabilities add up to this are considered.
    pub top_p: f32,
    /// The longest an answer may be, in tokens.
    pub max_tokens: u32,
    /// The most articles an answer may draw on.
    pub max_sources: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            context_size: 8192,
            temperature: 0.7,
            top_p: 0.95,
            max_tokens: 1024,
            max_sources: 5,
        }
    }
}

impl Settings {
    /// Check every value, saying what is wrong with the first bad one.
    pub fn validate(&self) -> Result<(), String> {
        if !CONTEXT_SIZES.contains(&self.context_size) {
            return Err(format!(
                "The context size must be one of {CONTEXT_SIZES:?}."
            ));
        }
        if !(0.0..=2.0).contains(&self.temperature) || self.temperature.is_nan() {
            return Err("The temperature must be between 0 and 2.".to_owned());
        }
        if !(0.05..=1.0).contains(&self.top_p) || self.top_p.is_nan() {
            return Err("Top p must be between 0.05 and 1.".to_owned());
        }
        if !(64..=8192).contains(&self.max_tokens) {
            return Err("The answer length must be between 64 and 8192 tokens.".to_owned());
        }
        // The answer must leave room for the question and its sources.
        if self.max_tokens > self.context_size / 2 {
            return Err(format!(
                "The answer length can be at most half the context size ({} tokens).",
                self.context_size / 2
            ));
        }
        if !(1..=10).contains(&self.max_sources) {
            return Err("The number of sources must be between 1 and 10.".to_owned());
        }
        Ok(())
    }

    /// The stored settings. Missing or unreadable values fall back to their
    /// defaults, and a combination that is no longer valid as a whole
    /// falls back entirely, so a damaged value can never stop the app.
    pub fn load(db: &Db) -> AppResult<Self> {
        let defaults = Self::default();
        let read = |key: &str| -> AppResult<Option<String>> { db.get_setting(key) };
        let number = |key: &str| -> AppResult<Option<f64>> {
            Ok(read(key)?
                .and_then(|value| value.parse::<f64>().ok())
                .filter(|n| n.is_finite()))
        };
        let settings = Self {
            context_size: number(keys::CONTEXT_SIZE)?.map_or(defaults.context_size, |n| n as u32),
            temperature: number(keys::TEMPERATURE)?.map_or(defaults.temperature, |n| n as f32),
            top_p: number(keys::TOP_P)?.map_or(defaults.top_p, |n| n as f32),
            max_tokens: number(keys::MAX_TOKENS)?.map_or(defaults.max_tokens, |n| n as u32),
            max_sources: number(keys::MAX_SOURCES)?.map_or(defaults.max_sources, |n| n as u32),
        };
        Ok(if settings.validate().is_ok() {
            settings
        } else {
            defaults
        })
    }

    /// Store the settings, refusing invalid ones.
    pub fn save(&self, db: &Db) -> AppResult<()> {
        self.validate().map_err(AppError::msg)?;
        db.set_setting(keys::CONTEXT_SIZE, &self.context_size.to_string())?;
        db.set_setting(keys::TEMPERATURE, &self.temperature.to_string())?;
        db.set_setting(keys::TOP_P, &self.top_p.to_string())?;
        db.set_setting(keys::MAX_TOKENS, &self.max_tokens.to_string())?;
        db.set_setting(keys::MAX_SOURCES, &self.max_sources.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_valid_and_what_a_fresh_database_gives() {
        assert_eq!(Settings::default().validate(), Ok(()));
        let db = Db::open_in_memory();
        assert_eq!(Settings::load(&db).unwrap(), Settings::default());
    }

    #[test]
    fn saved_settings_come_back() {
        let db = Db::open_in_memory();
        let chosen = Settings {
            context_size: 4096,
            temperature: 0.2,
            top_p: 0.9,
            max_tokens: 512,
            max_sources: 3,
        };
        chosen.save(&db).unwrap();
        assert_eq!(Settings::load(&db).unwrap(), chosen);
    }

    #[test]
    fn invalid_settings_are_refused_with_a_reason_and_not_stored() {
        let db = Db::open_in_memory();
        let cases = [
            (
                Settings {
                    context_size: 5000,
                    ..Settings::default()
                },
                "context size",
            ),
            (
                Settings {
                    temperature: 3.0,
                    ..Settings::default()
                },
                "temperature",
            ),
            (
                Settings {
                    temperature: f32::NAN,
                    ..Settings::default()
                },
                "temperature",
            ),
            (
                Settings {
                    top_p: 0.0,
                    ..Settings::default()
                },
                "Top p",
            ),
            (
                Settings {
                    max_tokens: 10,
                    ..Settings::default()
                },
                "answer length",
            ),
            (
                Settings {
                    context_size: 2048,
                    max_tokens: 2000,
                    ..Settings::default()
                },
                "half the context",
            ),
            (
                Settings {
                    max_sources: 0,
                    ..Settings::default()
                },
                "number of sources",
            ),
            (
                Settings {
                    max_sources: 11,
                    ..Settings::default()
                },
                "number of sources",
            ),
        ];
        for (settings, reason) in cases {
            let error = settings.save(&db).unwrap_err().to_string();
            assert!(error.contains(reason), "{settings:?}: {error}");
        }
        assert_eq!(
            Settings::load(&db).unwrap(),
            Settings::default(),
            "nothing was stored"
        );
    }

    #[test]
    fn a_damaged_stored_value_falls_back_instead_of_failing() {
        let db = Db::open_in_memory();
        db.set_setting(keys::TEMPERATURE, "warm").unwrap();
        db.set_setting(keys::TOP_P, "0.5").unwrap();
        let loaded = Settings::load(&db).unwrap();
        assert_eq!(loaded.temperature, Settings::default().temperature);
        assert_eq!(loaded.top_p, 0.5);

        // A combination that no longer fits together falls back as a whole.
        db.set_setting(keys::CONTEXT_SIZE, "2048").unwrap();
        db.set_setting(keys::MAX_TOKENS, "4096").unwrap();
        assert_eq!(Settings::load(&db).unwrap(), Settings::default());
    }
}
