//! State-machine tests for the supervisor, run against fake processes on a
//! paused clock so they are fast and deterministic.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::{watch, Notify};
use tokio::time::Instant;

use super::*;

/// What a test can observe about, and do to, one fake helper configuration.
#[derive(Clone)]
struct Fake {
    key: String,
    port: u16,
    pid: u32,
    timeout: Duration,
    /// What `probe` answers.
    ready: Arc<AtomicBool>,
    /// When set, `spawn` fails with this message.
    spawn_error: Option<String>,
    /// Send `Some(description)` to make the process exit on its own.
    exit: watch::Sender<Option<String>>,
    /// When set, `kill` blocks until `release_kill` is notified.
    slow_kill: bool,
    release_kill: Arc<Notify>,
    spawned: Arc<AtomicUsize>,
    kill_requested: Arc<AtomicUsize>,
    killed: Arc<AtomicUsize>,
    /// A line the process "prints" as soon as it starts.
    prints: Option<String>,
}

impl Fake {
    fn new(key: &str, port: u16) -> Self {
        Self {
            key: key.to_owned(),
            port,
            pid: u32::from(port) + 10_000,
            timeout: Duration::from_secs(30),
            ready: Arc::new(AtomicBool::new(false)),
            spawn_error: None,
            exit: watch::channel(None).0,
            slow_kill: false,
            release_kill: Arc::new(Notify::new()),
            spawned: Arc::new(AtomicUsize::new(0)),
            kill_requested: Arc::new(AtomicUsize::new(0)),
            killed: Arc::new(AtomicUsize::new(0)),
            prints: None,
        }
    }

    fn launcher(&self) -> Arc<dyn Launcher> {
        Arc::new(self.clone())
    }
    fn become_ready(&self) {
        self.ready.store(true, Ordering::SeqCst);
    }
    fn exit_with(&self, description: &str) {
        self.exit.send_replace(Some(description.to_owned()));
    }
    fn spawned(&self) -> usize {
        self.spawned.load(Ordering::SeqCst)
    }
    fn killed(&self) -> usize {
        self.killed.load(Ordering::SeqCst)
    }
}

impl Launcher for Fake {
    fn name(&self) -> &str {
        "fake-helper"
    }
    fn key(&self) -> String {
        self.key.clone()
    }
    fn port(&self) -> Option<u16> {
        Some(self.port)
    }
    fn startup_timeout(&self) -> Duration {
        self.timeout
    }
    fn describe(&self) -> String {
        format!("fake-helper --port {}", self.port)
    }
    fn spawn(&self, logs: Arc<LogBuffer>) -> Result<Box<dyn Process>, String> {
        if let Some(error) = &self.spawn_error {
            return Err(error.clone());
        }
        self.spawned.fetch_add(1, Ordering::SeqCst);
        if let Some(line) = &self.prints {
            logs.push(LogStream::Stderr, line);
        }
        Ok(Box::new(FakeProcess {
            fake: self.clone(),
            exit: self.exit.subscribe(),
        }))
    }
    fn probe(&self) -> BoxFuture<'_, bool> {
        Box::pin(async move { self.ready.load(Ordering::SeqCst) })
    }
}

struct FakeProcess {
    fake: Fake,
    exit: watch::Receiver<Option<String>>,
}

impl Process for FakeProcess {
    fn pid(&self) -> Option<u32> {
        Some(self.fake.pid)
    }
    fn wait(&mut self) -> BoxFuture<'_, String> {
        Box::pin(async move {
            let description = match self.exit.wait_for(Option::is_some).await {
                Ok(value) => value.clone(),
                Err(_) => None,
            };
            match description {
                Some(description) => description,
                None => std::future::pending().await,
            }
        })
    }
    fn kill(&mut self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            self.fake.kill_requested.fetch_add(1, Ordering::SeqCst);
            if self.fake.slow_kill {
                self.fake.release_kill.notified().await;
            }
            self.fake.killed.fetch_add(1, Ordering::SeqCst);
        })
    }
}

