//! Supervision of one helper process (kiwix-serve or llama-server).
//!
//! # The rule that keeps this race-free
//!
//! Every launch gets a **generation** number. `start`, `stop` and
//! `mark_not_installed` are the only code that changes which launch is
//! current, and they do it under one lock. The background task that babysits
//! a process carries the generation it was started with and may only touch
//! the shared status while that generation is still the current one.
//!
//! So a task belonging to a process that has been stopped or replaced can
//! finish whenever it likes: its updates are dropped. It also never owns or
//! clears the stop signal of another launch, because tasks never write to
//! `Inner::current` at all.

mod logs;
pub mod process;
#[cfg(test)]
mod tests;

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

pub use logs::{LogBuffer, LogLine, LogStream};

use crate::timeutil;

/// How often a starting process is asked whether it is ready.
const PROBE_INTERVAL: Duration = Duration::from_millis(250);
/// How long `stop` waits for the old process to be reaped before returning.
const STOP_WAIT: Duration = Duration::from_secs(5);
const LOG_CAPACITY: usize = 2000;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceId {
    Kiwix,
    Llm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceState {
    /// A file the service needs (binary or model) is missing.
    NotInstalled,
    Stopped,
    Starting,
    Ready,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ServiceStatus {
    pub service: ServiceId,
    pub state: ServiceState,
    pub port: Option<u16>,
    pub pid: Option<u32>,
    /// Why the service is in `Error` or `NotInstalled`.
    pub message: Option<String>,
    /// When the state last changed (RFC 3339).
    pub since: String,
}

/// Knows how to run one configuration of a helper.
pub trait Launcher: Send + Sync + 'static {
    /// Name used in messages, e.g. "kiwix-serve".
    fn name(&self) -> &str;
    /// Identifies the configuration. Starting with the key that is already
    /// running is a no-op; a different key replaces the running process.
    /// The port is not part of it.
    fn key(&self) -> String;
    fn port(&self) -> Option<u16>;
    fn startup_timeout(&self) -> Duration;
    /// The command line, for the log.
    fn describe(&self) -> String;
    /// Start the process. Its output goes to `logs`.
    fn spawn(&self, logs: Arc<LogBuffer>) -> Result<Box<dyn Process>, String>;
    /// One readiness check: true once the process answers requests.
    fn probe(&self) -> BoxFuture<'_, bool>;
}

/// A running helper process.
pub trait Process: Send {
    fn pid(&self) -> Option<u32>;
    /// Resolves when the process has exited, with a description such as
    /// "exit code 1". Must be safe to drop and call again.
    fn wait(&mut self) -> BoxFuture<'_, String>;
    /// Kill the process and wait until it is gone.
    fn kill(&mut self) -> BoxFuture<'_, ()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartOutcome {
    Started,
    /// The same configuration is already starting or ready; nothing was done.
    AlreadyRunning,
}

pub type StatusListener = Box<dyn Fn(&ServiceStatus) + Send + Sync>;

pub struct Supervisor {
    shared: Arc<Shared>,
    runtime: Handle,
}

struct Shared {
    inner: Mutex<Inner>,
    logs: Arc<LogBuffer>,
    /// Called with the lock held, so listeners see changes in the order they
    /// happened. It must not call back into the supervisor.
    listener: StatusListener,
}

struct Inner {
    /// Bumped by every `start`, `stop` and `mark_not_installed`.
    generation: u64,
    status: ServiceStatus,
    /// The launch that owns `generation`, if any. Its task may already have
    /// finished (the process exited); it stays here until replaced.
    current: Option<Launch>,
}

struct Launch {
    key: String,
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

impl Supervisor {
    pub fn new(service: ServiceId, runtime: Handle, listener: StatusListener) -> Self {
        Self {
            shared: Arc::new(Shared {
                inner: Mutex::new(Inner {
                    generation: 0,
                    status: ServiceStatus {
                        service,
                        state: ServiceState::Stopped,
                        port: None,
                        pid: None,
                        message: None,
                        since: timeutil::now_rfc3339(),
                    },
                    current: None,
                }),
                logs: Arc::new(LogBuffer::new(LOG_CAPACITY)),
                listener,
            }),
            runtime,
        }
    }

    pub fn status(&self) -> ServiceStatus {
        self.shared.lock().status.clone()
    }

    pub fn logs(&self) -> &LogBuffer {
        &self.shared.logs
    }

    /// Make sure the helper is running with this configuration. Safe to call
    /// at any time and any number of times.
    pub fn start(&self, launcher: Arc<dyn Launcher>) -> StartOutcome {
        let mut inner = self.shared.lock();

        let key = launcher.key();
        let alive = matches!(
            inner.status.state,
            ServiceState::Starting | ServiceState::Ready
        );
        if alive && inner.current.as_ref().is_some_and(|c| c.key == key) {
            return StartOutcome::AlreadyRunning;
        }

        // Retire whatever was current. Its task kills and reaps its own
        // process; from here on its generation is stale.
        if let Some(previous) = inner.current.take() {
            previous.cancel.cancel();
        }
        inner.generation += 1;
        let generation = inner.generation;

        self.shared.set_status(
            &mut inner,
            ServiceState::Starting,
            launcher.port(),
            None,
            None,
        );

        let cancel = CancellationToken::new();
        let task = self.runtime.spawn(supervise(
            self.shared.clone(),
            generation,
            launcher,
            cancel.clone(),
        ));
        inner.current = Some(Launch { key, cancel, task });
        StartOutcome::Started
    }

    /// Stop the helper. Returns once its process is gone (or after a short
    /// wait). Does not wait for a startup check: a process that is still
    /// starting is killed right away. A no-op when nothing was launched.
    pub async fn stop(&self) {
        let previous = {
            let mut inner = self.shared.lock();
            let Some(previous) = inner.current.take() else {
                return;
            };
            previous.cancel.cancel();
            inner.generation += 1;
            self.shared
                .set_status(&mut inner, ServiceState::Stopped, None, None, None);
            previous
        };
        self.shared.logs.push(LogStream::Ember, "Stop requested.");
        let _ = tokio::time::timeout(STOP_WAIT, previous.task).await;
    }

    /// Record that the helper cannot run because a file is missing, stopping
    /// it first if it was running.
    pub async fn mark_not_installed(&self, message: String) {
        let previous = {
            let mut inner = self.shared.lock();
            let previous = inner.current.take();
            if let Some(previous) = &previous {
                previous.cancel.cancel();
            }
            inner.generation += 1;
            let unchanged = inner.status.state == ServiceState::NotInstalled
                && inner.status.message.as_deref() == Some(message.as_str());
            if !unchanged {
                self.shared.set_status(
                    &mut inner,
                    ServiceState::NotInstalled,
                    None,
                    None,
                    Some(message),
                );
            }
            previous
        };
        if let Some(previous) = previous {
            let _ = tokio::time::timeout(STOP_WAIT, previous.task).await;
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_status(
        &self,
        inner: &mut Inner,
        state: ServiceState,
        port: Option<u16>,
        pid: Option<u32>,
        message: Option<String>,
    ) {
        if inner.status.state != state {
            inner.status.since = timeutil::now_rfc3339();
        }
        inner.status.state = state;
        inner.status.port = port;
        inner.status.pid = pid;
        inner.status.message = message;
        (self.listener)(&inner.status);
    }

    /// Apply a status change on behalf of the task for `generation`.
    /// Dropped, returning false, if that launch is no longer the current one.
    fn update_if_current(
        &self,
        generation: u64,
        change: impl FnOnce(&ServiceStatus) -> (ServiceState, Option<u32>, Option<String>),
    ) -> bool {
        let mut inner = self.lock();
        if inner.generation != generation {
            return false;
        }
        let (state, pid, message) = change(&inner.status);
        // A process that is not running has no port to offer.
        let port = match state {
            ServiceState::Starting | ServiceState::Ready => inner.status.port,
            _ => None,
        };
        self.set_status(&mut inner, state, port, pid, message);
        true
    }
}

enum Startup {
    Ready,
    Cancelled,
    Exited(String),
    TimedOut,
}

/// The life of one launch: spawn, wait until ready, then watch for exit.
/// The stop signal is watched at every step, including during startup.
async fn supervise(
    shared: Arc<Shared>,
    generation: u64,
    launcher: Arc<dyn Launcher>,
    cancel: CancellationToken,
) {
    let name = launcher.name().to_owned();
    let logs = &shared.logs;

    if cancel.is_cancelled() {
        return;
    }
    let run_start = logs.latest_seq();
    logs.push(
        LogStream::Ember,
        &format!("Starting {name}: {}", launcher.describe()),
    );
    let mut process = match launcher.spawn(shared.logs.clone()) {
        Ok(process) => process,
        Err(error) => {
            logs.push(
                LogStream::Ember,
                &format!("Could not start {name}: {error}"),
            );
            shared.update_if_current(generation, |_| (ServiceState::Error, None, Some(error)));
            return;
        }
    };
    let pid = process.pid();
    shared.update_if_current(generation, |_| (ServiceState::Starting, pid, None));

    let timeout = launcher.startup_timeout();
    let startup = {
        let until_ready = async {
            while !launcher.probe().await {
                tokio::time::sleep(PROBE_INTERVAL).await;
            }
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Startup::Cancelled,
            exit = process.wait() => Startup::Exited(exit),
            _ = until_ready => Startup::Ready,
            _ = tokio::time::sleep(timeout) => Startup::TimedOut,
        }
    };

    match startup {
        Startup::Ready => {
            if shared.update_if_current(generation, |_| (ServiceState::Ready, pid, None)) {
                logs.push(LogStream::Ember, &format!("{name} is ready."));
            }
        }
        Startup::Cancelled => {
            process.kill().await;
            logs.push(LogStream::Ember, &format!("{name} stopped while starting."));
            return;
        }
        Startup::Exited(exit) => {
            let message = with_last_output(
                format!("{name} exited during startup ({exit})"),
                logs.last_process_line(run_start),
            );
            logs.push(LogStream::Ember, &message);
            shared.update_if_current(generation, |_| (ServiceState::Error, None, Some(message)));
            return;
        }
        Startup::TimedOut => {
            process.kill().await;
            let message = with_last_output(
                format!(
                    "{name} did not become ready within {} seconds",
                    timeout.as_secs()
                ),
                logs.last_process_line(run_start),
            );
            logs.push(LogStream::Ember, &message);
            shared.update_if_current(generation, |_| (ServiceState::Error, None, Some(message)));
            return;
        }
    }

    let exit = tokio::select! {
        biased;
        _ = cancel.cancelled() => None,
        exit = process.wait() => Some(exit),
    };
    match exit {
        None => {
            process.kill().await;
            logs.push(LogStream::Ember, &format!("{name} stopped."));
        }
        Some(exit) => {
            let message = with_last_output(
                format!("{name} exited unexpectedly ({exit})"),
                logs.last_process_line(run_start),
            );
            logs.push(LogStream::Ember, &message);
            shared.update_if_current(generation, |_| (ServiceState::Error, None, Some(message)));
        }
    }
}

fn with_last_output(message: String, last_line: Option<String>) -> String {
    match last_line {
        Some(line) => format!("{message}. Last output: {line}"),
        None => format!("{message}. It printed nothing."),
    }
}
