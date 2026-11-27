//! Transferring one file to disk: resumable, retried, verified.
//!
//! The file is written to a `.part` path. Whatever is already there is kept
//! and the transfer continues after it with an HTTP range request, so a
//! dropped connection, a pause or an app restart costs nothing. Checked
//! against download.kiwix.org and its mirrors, which answer range requests
//! with `206` and publish a checksum next to each file at `<url>.sha256`.

use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use reqwest::header::{CONTENT_RANGE, RANGE};
use reqwest::StatusCode;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use crate::zim;

#[derive(Debug, Clone)]
pub struct Job {
    /// Direct URL of the file.
    pub url: String,
    /// Where the bytes are written until the file is complete and verified.
    pub part_path: PathBuf,
    /// The expected checksum if it is already known from an earlier run.
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct RetryPolicy {
    /// How many failures in a row, without any bytes arriving in between,
    /// before giving up.
    pub max_failures: u32,
    /// Wait before the first retry; doubles each time.
    pub base_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_failures: 5,
            base_delay: Duration::from_secs(2),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Connecting,
    Downloading,
    /// Waiting to try again after a network error.
    Retrying,
    /// Checking the finished file against its checksum.
    Verifying,
}

/// Live numbers for one transfer, readable from another task.
#[derive(Default)]
pub struct Progress {
    downloaded: AtomicU64,
    /// 0 while unknown.
    total: AtomicU64,
    phase: AtomicU8,
    /// Bytes hashed so far while verifying.
    verified: AtomicU64,
    /// The checksum the server published, once fetched.
    sha256: Mutex<Option<String>>,
}

impl Progress {
    pub fn downloaded(&self) -> u64 {
        self.downloaded.load(Ordering::Relaxed)
    }

    pub fn total(&self) -> Option<u64> {
        match self.total.load(Ordering::Relaxed) {
            0 => None,
            total => Some(total),
        }
    }

    #[cfg(test)]
    pub fn verified(&self) -> u64 {
        self.verified.load(Ordering::Relaxed)
    }

    pub fn phase(&self) -> Phase {
        match self.phase.load(Ordering::Relaxed) {
            1 => Phase::Downloading,
            2 => Phase::Retrying,
            3 => Phase::Verifying,
            _ => Phase::Connecting,
        }
    }