/// A supervisor plus a record of every status it announced.
struct Harness {
    supervisor: Supervisor,
    history: Arc<Mutex<Vec<ServiceStatus>>>,
}

impl Harness {
    fn new() -> Self {
        let history = Arc::new(Mutex::new(Vec::new()));
        let sink = history.clone();
        let supervisor = Supervisor::new(
            ServiceId::Kiwix,
            Handle::current(),
            Box::new(move |status| sink.lock().unwrap().push(status.clone())),
        );
        Self {
            supervisor,
            history,
        }
    }

    fn state(&self) -> ServiceState {
        self.supervisor.status().state
    }

    fn states(&self) -> Vec<ServiceState> {
        let mut states: Vec<_> = self
            .history
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.state)
            .collect();
        states.dedup();
        states
    }

    /// Let background tasks run until the supervisor reaches `state`.
    async fn until(&self, state: ServiceState) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.state() != state {
            assert!(
                Instant::now() < deadline,
                "never reached {state:?}; history: {:?}",
                self.states()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

/// Let every runnable task make progress without moving the clock far.
async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    tokio::time::sleep(Duration::from_millis(1)).await;
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

async fn until(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting until {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

// --- the ordinary life cycle -------------------------------------------------

#[tokio::test(start_paused = true)]
async fn starts_then_becomes_ready_with_port_and_pid() {
    let h = Harness::new();
    let a = Fake::new("a", 4001);

    assert_eq!(h.supervisor.start(a.launcher()), StartOutcome::Started);
    assert_eq!(h.state(), ServiceState::Starting);
    assert_eq!(h.supervisor.status().port, Some(4001));

    a.become_ready();
    h.until(ServiceState::Ready).await;

    let status = h.supervisor.status();
    assert_eq!(status.port, Some(4001));
    assert_eq!(status.pid, Some(a.pid));
    assert_eq!(status.message, None);
    assert_eq!(h.states(), [ServiceState::Starting, ServiceState::Ready]);
}

#[tokio::test(start_paused = true)]
async fn stop_kills_the_process_and_clears_port_and_pid() {
    let h = Harness::new();
    let a = Fake::new("a", 4001);
    h.supervisor.start(a.launcher());
    a.become_ready();
    h.until(ServiceState::Ready).await;

    h.supervisor.stop().await;

    let status = h.supervisor.status();
    assert_eq!(status.state, ServiceState::Stopped);
    assert_eq!((status.port, status.pid), (None, None));
    assert_eq!(a.killed(), 1);
}

// --- start and stop are safe to repeat and to call in any order --------------

#[tokio::test(start_paused = true)]
async fn start_twice_with_the_same_configuration_launches_once() {
    let h = Harness::new();
    let a = Fake::new("a", 4001);

    assert_eq!(h.supervisor.start(a.launcher()), StartOutcome::Started);
    assert_eq!(
        h.supervisor.start(a.launcher()),
        StartOutcome::AlreadyRunning
    );
    a.become_ready();
    h.until(ServiceState::Ready).await;
    assert_eq!(
        h.supervisor.start(a.launcher()),
        StartOutcome::AlreadyRunning
    );

    settle().await;
    assert_eq!(a.spawned(), 1);
    assert_eq!(a.killed(), 0);
    assert_eq!(h.state(), ServiceState::Ready);
}

#[tokio::test(start_paused = true)]
async fn stop_before_any_start_and_stop_twice_are_no_ops() {
    let h = Harness::new();
    h.supervisor.stop().await;
    h.supervisor.stop().await;
    assert_eq!(h.state(), ServiceState::Stopped);
    assert!(
        h.history.lock().unwrap().is_empty(),
        "nothing changed, nothing announced"
    );

    let a = Fake::new("a", 4001);
    h.supervisor.start(a.launcher());
    a.become_ready();
    h.until(ServiceState::Ready).await;

    h.supervisor.stop().await;
    h.supervisor.stop().await;
    assert_eq!(h.state(), ServiceState::Stopped);
    assert_eq!(
        a.killed(),
        1,
        "the second stop must not kill anything again"
    );
}

#[tokio::test(start_paused = true)]
async fn start_stop_start_in_quick_succession_ends_up_running() {
    let h = Harness::new();
    let a = Fake::new("a", 4001);
    a.become_ready();

    h.supervisor.start(a.launcher());
    h.supervisor.stop().await;
    h.supervisor.start(a.launcher());
    h.supervisor.start(a.launcher());
    h.until(ServiceState::Ready).await;
    settle().await;

    assert_eq!(h.state(), ServiceState::Ready);
    assert_eq!(h.supervisor.status().port, Some(4001));

    // The first launch was either never spawned (stopped before its task
    // ran) or spawned and killed. Either way exactly one process survives.
    assert_eq!(a.spawned() - a.killed(), 1);

    h.supervisor.stop().await;
    assert_eq!(a.spawned() - a.killed(), 0);
}

// --- stopping never waits for a startup check --------------------------------

#[tokio::test(start_paused = true)]
async fn stop_during_startup_returns_at_once_and_no_late_error_appears() {
    let h = Harness::new();
    let a = Fake::new("a", 4001); // never becomes ready; 30 s startup timeout
    h.supervisor.start(a.launcher());
    until("the process is spawned", || a.spawned() == 1).await;
    assert_eq!(h.state(), ServiceState::Starting);

    let before = Instant::now();
    h.supervisor.stop().await;
    let waited = before.elapsed();

    assert!(
        waited < Duration::from_secs(1),
        "stop waited {waited:?} for a process that was still starting"
    );
    assert_eq!(h.state(), ServiceState::Stopped);
    assert_eq!(a.killed(), 1);

    // Long after the startup deadline would have fired, still just Stopped.
    tokio::time::sleep(Duration::from_secs(120)).await;
    assert_eq!(h.state(), ServiceState::Stopped);
    assert_eq!(h.states(), [ServiceState::Starting, ServiceState::Stopped]);
}

// --- an old launch can never disturb the current one -------------------------

#[tokio::test(start_paused = true)]
async fn a_replaced_process_exiting_late_does_not_touch_the_new_one() {
    let h = Harness::new();
    let old = Fake::new("old", 4001);
    let new = Fake::new("new", 4002);

    h.supervisor.start(old.launcher());
    old.become_ready();
    h.until(ServiceState::Ready).await;

    // Replace it. The new process is ready before the old one is cleaned up.
    assert_eq!(h.supervisor.start(new.launcher()), StartOutcome::Started);
    new.become_ready();
    h.until(ServiceState::Ready).await;
    assert_eq!(h.supervisor.status().port, Some(4002));

    // Now the old process reports its exit, as a crash would.
    old.exit_with("exit code 1");
    settle().await;
    tokio::time::sleep(Duration::from_secs(60)).await;

    let status = h.supervisor.status();
    assert_eq!(status.state, ServiceState::Ready);
    assert_eq!(status.port, Some(4002));
    assert_eq!(status.pid, Some(new.pid));
    assert_eq!(status.message, None);
    assert_eq!(
        h.states(),
        [
            ServiceState::Starting,
            ServiceState::Ready,
            ServiceState::Starting,
            ServiceState::Ready
        ],
        "no Error or Stopped may leak in from the old launch"
    );
    assert_eq!(
        new.killed(),
        0,
        "the old launch must not kill the new process"
    );
    assert_eq!(old.killed(), 1);

    // The new launch still owns a working stop signal.
    h.supervisor.stop().await;
    assert_eq!(new.killed(), 1);
    assert_eq!(h.state(), ServiceState::Stopped);
}

#[tokio::test(start_paused = true)]
async fn an_old_process_that_is_slow_to_die_cannot_reset_the_new_state() {
    let h = Harness::new();
    let mut old = Fake::new("old", 4001);
    old.slow_kill = true;
    let new = Fake::new("new", 4002);

    h.supervisor.start(old.launcher());
    old.become_ready();
    h.until(ServiceState::Ready).await;

    // Stop does not hang forever on a process that refuses to die...
    h.supervisor.stop().await;
    assert_eq!(h.state(), ServiceState::Stopped);
    assert_eq!(old.kill_requested.load(Ordering::SeqCst), 1);
    assert_eq!(old.killed(), 0, "the old process is still dying");

    // ...and a new launch can start while the old one is still being reaped.
    h.supervisor.start(new.launcher());
    new.become_ready();
    h.until(ServiceState::Ready).await;

    // The old process finally goes away. Its task finishes its cleanup now.
    old.release_kill.notify_one();
    until("the old process is reaped", || old.killed() == 1).await;
    settle().await;

    let status = h.supervisor.status();
    assert_eq!(status.state, ServiceState::Ready);
    assert_eq!(status.port, Some(4002));
    assert_eq!(status.pid, Some(new.pid));
    assert_eq!(new.killed(), 0);

    h.supervisor.stop().await;
    assert_eq!(
        new.killed(),
        1,
        "the current stop signal survived the old task"
    );
}

#[tokio::test(start_paused = true)]
async fn replacing_a_process_that_is_still_starting_kills_it_and_ignores_its_timeout() {
    let h = Harness::new();
    let old = Fake::new("old", 4001); // never ready
    let new = Fake::new("new", 4002);

    h.supervisor.start(old.launcher());
    until("the old process is spawned", || old.spawned() == 1).await;
    h.supervisor.start(new.launcher());
    new.become_ready();
    h.until(ServiceState::Ready).await;
    until("the old process is killed", || old.killed() == 1).await;

    tokio::time::sleep(Duration::from_secs(120)).await;
    assert_eq!(h.state(), ServiceState::Ready);
    assert_eq!(h.supervisor.status().port, Some(4002));
    assert!(!h.states().contains(&ServiceState::Error));
}

// --- failures are reported, with a reason ------------------------------------

#[tokio::test(start_paused = true)]
async fn a_spawn_failure_becomes_an_error_with_the_reason() {
    let h = Harness::new();
    let mut a = Fake::new("a", 4001);
    a.spawn_error = Some("fake-helper could not be run: permission denied".to_owned());

    h.supervisor.start(a.launcher());
    h.until(ServiceState::Error).await;

    let status = h.supervisor.status();
    assert_eq!(
        status.message.as_deref(),
        Some("fake-helper could not be run: permission denied")
    );
    assert_eq!((status.port, status.pid), (None, None));
}

#[tokio::test(start_paused = true)]
async fn exiting_during_startup_is_an_error_that_quotes_the_last_output() {
    let h = Harness::new();
    let mut a = Fake::new("a", 4001);
    a.prints = Some("error: failed to load model".to_owned());

    h.supervisor.start(a.launcher());
    until("the process is spawned", || a.spawned() == 1).await;
    a.exit_with("exit code 1");
    h.until(ServiceState::Error).await;

    let message = h.supervisor.status().message.unwrap();
    assert_eq!(
        message,
        "fake-helper exited during startup (exit code 1). Last output: error: failed to load model"
    );
    assert_eq!(a.killed(), 0, "it was already gone");
}

#[tokio::test(start_paused = true)]
async fn never_becoming_ready_times_out_and_kills_the_process() {
    let h = Harness::new();
    let mut a = Fake::new("a", 4001);
    a.timeout = Duration::from_secs(30);

    let before = Instant::now();
    h.supervisor.start(a.launcher());
    while h.state() == ServiceState::Starting {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    assert_eq!(h.state(), ServiceState::Error);
    let waited = before.elapsed();
    assert!(
        (Duration::from_secs(30)..Duration::from_secs(31)).contains(&waited),
        "{waited:?}"
    );
    assert_eq!(a.killed(), 1);
    assert_eq!(
        h.supervisor.status().message.as_deref(),
        Some("fake-helper did not become ready within 30 seconds. It printed nothing.")
    );
}

#[tokio::test(start_paused = true)]
async fn exiting_after_ready_is_an_error_and_start_launches_again() {
    let h = Harness::new();
    let a = Fake::new("a", 4001);
    h.supervisor.start(a.launcher());
    a.become_ready();
    h.until(ServiceState::Ready).await;

    a.exit_with("killed by signal 9");
    h.until(ServiceState::Error).await;
    let status = h.supervisor.status();
    assert!(
        status
            .message
            .as_deref()
            .unwrap()
            .starts_with("fake-helper exited unexpectedly (killed by signal 9)"),
        "{status:?}"
    );
    assert_eq!((status.port, status.pid), (None, None));

    // The same configuration is no longer "already running".
    let again = Fake::new("a", 4003);
    again.become_ready();
    assert_eq!(h.supervisor.start(again.launcher()), StartOutcome::Started);
    h.until(ServiceState::Ready).await;
    assert_eq!(h.supervisor.status().port, Some(4003));
}

#[tokio::test(start_paused = true)]
async fn stop_after_an_error_clears_it() {
    let h = Harness::new();
    let mut a = Fake::new("a", 4001);
    a.spawn_error = Some("nope".to_owned());
    h.supervisor.start(a.launcher());
    h.until(ServiceState::Error).await;

    h.supervisor.stop().await;
    let status = h.supervisor.status();
    assert_eq!(status.state, ServiceState::Stopped);
    assert_eq!(status.message, None);
}

// --- not installed -----------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn marking_not_installed_stops_a_running_process_and_keeps_the_reason() {
    let h = Harness::new();
    let a = Fake::new("a", 4001);
    h.supervisor.start(a.launcher());
    a.become_ready();
    h.until(ServiceState::Ready).await;

    h.supervisor
        .mark_not_installed("kiwix-serve was not found in /data/bin".to_owned())
        .await;

    let status = h.supervisor.status();
    assert_eq!(status.state, ServiceState::NotInstalled);
    assert_eq!(
        status.message.as_deref(),
        Some("kiwix-serve was not found in /data/bin")
    );
    assert_eq!((status.port, status.pid), (None, None));
    assert_eq!(a.killed(), 1);

    // Stop has nothing to stop and must not relabel the state.
    h.supervisor.stop().await;
    assert_eq!(h.state(), ServiceState::NotInstalled);

    // Saying the same thing again announces nothing new.
    let announced = h.history.lock().unwrap().len();
    h.supervisor
        .mark_not_installed("kiwix-serve was not found in /data/bin".to_owned())
        .await;
    assert_eq!(h.history.lock().unwrap().len(), announced);
}

#[tokio::test(start_paused = true)]
async fn start_after_not_installed_works_once_the_file_appears() {
    let h = Harness::new();
    h.supervisor.mark_not_installed("missing".to_owned()).await;
    assert_eq!(h.state(), ServiceState::NotInstalled);

    let a = Fake::new("a", 4001);
    a.become_ready();
    h.supervisor.start(a.launcher());
    h.until(ServiceState::Ready).await;
    assert_eq!(h.supervisor.status().message, None);
}

// --- status bookkeeping ------------------------------------------------------

#[tokio::test(start_paused = true)]
async fn since_is_an_rfc3339_timestamp() {
    use time::format_description::well_known::Rfc3339;
    let h = Harness::new();
    let since = h.supervisor.status().since;
    time::OffsetDateTime::parse(&since, &Rfc3339).expect("since parses as RFC 3339");
}

#[tokio::test(start_paused = true)]
async fn lifecycle_is_written_to_the_log() {
    let h = Harness::new();
    let a = Fake::new("a", 4001);
    h.supervisor.start(a.launcher());
    a.become_ready();
    h.until(ServiceState::Ready).await;
    h.supervisor.stop().await;
    settle().await;

    let texts: Vec<_> = h
        .supervisor
        .logs()
        .since(0)
        .into_iter()
        .map(|line| line.text)
        .collect();
    assert_eq!(
        texts,
        [
            "Starting fake-helper: fake-helper --port 4001",
            "fake-helper is ready.",
            "Stop requested.",
            "fake-helper stopped.",
        ]
    );
}
