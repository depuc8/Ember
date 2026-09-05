//! Launching llama.cpp's `llama-server`.
//!
//! Checked against llama.cpp build 12359:
//! - `GET /health` answers 503 while the model is loading and 200 once
//!   requests can be served. It needs no API key.
//! - With `LLAMA_API_KEY` set, every other endpoint answers 401 without
//!   that key. Without one, the server allows requests from any origin, so
//!   any page open in a browser on this machine could use the model.
//! - `--no-webui` turns off the built-in chat page, which Ember does not use.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::supervisor::process::{self, CommandSpec};
use crate::supervisor::{BoxFuture, Launcher, LogBuffer, Process};

/// Context window used until it becomes configurable in Settings.
pub const DEFAULT_CONTEXT_SIZE: u32 = 8192;

pub struct LlamaLauncher {
    pub binary: PathBuf,
    pub model: PathBuf,
    pub port: u16,
    pub context_size: u32,
    /// Required on every request except `/health`.
    pub api_key: String,
    pub http: reqwest::Client,
}

impl LlamaLauncher {
    fn command(&self) -> CommandSpec {
        let args: Vec<OsString> = vec![
            "--model".into(),
            self.model.clone().into(),
            // Loopback only: the model is never offered to the network.
            "--host".into(),
            "127.0.0.1".into(),
            "--port".into(),
            self.port.to_string().into(),
            "--ctx-size".into(),
            self.context_size.to_string().into(),
            // Never reach out to download anything.
            "--offline".into(),
            "--no-webui".into(),
            // Ember asks one question at a time; one slot keeps its cache warm.
            "--parallel".into(),
            "1".into(),
            "--log-colors".into(),
            "off".into(),
        ];
        CommandSpec {
            program: self.binary.clone(),
            args,
            // In the environment, not an argument: command lines are visible
            // to every program on the machine.
            env: vec![("LLAMA_API_KEY".to_owned(), self.api_key.clone())],
        }
    }
}

impl Launcher for LlamaLauncher {
    fn name(&self) -> &str {
        "llama-server"
    }

    fn key(&self) -> String {
        format!("{:?} {:?} ctx={}", self.binary, self.model, self.context_size)
    }

    fn port(&self) -> Option<u16> {
        Some(self.port)
    }

    /// Loading a large model from a slow disk takes a while.
    fn startup_timeout(&self) -> Duration {
        Duration::from_secs(180)
    }

    fn describe(&self) -> String {
        self.command().display()
    }

    fn spawn(&self, logs: Arc<LogBuffer>) -> Result<Box<dyn Process>, String> {
        process::spawn(&self.command(), logs)
    }

    fn probe(&self) -> BoxFuture<'_, bool> {
        let url = format!("http://127.0.0.1:{}/health", self.port);
        Box::pin(super::responds_ok(&self.http, url))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launcher() -> LlamaLauncher {
        LlamaLauncher {
            binary: PathBuf::from("/data/bin/llama-server"),
            model: PathBuf::from("/data/models/gemma 3.gguf"),
            port: 43211,
            context_size: 8192,
            api_key: "s3cret".to_owned(),
            http: reqwest::Client::new(),
        }
    }

    #[test]
    fn builds_the_expected_command_line() {
        let args: Vec<_> = launcher()
            .command()
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "--model",
                "/data/models/gemma 3.gguf",
                "--host",
                "127.0.0.1",
                "--port",
                "43211",
                "--ctx-size",
                "8192",
                "--offline",
                "--no-webui",
                "--parallel",
                "1",
                "--log-colors",
                "off",
            ]
        );
    }

    #[test]
    fn the_api_key_goes_in_the_environment_never_on_the_command_line() {
        let command = launcher().command();
        assert_eq!(
            command.env,
            [("LLAMA_API_KEY".to_owned(), "s3cret".to_owned())]
        );
        assert!(!command.display().contains("s3cret"));
        assert!(!launcher().describe().contains("s3cret"));
    }

    #[test]
    fn the_key_changes_with_model_and_context_but_not_with_the_port() {
        let base = launcher();
        let mut other_port = launcher();
        other_port.port = 9;
        assert_eq!(base.key(), other_port.key());

        let mut other_model = launcher();
        other_model.model = PathBuf::from("/data/models/other.gguf");
        assert_ne!(base.key(), other_model.key());

        let mut other_context = launcher();
        other_context.context_size = 4096;
        assert_ne!(base.key(), other_context.key());
    }
}