    pub fn sha256(&self) -> Option<String> {
        self.sha256
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn set_phase(&self, phase: Phase) {
        let value = match phase {
            Phase::Connecting => 0,
            Phase::Downloading => 1,
            Phase::Retrying => 2,
            Phase::Verifying => 3,
        };
        self.phase.store(value, Ordering::Relaxed);
    }

    fn set_sha256(&self, sha256: Option<String>) {
        *self.sha256.lock().unwrap_or_else(|e| e.into_inner()) = sha256;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The `.part` file is complete, matches its checksum and is a ZIM.
    Done,
    /// Stopped by the cancellation token. The `.part` file is left as it is.
    Cancelled,
    Failed {
        message: String,
        /// Whether the `.part` file was kept so the download can be resumed.
        /// When false it has already been deleted.
        partial_kept: bool,
    },
}

/// One attempt at fetching the rest of the file.
enum Attempt {
    Complete,
    Cancelled,
    /// Worth trying again. `progressed` is true if any bytes arrived.
    Transient {
        message: String,
        progressed: bool,
    },
    /// Trying again will not help.
    Permanent {
        message: String,
        keep_partial: bool,
    },
}

pub async fn run(
    http: &reqwest::Client,
    job: &Job,
    progress: &Progress,
    cancel: &CancellationToken,
    policy: RetryPolicy,
) -> Outcome {
    progress.set_sha256(job.sha256.clone());
    progress
        .downloaded
        .store(file_len(&job.part_path), Ordering::Relaxed);

    let mut failures = 0;
    loop {
        if cancel.is_cancelled() {
            return Outcome::Cancelled;
        }
        progress.set_phase(Phase::Connecting);

        let attempt = match ensure_checksum(http, job, progress, cancel).await {
            Ok(()) => fetch_rest(http, job, progress, cancel).await,
            Err(attempt) => attempt,
        };
        match attempt {
            Attempt::Complete => break,
            Attempt::Cancelled => return Outcome::Cancelled,
            Attempt::Permanent {
                message,
                keep_partial,
            } => {
                if !keep_partial {
                    remove_partial(&job.part_path).await;
                }
                return Outcome::Failed {
                    message,
                    partial_kept: keep_partial,
                };
            }
            Attempt::Transient {
                message,
                progressed,
            } => {
                if progressed {
                    failures = 0;
                }
                failures += 1;
                if failures >= policy.max_failures {
                    return Outcome::Failed {
                        message: format!("{message}. Gave up after {failures} attempts."),
                        partial_kept: true,
                    };
                }
                progress.set_phase(Phase::Retrying);
                let delay = policy.base_delay * 2u32.saturating_pow(failures - 1);
                tokio::select! {
                    _ = cancel.cancelled() => return Outcome::Cancelled,
                    _ = tokio::time::sleep(delay) => {}
                }
            }
        }
    }

    verify(job, progress, cancel).await
}

/// Fetch the published checksum unless it is already known. A server that
/// publishes none (404) is accepted: the file is then only checked for
/// being a ZIM.
async fn ensure_checksum(
    http: &reqwest::Client,
    job: &Job,
    progress: &Progress,
    cancel: &CancellationToken,
) -> Result<(), Attempt> {
    if progress.sha256().is_some() {
        return Ok(());
    }
    let request = http.get(format!("{}.sha256", job.url)).send();
    let response = tokio::select! {
        _ = cancel.cancelled() => return Err(Attempt::Cancelled),
        response = request => response,
    };
    let response = match response {
        Ok(response) => response,
        Err(e) => {
            return Err(Attempt::Transient {
                message: describe_network_error(&e),
                progressed: false,
            })
        }
    };
    let status = response.status();
    if status == StatusCode::NOT_FOUND {
        return Ok(());
    }
    if !status.is_success() {
        return Err(classify_status(status));
    }
    let body = tokio::select! {
        _ = cancel.cancelled() => return Err(Attempt::Cancelled),
        body = response.text() => body,
    };
    match body {
        Ok(body) => {
            progress.set_sha256(parse_sha256(&body));
            Ok(())
        }
        Err(e) => Err(Attempt::Transient {
            message: describe_network_error(&e),
            progressed: false,
        }),
    }
}

/// Request everything after what is already on disk and append it.
async fn fetch_rest(
    http: &reqwest::Client,
    job: &Job,
    progress: &Progress,
    cancel: &CancellationToken,
) -> Attempt {
    let mut offset = file_len(&job.part_path);
    progress.downloaded.store(offset, Ordering::Relaxed);

    let mut request = http.get(&job.url);
    if offset > 0 {
        request = request.header(RANGE, format!("bytes={offset}-"));
    }
    let response = tokio::select! {
        _ = cancel.cancelled() => return Attempt::Cancelled,
        response = request.send() => response,
    };
    let mut response = match response {
        Ok(response) => response,
        Err(e) => {
            return Attempt::Transient {
                message: describe_network_error(&e),
                progressed: false,
            }
        }
    };

    let status = response.status();
    let content_range = response
        .headers()
        .get(CONTENT_RANGE)
        .and_then(|value| value.to_str().ok())
        .and_then(parse_content_range);

    let total = match status {
        StatusCode::PARTIAL_CONTENT => match content_range {
            Some(range) if range.start == Some(offset) => range.total,
            // Not the range we asked for: start over rather than corrupt the file.
            _ => {
                remove_partial(&job.part_path).await;
                return Attempt::Transient {
                    message: "The server sent a different part of the file than requested"
                        .to_owned(),
                    progressed: false,
                };
            }
        },
        StatusCode::OK => {
            // The server ignored the range and is sending the whole file.
            if offset > 0 {
                remove_partial(&job.part_path).await;
                offset = 0;
                progress.downloaded.store(0, Ordering::Relaxed);
            }
            response.content_length()
        }
        StatusCode::RANGE_NOT_SATISFIABLE => {
            // Nothing after `offset`. If that is exactly the end of the
            // file, the transfer had already finished.
            let total = content_range.and_then(|range| range.total);
            if offset > 0 && total == Some(offset) {
                progress.total.store(offset, Ordering::Relaxed);
                return Attempt::Complete;
            }
            remove_partial(&job.part_path).await;
            return Attempt::Transient {
                message: "The partial file did not match the file on the server".to_owned(),
                progressed: false,
            };
        }
        other => return classify_status(other),
    };
    if let Some(total) = total {
        progress.total.store(total, Ordering::Relaxed);
    }

    if let Some(parent) = job.part_path.parent() {
        if let Err(e) = tokio::fs::create_dir_all(parent).await {
            return storage_failure(&job.part_path, &e);
        }
    }
    let file = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&job.part_path)
        .await;
    let mut file = match file {
        Ok(file) => file,
        Err(e) => return storage_failure(&job.part_path, &e),
    };

    progress.set_phase(Phase::Downloading);
    let mut received: u64 = 0;
    loop {
        let chunk = tokio::select! {
            _ = cancel.cancelled() => {
                let _ = file.flush().await;
                return Attempt::Cancelled;
            }
            chunk = response.chunk() => chunk,
        };
        match chunk {
            Ok(Some(bytes)) => {
                if let Err(e) = file.write_all(&bytes).await {
                    return storage_failure(&job.part_path, &e);
                }
                received += bytes.len() as u64;
                progress
                    .downloaded
                    .store(offset + received, Ordering::Relaxed);
            }
            Ok(None) => {
                if let Err(e) = file.flush().await {
                    return storage_failure(&job.part_path, &e);
                }
                return match total {
                    Some(total) if offset + received < total => Attempt::Transient {
                        message: "The connection closed before the file was complete".to_owned(),
                        progressed: received > 0,
                    },
                    _ => Attempt::Complete,
                };
            }
            Err(e) => {
                let _ = file.flush().await;
                return Attempt::Transient {
                    message: describe_network_error(&e),
                    progressed: received > 0,
                };
            }
        }
    }
}

/// Check the finished file against its checksum and make sure it is a ZIM.
async fn verify(job: &Job, progress: &Progress, cancel: &CancellationToken) -> Outcome {
    progress.set_phase(Phase::Verifying);

    if let Some(expected) = progress.sha256() {
        let path = job.part_path.clone();
        let token = cancel.clone();
        // Hashing a large file takes a while and must not block the runtime.
        // `progress` cannot be moved into the blocking task, so the count is
        // read back once it finishes.
        let hashed = tokio::task::spawn_blocking(move || hash_file(&path, &token)).await;
        match hashed {
            Ok(Ok(Some((actual, bytes)))) => {
                progress.verified.store(bytes, Ordering::Relaxed);
                if !actual.eq_ignore_ascii_case(&expected) {
                    return reject(
                        job,
                        "The downloaded file did not match its checksum and was deleted. \
                         Download it again."
                            .to_owned(),
                    )
                    .await;
                }
            }
            Ok(Ok(None)) => return Outcome::Cancelled,
            Ok(Err(e)) => {
                return Outcome::Failed {
                    message: format!("The downloaded file could not be read back: {e}"),
                    partial_kept: true,
                }
            }
            Err(e) => {
                return Outcome::Failed {
                    message: format!("Checking the download failed: {e}"),
                    partial_kept: true,
                }
            }
        }
    }

    match zim::read_header(&job.part_path) {
        Ok(_) => Outcome::Done,
        Err(e) => reject(job, format!("The downloaded file was deleted: {e}")).await,
    }
}

/// Fail in a way that resuming cannot fix: the file is deleted.
async fn reject(job: &Job, message: String) -> Outcome {
    remove_partial(&job.part_path).await;
    Outcome::Failed {
        message,
        partial_kept: false,
    }
}

/// SHA-256 of the file as lower-case hex, with its length. `None` if cancelled.
fn hash_file(path: &Path, cancel: &CancellationToken) -> std::io::Result<Option<(String, u64)>> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    let mut total = 0u64;
    loop {
        if cancel.is_cancelled() {
            return Ok(None);
        }
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => {
                hasher.update(&buffer[..n]);
                total += n as u64;
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    let hex: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok(Some((hex, total)))
}

fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

pub async fn remove_partial(path: &Path) {
    let _ = tokio::fs::remove_file(path).await;
}

fn classify_status(status: StatusCode) -> Attempt {
    let message = format!("The server answered {status}");
    if status.is_server_error()
        || status == StatusCode::REQUEST_TIMEOUT
        || status == StatusCode::TOO_MANY_REQUESTS
    {
        Attempt::Transient {
            message,
            progressed: false,
        }
    } else {
        // The file is gone or access is refused: what was fetched is useless.
        Attempt::Permanent {
            message,
            keep_partial: false,
        }
    }
}

fn storage_failure(path: &Path, error: &std::io::Error) -> Attempt {
    if matches!(
        error.kind(),
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded
    ) {
        Attempt::Permanent {
            message: format!(
                "The disk is full. The partial download was deleted to free space ({}).",
                path.display()
            ),
            keep_partial: false,
        }
    } else {
        Attempt::Permanent {
            message: format!("{} could not be written: {error}", path.display()),
            keep_partial: true,
        }
    }
}

fn describe_network_error(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "The connection timed out".to_owned()
    } else if error.is_connect() {
        "Could not connect to the download server".to_owned()
    } else {
        // reqwest's own text ends with the URL, which is noise here.
        let text = error.to_string();
        let text = text.split(" for url ").next().unwrap_or(&text).trim();
        format!("The download was interrupted ({text})")
    }
}

/// The first 64-hex-digit token of a `.sha256` file (`<hash>  <file name>`).
pub fn parse_sha256(body: &str) -> Option<String> {
    body.split_whitespace()
        .find(|token| token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
}

#[derive(Debug, PartialEq, Eq)]
struct ContentRange {
    start: Option<u64>,
    total: Option<u64>,
}

/// Parse `bytes 100-199/1000`, `bytes 100-199/*` and `bytes */1000`.
fn parse_content_range(value: &str) -> Option<ContentRange> {
    let rest = value.trim().strip_prefix("bytes")?.trim_start();
    let (range, total) = rest.split_once('/')?;
    let total = total.trim().parse().ok();
    let start = match range.trim() {
        "*" => None,
        range => Some(range.split_once('-')?.0.trim().parse().ok()?),
    };
    Some(ContentRange { start, total })
}

#[cfg(test)]
mod tests {
    use super::super::testserver::{Fault, TestServer};
    use super::*;

    fn policy() -> RetryPolicy {
        RetryPolicy {
            max_failures: 3,
            base_delay: Duration::from_millis(5),
        }
    }

    struct Setup {
        _dir: tempfile::TempDir,
        server: TestServer,
        job: Job,
        http: reqwest::Client,
    }

    async fn setup(server: TestServer) -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let job = Job {
            url: server.url("/zim/book.zim"),
            part_path: dir.path().join("book.zim.part"),
            sha256: None,
        };
        Setup {
            _dir: dir,
            server,
            job,
            http: reqwest::Client::builder().no_proxy().build().unwrap(),
        }
    }

    async fn run_job(s: &Setup) -> (Outcome, Progress) {
        let progress = Progress::default();
        let outcome = run(
            &s.http,
            &s.job,
            &progress,
            &CancellationToken::new(),
            policy(),
        )
        .await;
        (outcome, progress)
    }

    #[tokio::test]
    async fn downloads_and_verifies_a_file() {
        let s = setup(TestServer::start(TestServer::zim_content(200_000)).await).await;
        let (outcome, progress) = run_job(&s).await;

        assert_eq!(outcome, Outcome::Done);
        assert_eq!(std::fs::read(&s.job.part_path).unwrap(), s.server.content());
        assert_eq!(progress.downloaded(), 200_000);
        assert_eq!(progress.total(), Some(200_000));
        assert_eq!(progress.verified(), 200_000);
        assert_eq!(progress.sha256(), Some(s.server.sha256()));
        assert_eq!(s.server.file_requests(), ["-"], "one request, no range");
    }

    #[tokio::test]
    async fn resumes_from_where_a_dropped_connection_stopped() {
        let server = TestServer::start(TestServer::zim_content(200_000)).await;
        server.inject(Fault::DropAfter(70_000));
        let s = setup(server).await;
        let (outcome, _) = run_job(&s).await;

        assert_eq!(outcome, Outcome::Done);
        assert_eq!(std::fs::read(&s.job.part_path).unwrap(), s.server.content());
        let requests = s.server.file_requests();
        assert_eq!(requests.len(), 2, "{requests:?}");
        assert_eq!(requests[0], "-");
        assert_eq!(
            requests[1], "bytes=70000-",
            "the retry asks only for the rest"
        );
    }

    #[tokio::test]
    async fn continues_a_partial_file_left_by_an_earlier_run() {
        let s = setup(TestServer::start(TestServer::zim_content(100_000)).await).await;
        std::fs::write(&s.job.part_path, &s.server.content()[..40_000]).unwrap();

        let (outcome, progress) = run_job(&s).await;
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(std::fs::read(&s.job.part_path).unwrap(), s.server.content());
        assert_eq!(s.server.file_requests(), ["bytes=40000-"]);
        assert_eq!(progress.downloaded(), 100_000);
    }

    #[tokio::test]
    async fn starts_over_when_the_server_ignores_the_range() {
        let server = TestServer::start(TestServer::zim_content(100_000)).await;
        server.inject(Fault::IgnoreRange);
        let s = setup(server).await;
        std::fs::write(&s.job.part_path, &s.server.content()[..40_000]).unwrap();

        let (outcome, _) = run_job(&s).await;
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(
            std::fs::read(&s.job.part_path).unwrap(),
            s.server.content(),
            "the whole file once, not appended after the old partial"
        );
    }

    #[tokio::test]
    async fn a_partial_file_that_is_already_complete_is_just_verified() {
        let s = setup(TestServer::start(TestServer::zim_content(50_000)).await).await;
        std::fs::write(&s.job.part_path, s.server.content()).unwrap();

        let (outcome, _) = run_job(&s).await;
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(s.server.file_requests(), ["bytes=50000-"]);
    }

    #[tokio::test]
    async fn a_checksum_mismatch_fails_and_deletes_the_file() {
        let server = TestServer::start(TestServer::zim_content(50_000)).await;
        server.publish_sha256(Some("0".repeat(64)));
        let s = setup(server).await;

        let (outcome, _) = run_job(&s).await;
        let Outcome::Failed {
            message,
            partial_kept,
        } = outcome
        else {
            panic!("expected a failure, got {outcome:?}");
        };
        assert!(message.contains("did not match its checksum"), "{message}");
        assert!(!partial_kept);
        assert!(!s.job.part_path.exists());
    }

    #[tokio::test]
    async fn a_corrupted_partial_file_is_caught_by_the_checksum() {
        let s = setup(TestServer::start(TestServer::zim_content(100_000)).await).await;
        let mut partial = s.server.content()[..40_000].to_vec();
        partial[20_000] ^= 0xff;
        std::fs::write(&s.job.part_path, partial).unwrap();

        let (outcome, _) = run_job(&s).await;
        assert!(
            matches!(
                outcome,
                Outcome::Failed {
                    partial_kept: false,
                    ..
                }
            ),
            "{outcome:?}"
        );
        assert!(!s.job.part_path.exists());
    }

    #[tokio::test]
    async fn a_missing_file_fails_at_once_and_keeps_nothing() {
        let server = TestServer::start(TestServer::zim_content(50_000)).await;
        server.inject(Fault::Status(404));
        let s = setup(server).await;
        std::fs::write(&s.job.part_path, &s.server.content()[..10_000]).unwrap();

        let (outcome, _) = run_job(&s).await;
        assert_eq!(
            outcome,
            Outcome::Failed {
                message: "The server answered 404 Not Found".to_owned(),
                partial_kept: false
            }
        );
        assert!(!s.job.part_path.exists());
        assert_eq!(s.server.file_requests().len(), 1, "a 404 is not retried");
    }

    #[tokio::test]
    async fn repeated_server_errors_give_up_but_keep_the_partial_file() {
        let server = TestServer::start(TestServer::zim_content(50_000)).await;
        for _ in 0..3 {
            server.inject(Fault::Status(503));
        }
        let s = setup(server).await;
        std::fs::write(&s.job.part_path, &s.server.content()[..10_000]).unwrap();

        let (outcome, _) = run_job(&s).await;
        let Outcome::Failed {
            message,
            partial_kept,
        } = outcome
        else {
            panic!("expected a failure, got {outcome:?}");
        };
        assert!(message.contains("503"), "{message}");
        assert!(message.contains("Gave up after 3 attempts"), "{message}");
        assert!(partial_kept);
        assert_eq!(std::fs::metadata(&s.job.part_path).unwrap().len(), 10_000);

        // Running it again picks up from the kept file and finishes.
        let (outcome, _) = run_job(&s).await;
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(std::fs::read(&s.job.part_path).unwrap(), s.server.content());
    }

    #[tokio::test]
    async fn progress_between_failures_resets_the_retry_count() {
        let server = TestServer::start(TestServer::zim_content(100_000)).await;
        // More drops than `max_failures`, but each attempt gets further.
        for cut in [20_000, 20_000, 20_000, 20_000] {
            server.inject(Fault::DropAfter(cut));
        }
        let s = setup(server).await;

        let (outcome, _) = run_job(&s).await;
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(std::fs::read(&s.job.part_path).unwrap(), s.server.content());
        assert_eq!(s.server.file_requests().len(), 5);
    }

    #[tokio::test]
    async fn cancelling_stops_at_once_and_keeps_what_arrived() {
        let server = TestServer::start(TestServer::zim_content(200_000)).await;
        server.inject(Fault::StallAfter(60_000));
        let s = setup(server).await;

        let progress = Progress::default();
        let cancel = CancellationToken::new();
        let stopper = cancel.clone();
        let watcher = async {
            while progress.downloaded() < 60_000 {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            stopper.cancel();
        };
        let (outcome, _) =
            tokio::join!(run(&s.http, &s.job, &progress, &cancel, policy()), watcher);

        assert_eq!(outcome, Outcome::Cancelled);
        assert_eq!(std::fs::metadata(&s.job.part_path).unwrap().len(), 60_000);
        s.server.release();
    }

    #[tokio::test]
    async fn a_server_without_a_published_checksum_is_still_accepted() {
        let server = TestServer::start(TestServer::zim_content(50_000)).await;
        server.publish_sha256(None);
        let s = setup(server).await;

        let (outcome, progress) = run_job(&s).await;
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(progress.sha256(), None);
        assert_eq!(progress.verified(), 0);
    }

    #[tokio::test]
    async fn a_known_checksum_is_not_fetched_again() {
        let server = TestServer::start(TestServer::zim_content(50_000)).await;
        let known = server.sha256();
        server.publish_sha256(Some("f".repeat(64))); // would fail if it were used
        let mut s = setup(server).await;
        s.job.sha256 = Some(known);

        let (outcome, _) = run_job(&s).await;
        assert_eq!(outcome, Outcome::Done);
        assert_eq!(s.server.checksum_requests(), 0);
    }

    #[tokio::test]
    async fn a_download_that_is_not_a_zim_is_deleted() {
        let server = TestServer::start(vec![7u8; 50_000]).await;
        let s = setup(server).await;

        let (outcome, _) = run_job(&s).await;
        let Outcome::Failed {
            message,
            partial_kept,
        } = outcome
        else {
            panic!("expected a failure, got {outcome:?}");
        };
        assert!(message.contains("not a ZIM archive"), "{message}");
        assert!(!partial_kept);
        assert!(!s.job.part_path.exists());
    }

    #[tokio::test]
    async fn an_unreachable_server_is_retried_then_reported() {
        let server = TestServer::start(TestServer::zim_content(1000)).await;
        let mut s = setup(server).await;
        // A port nothing listens on.
        s.job.url = "http://127.0.0.1:9/zim/book.zim".to_owned();

        let (outcome, _) = run_job(&s).await;
        let Outcome::Failed {
            message,
            partial_kept,
        } = outcome
        else {
            panic!("expected a failure, got {outcome:?}");
        };
        assert!(
            message.starts_with("Could not connect to the download server"),
            "{message}"
        );
        assert!(partial_kept);
    }

    #[test]
    fn reads_the_hash_from_a_sha256_file() {
        let real = "994bb097fb0f06311e6c7406d3ef32456364d2b4bb60c58aedf0f37d0a39b7fd";
        assert_eq!(
            parse_sha256(&format!("{real}  wikipedia_ts_all_maxi_2026-07.zim\n")).as_deref(),
            Some(real)
        );
        assert_eq!(parse_sha256(&real.to_uppercase()).as_deref(), Some(real));
        assert_eq!(parse_sha256("<html>404</html>"), None);
        assert_eq!(parse_sha256(""), None);
    }

    #[test]
    fn reads_content_range_headers() {
        assert_eq!(
            parse_content_range("bytes 0-15/14860863"),
            Some(ContentRange {
                start: Some(0),
                total: Some(14_860_863)
            })
        );
        assert_eq!(
            parse_content_range("bytes 100-199/*"),
            Some(ContentRange {
                start: Some(100),
                total: None
            })
        );
        assert_eq!(
            parse_content_range("bytes */1000"),
            Some(ContentRange {
                start: None,
                total: Some(1000)
            })
        );
        assert_eq!(parse_content_range("items 0-1/2"), None);
        assert_eq!(parse_content_range("bytes garbage"), None);
    }

    #[test]
    fn hashes_a_file_like_sha256sum() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("abc");
        std::fs::write(&path, b"abc").unwrap();
        let (hash, len) = hash_file(&path, &CancellationToken::new())
            .unwrap()
            .unwrap();
        assert_eq!(
            hash,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(len, 3);
    }
}
