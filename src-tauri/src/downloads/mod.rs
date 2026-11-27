//! Downloads from the catalog: starting, pausing, resuming and cancelling
//! them, and turning a finished one into a library.
//!
//! The same rule as the process supervisor keeps this race-free. Each
//! running transfer has a generation number. Its task may record its result
//! only if it is still the registered transfer for that download; `pause`
//! and `cancel` unregister it first, wait for it to stop, and then record
//! the new state themselves. A stale task can therefore never overwrite the
//! state of a download that has since been paused, cancelled or restarted.

pub mod engine;
#[cfg(test)]
mod testserver;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::db::{Db, DownloadRow, DownloadState, LibrarySource, NewDownload};
use crate::error::{AppError, AppResult};
use crate::libraries::Libraries;
use engine::{Job, Outcome, Phase, Progress, RetryPolicy};

/// How often progress is announced while a transfer runs.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(500);
/// How long pause and cancel wait for a transfer to stop.
const STOP_WAIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadStatus {
    Connecting,
    Downloading,
    /// Waiting to try again after a network error.
    Retrying,
    /// Checking the finished file against its checksum.
    Verifying,
    Paused,
    Failed,
}

/// One unfinished download as shown in the UI.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DownloadInfo {
    /// The UUID of the book in the catalog.
    pub id: String,
    pub title: String,
    pub file_name: String,
    pub dest_dir: String,
    pub status: DownloadStatus,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    /// Only while bytes are arriving.
    pub bytes_per_second: Option<u64>,
    /// Why it failed, when it has.
    pub error: Option<String>,
}

/// What is needed to start a download.
#[derive(Debug, Clone)]
pub struct DownloadRequest {
    pub id: String,
    pub title: String,
    /// Direct URL of the `.zim` file.
    pub url: String,
    pub file_name: String,
    pub size_bytes: Option<u64>,
}

struct Active {
    generation: u64,
    cancel: CancellationToken,
    progress: Arc<Progress>,
    task: JoinHandle<()>,
}

struct Inner {
    db: Arc<Db>,
    libraries: Arc<Libraries>,
    http: reqwest::Client,
    runtime: Handle,
    policy: RetryPolicy,
    active: Mutex<HashMap<String, Active>>,
    generation: AtomicU64,
    /// Called with live numbers while a transfer runs.
    on_progress: Box<dyn Fn(&DownloadInfo) + Send + Sync>,
    /// Called when a download is added, removed or changes state.
    on_change: Box<dyn Fn() + Send + Sync>,
}

#[derive(Clone)]
pub struct Downloads {
    inner: Arc<Inner>,
}

impl Downloads {
    pub fn new(
        db: Arc<Db>,
        libraries: Arc<Libraries>,
        http: reqwest::Client,
        runtime: Handle,
        policy: RetryPolicy,
        on_progress: impl Fn(&DownloadInfo) + Send + Sync + 'static,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> AppResult<Self> {
        // Anything still marked as running was cut off when the app closed.
        db.pause_interrupted_downloads()?;
        Ok(Self {
            inner: Arc::new(Inner {
                db,
                libraries,
                http,
                runtime,
                policy,
                active: Mutex::new(HashMap::new()),
                generation: AtomicU64::new(0),
                on_progress: Box::new(on_progress),
                on_change: Box::new(on_change),
            }),
        })
    }

    fn active(&self) -> MutexGuard<'_, HashMap<String, Active>> {
        self.inner.active.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Unfinished downloads, oldest first.
    pub fn list(&self) -> AppResult<Vec<DownloadInfo>> {
        let rows = self.inner.db.downloads()?;
        let active = self.active();
        Ok(rows
            .iter()
            .map(|row| match active.get(&row.id) {
                Some(running) => live_info(row, &running.progress, None),
                None => stored_info(row),
            })
            .collect())
    }

    /// Begin downloading a book into the current download folder.
    pub fn start(&self, request: &DownloadRequest) -> AppResult<()> {
        let db = &self.inner.db;
        if db.download(&request.id)?.is_some() {
            return Err(AppError::msg("That archive is already being downloaded."));
        }
        if let Some(known) = db.library(&request.id)? {
            if !known.ignored && Path::new(&known.path).is_file() {
                return Err(AppError::msg("That archive is already in your library."));
            }
        }

        let dest_dir = self.inner.libraries.download_dir()?;
        let target = dest_dir.join(&request.file_name);
        if target.exists() {
            return Err(AppError::msg(format!(
                "A file named {} already exists in {}",
                request.file_name,
                dest_dir.display()
            )));
        }
        // Find out now, not after a long download, that it could not be listed.
        self.inner
            .libraries
            .check_name_is_free(&target, &request.id)?;
        std::fs::create_dir_all(&dest_dir)?;

        db.insert_download(&NewDownload {
            id: &request.id,
            url: &request.url,
            file_name: &request.file_name,
            dest_dir: &dest_dir.display().to_string(),
            title: &request.title,
            total_bytes: request.size_bytes,
        })?;
        self.resume(&request.id)
    }

    /// Start or continue the transfer of a download that is not running.
    pub fn resume(&self, id: &str) -> AppResult<()> {
        let row = self
            .inner
            .db
            .download(id)?
            .ok_or_else(|| AppError::msg("That download no longer exists."))?;

        {
            let mut active = self.active();
            if active.contains_key(id) {
                return Ok(());
            }
            self.inner
                .db
                .set_download_state(id, DownloadState::Downloading, None)?;

            let generation = self.inner.generation.fetch_add(1, Ordering::SeqCst) + 1;
            let cancel = CancellationToken::new();
            let progress = Arc::new(Progress::default());
            let this = self.clone();
            let (token, numbers) = (cancel.clone(), progress.clone());
            // Spawned with the lock held, so the task cannot report its
            // result before it has been registered.
            let task = self.inner.runtime.spawn(async move {
                let outcome = this.transfer(&row, &numbers, &token).await;
                this.finish(&row.id, generation, &numbers, outcome).await;
            });
            active.insert(
                id.to_owned(),
                Active {
                    generation,
                    cancel,
                    progress,
                    task,
                },
            );
        }
        (self.inner.on_change)();
        Ok(())
    }

    /// Stop the transfer and keep the partial file for later.
    pub async fn pause(&self, id: &str) -> AppResult<()> {
        let Some(running) = self.active().remove(id) else {
            return Ok(());
        };
        running.cancel.cancel();
        let _ = tokio::time::timeout(STOP_WAIT, running.task).await;

        self.remember_facts(id, &running.progress);
        self.inner
            .db
            .set_download_state(id, DownloadState::Paused, None)?;
        (self.inner.on_change)();
        Ok(())
    }

    /// Stop the transfer, delete the partial file and forget the download.
    pub async fn cancel(&self, id: &str) -> AppResult<()> {
        let running = self.active().remove(id);
        if let Some(running) = running {
            running.cancel.cancel();
            let _ = tokio::time::timeout(STOP_WAIT, running.task).await;
        }
        if let Some(row) = self.inner.db.download(id)? {
            engine::remove_partial(&part_path(&row)).await;
            self.inner.db.delete_download(id)?;
        }
        (self.inner.on_change)();
        Ok(())
    }

    /// Stop every transfer, keeping partial files. Called when the app exits;
    /// the downloads show up as paused next time.
    pub async fn shutdown(&self) {
        let running: Vec<(String, Active)> = self.active().drain().collect();
        for (_, active) in &running {
            active.cancel.cancel();
        }
        for (id, active) in running {
            let _ = tokio::time::timeout(STOP_WAIT, active.task).await;
            self.remember_facts(&id, &active.progress);
        }
    }

    // --- one transfer --------------------------------------------------------

    /// Run the transfer, announcing progress at intervals.
    async fn transfer(
        &self,
        row: &DownloadRow,
        progress: &Progress,
        cancel: &CancellationToken,
    ) -> Outcome {
        let job = Job {
            url: row.url.clone(),
            part_path: part_path(row),
            sha256: row.sha256.clone(),
        };
        let run = engine::run(&self.inner.http, &job, progress, cancel, self.inner.policy);
        tokio::pin!(run);

        let mut ticker = tokio::time::interval(PROGRESS_INTERVAL);
        let mut speed = SpeedMeter::default();
        loop {
            tokio::select! {
                outcome = &mut run => return outcome,
                _ = ticker.tick() => {
                    let rate = speed.sample(progress.downloaded());
                    (self.inner.on_progress)(&live_info(row, progress, rate));
                }
            }
        }
    }

    /// Record how a transfer ended, unless it has been superseded.
    async fn finish(&self, id: &str, generation: u64, progress: &Progress, outcome: Outcome) {
        {
            let mut active = self.active();
            match active.get(id) {
                Some(running) if running.generation == generation => {
                    active.remove(id);
                }
                // Paused, cancelled or restarted in the meantime: whoever
                // did that records the state.
                _ => return,
            }
        }
        self.remember_facts(id, progress);

        let db = &self.inner.db;
        let recorded = match outcome {
            Outcome::Done => match self.complete(id).await {
                Ok(()) => Ok(()),
                Err(error) => {
                    db.set_download_state(id, DownloadState::Failed, Some(&error.to_string()))
                }
            },
            Outcome::Cancelled => db.set_download_state(id, DownloadState::Paused, None),
            Outcome::Failed { message, .. } => {
                db.set_download_state(id, DownloadState::Failed, Some(&message))
            }
        };
        if let Err(error) = recorded {
            eprintln!("ember: could not record the result of download {id}: {error}");
        }
        (self.inner.on_change)();
    }

    /// Give the verified file its real name and add it to the library.
    async fn complete(&self, id: &str) -> AppResult<()> {
        let row = self
            .inner
            .db
            .download(id)?
            .ok_or_else(|| AppError::msg("That download no longer exists."))?;
        let target = Path::new(&row.dest_dir).join(&row.file_name);
        if target.exists() {
            return Err(AppError::msg(format!(
                "A file named {} appeared in {} during the download.",
                row.file_name, row.dest_dir
            )));
        }
        tokio::fs::rename(part_path(&row), &target).await?;
        self.inner
            .libraries
            .add_file(&target, LibrarySource::Download)
            .await?;
        self.inner.db.delete_download(id)
    }

    /// Store the size and checksum learned from the server, so a later
    /// resume does not have to ask again.
    fn remember_facts(&self, id: &str, progress: &Progress) {
        let _ =
            self.inner
                .db
                .set_download_facts(id, progress.total(), progress.sha256().as_deref());
    }
}

/// Where the bytes go until the download is complete.
fn part_path(row: &DownloadRow) -> PathBuf {
    Path::new(&row.dest_dir).join(format!("{}.part", row.file_name))
}

fn live_info(row: &DownloadRow, progress: &Progress, rate: Option<u64>) -> DownloadInfo {
    let status = match progress.phase() {
        Phase::Connecting => DownloadStatus::Connecting,
        Phase::Downloading => DownloadStatus::Downloading,
        Phase::Retrying => DownloadStatus::Retrying,
        Phase::Verifying => DownloadStatus::Verifying,
    };
    DownloadInfo {
        id: row.id.clone(),
        title: row.title.clone(),
        file_name: row.file_name.clone(),
        dest_dir: row.dest_dir.clone(),
        status,
        downloaded_bytes: progress.downloaded(),
        total_bytes: progress.total().or(row.total_bytes),
        bytes_per_second: rate.filter(|_| status == DownloadStatus::Downloading),
        error: None,
    }
}

fn stored_info(row: &DownloadRow) -> DownloadInfo {
    DownloadInfo {
        id: row.id.clone(),
        title: row.title.clone(),
        file_name: row.file_name.clone(),
        dest_dir: row.dest_dir.clone(),
        status: match row.state {
            DownloadState::Failed => DownloadStatus::Failed,
            // A row still marked as downloading with no transfer behind it
            // is one that is about to be paused.
            DownloadState::Paused | DownloadState::Downloading => DownloadStatus::Paused,
        },
        downloaded_bytes: std::fs::metadata(part_path(row))
            .map(|meta| meta.len())
            .unwrap_or(0),
        total_bytes: row.total_bytes,
        bytes_per_second: None,
        error: row.error.clone(),
    }
}

/// Smoothed transfer rate from successive byte counts.
#[derive(Default)]
struct SpeedMeter {
    last: Option<(Instant, u64)>,
    smoothed: Option<f64>,
}

impl SpeedMeter {
    fn sample(&mut self, downloaded: u64) -> Option<u64> {
        let now = Instant::now();
        if let Some((then, before)) = self.last {
            let seconds = now.duration_since(then).as_secs_f64();
            if seconds > 0.0 {
                let rate = downloaded.saturating_sub(before) as f64 / seconds;
                self.smoothed = Some(match self.smoothed {
                    Some(previous) => previous * 0.7 + rate * 0.3,
                    None => rate,
                });
            }
        }
        self.last = Some((now, downloaded));
        self.smoothed.map(|rate| rate.round() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::testserver::{Fault, TestServer};
    use super::*;
    use crate::helpers::Helpers;
    use crate::paths::AppPaths;
    use crate::supervisor::ServiceStatus;

    struct Fixture {
        dir: tempfile::TempDir,
        server: TestServer,
        db: Arc<Db>,
        libraries: Arc<Libraries>,
        downloads: Downloads,
        progress: Arc<Mutex<Vec<DownloadInfo>>>,
    }

    impl Fixture {
        async fn new(content_len: usize) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let paths = AppPaths::new(dir.path().join("data"));
            paths.ensure_dirs().unwrap();
            let db = Arc::new(Db::open_in_memory());
            let helpers = Arc::new(
                Helpers::new(
                    paths.clone(),
                    db.clone(),
                    Handle::current(),
                    |_: &ServiceStatus| {},
                )
                .unwrap(),
            );
            let libraries = Arc::new(Libraries::new(db.clone(), helpers, paths, || {}));
            let progress = Arc::new(Mutex::new(Vec::new()));
            let sink = progress.clone();
            let downloads = Downloads::new(
                db.clone(),
                libraries.clone(),
                reqwest::Client::builder().no_proxy().build().unwrap(),
                Handle::current(),
                RetryPolicy {
                    max_failures: 2,
                    base_delay: Duration::from_millis(5),
                },
                move |info: &DownloadInfo| sink.lock().unwrap().push(info.clone()),
                || {},
            )
            .unwrap();
            Self {
                server: TestServer::start(TestServer::zim_content(content_len)).await,
                dir,
                db,
                libraries,
                downloads,
                progress,
            }
        }

        fn request(&self) -> DownloadRequest {
            DownloadRequest {
                id: "book-1".to_owned(),
                title: "A Book".to_owned(),
                url: self.server.url("/zim/book.zim"),
                file_name: "book.zim".to_owned(),
                size_bytes: Some(self.server.content().len() as u64),
            }
        }

        fn folder(&self) -> PathBuf {
            self.dir.path().join("data").join("libraries")
        }

        fn part(&self) -> PathBuf {
            self.folder().join("book.zim.part")
        }

        fn status(&self) -> Option<DownloadStatus> {
            let list = self.downloads.list().unwrap();
            list.first().map(|info| info.status)
        }

        async fn until(&self, what: &str, condition: impl Fn() -> bool) {
            for _ in 0..1000 {
                if condition() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            panic!(
                "timed out waiting until {what}; downloads: {:?}",
                self.downloads.list()
            );
        }

        async fn until_gone(&self) {
            self.until("the download is finished", || {
                self.downloads.list().unwrap().is_empty()
            })
            .await;
        }
    }

    #[tokio::test]
    async fn a_finished_download_becomes_a_library() {
        let f = Fixture::new(150_000).await;
        f.downloads.start(&f.request()).unwrap();
        f.until_gone().await;

        let target = f.folder().join("book.zim");
        assert_eq!(std::fs::read(&target).unwrap(), f.server.content());
        assert!(!f.part().exists(), "the partial file was renamed");

        let listed = f.libraries.list().unwrap().libraries;
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].path, target.display().to_string());
        assert_eq!(listed[0].source, LibrarySource::Download);
        assert!(listed[0].managed);
        assert!(f.db.downloads().unwrap().is_empty());
    }

    #[tokio::test]
    async fn pausing_keeps_the_partial_file_and_resuming_finishes_it() {
        let f = Fixture::new(150_000).await;
        f.server.inject(Fault::StallAfter(50_000));
        f.downloads.start(&f.request()).unwrap();
        f.until("50 kB have arrived", || {
            std::fs::metadata(f.part()).map(|m| m.len()).unwrap_or(0) == 50_000
        })
        .await;

        f.downloads.pause("book-1").await.unwrap();
        f.downloads.pause("book-1").await.unwrap(); // pausing twice is harmless
        let info = &f.downloads.list().unwrap()[0];
        assert_eq!(info.status, DownloadStatus::Paused);
        assert_eq!(info.downloaded_bytes, 50_000);
        assert_eq!(info.total_bytes, Some(150_000));
        assert_eq!(info.error, None);
        // The checksum learned before the pause is kept for the resume.
        assert_eq!(
            f.db.download("book-1").unwrap().unwrap().sha256,
            Some(f.server.sha256())
        );

        f.server.release();
        f.downloads.resume("book-1").unwrap();
        f.downloads.resume("book-1").unwrap(); // resuming twice starts one transfer
        f.until_gone().await;

        assert_eq!(
            std::fs::read(f.folder().join("book.zim")).unwrap(),
            f.server.content()
        );
        let requests = f.server.file_requests();
        assert_eq!(
            requests,
            ["-", "bytes=50000-"],
            "one resume, from the right offset"
        );
        assert_eq!(f.server.checksum_requests(), 1);
    }

    #[tokio::test]
    async fn cancelling_deletes_the_partial_file_and_forgets_the_download() {
        let f = Fixture::new(150_000).await;
        f.server.inject(Fault::StallAfter(50_000));
        f.downloads.start(&f.request()).unwrap();
        f.until("50 kB have arrived", || {
            std::fs::metadata(f.part()).map(|m| m.len()).unwrap_or(0) == 50_000
        })
        .await;

        f.downloads.cancel("book-1").await.unwrap();
        assert!(!f.part().exists());
        assert!(f.downloads.list().unwrap().is_empty());
        assert!(f.libraries.list().unwrap().libraries.is_empty());

        // Cancelling something that is gone is harmless, and it can be started again.
        f.downloads.cancel("book-1").await.unwrap();
        f.server.release();
        f.downloads.start(&f.request()).unwrap();
        f.until_gone().await;
        assert_eq!(f.libraries.list().unwrap().libraries.len(), 1);
    }

    #[tokio::test]
    async fn a_paused_download_can_be_cancelled() {
        let f = Fixture::new(150_000).await;
        f.server.inject(Fault::StallAfter(50_000));
        f.downloads.start(&f.request()).unwrap();
        f.until("50 kB have arrived", || {
            std::fs::metadata(f.part()).map(|m| m.len()).unwrap_or(0) == 50_000
        })
        .await;
        f.downloads.pause("book-1").await.unwrap();
        assert!(f.part().exists());

        f.downloads.cancel("book-1").await.unwrap();
        assert!(!f.part().exists());
        assert!(f.downloads.list().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_failed_download_says_why_and_can_be_resumed() {
        let f = Fixture::new(150_000).await;
        f.server.inject(Fault::DropAfter(40_000));
        f.server.inject(Fault::Status(503));
        f.server.inject(Fault::Status(503));
        f.downloads.start(&f.request()).unwrap();
        f.until("the download fails", || {
            f.status() == Some(DownloadStatus::Failed)
        })
        .await;

        let info = &f.downloads.list().unwrap()[0];
        assert!(info.error.as_deref().unwrap().contains("503"), "{info:?}");
        assert_eq!(info.downloaded_bytes, 40_000, "the partial file is kept");

        f.downloads.resume("book-1").unwrap();
        f.until_gone().await;
        assert_eq!(
            std::fs::read(f.folder().join("book.zim")).unwrap(),
            f.server.content()
        );
    }

    #[tokio::test]
    async fn a_checksum_mismatch_fails_with_nothing_left_on_disk() {
        let f = Fixture::new(60_000).await;
        f.server.publish_sha256(Some("0".repeat(64)));
        f.downloads.start(&f.request()).unwrap();
        f.until("the download fails", || {
            f.status() == Some(DownloadStatus::Failed)
        })
        .await;

        let info = &f.downloads.list().unwrap()[0];
        assert!(
            info.error.as_deref().unwrap().contains("checksum"),
            "{info:?}"
        );
        assert_eq!(info.downloaded_bytes, 0);
        assert!(!f.part().exists());
        assert!(!f.folder().join("book.zim").exists());
        assert!(f.libraries.list().unwrap().libraries.is_empty());
    }

    #[tokio::test]
    async fn refuses_duplicates_and_name_clashes_before_downloading_anything() {
        let f = Fixture::new(60_000).await;
        f.server.inject(Fault::StallAfter(10_000));
        f.downloads.start(&f.request()).unwrap();
        let again = f.downloads.start(&f.request()).unwrap_err();
        assert_eq!(
            again.to_string(),
            "That archive is already being downloaded."
        );
        f.downloads.cancel("book-1").await.unwrap();
        f.server.release();

        // A file with that name is already in the folder.
        std::fs::write(f.folder().join("book.zim"), b"something else").unwrap();
        let clash = f.downloads.start(&f.request()).unwrap_err();
        assert!(clash.to_string().contains("already exists"), "{clash}");
        assert!(f.downloads.list().unwrap().is_empty());
        assert!(
            f.server.file_requests().len() <= 1,
            "nothing was requested for the refused ones"
        );
    }

    #[tokio::test]
    async fn refuses_a_book_that_is_already_in_the_library() {
        let f = Fixture::new(60_000).await;
        f.downloads.start(&f.request()).unwrap();
        f.until_gone().await;

        // The library row's id is the ZIM's own UUID; a catalog entry
        // carries the same one.
        let mut request = f.request();
        request.id = f.libraries.list().unwrap().libraries[0].id.clone();
        let error = f.downloads.start(&request).unwrap_err();
        assert_eq!(
            error.to_string(),
            "That archive is already in your library."
        );
    }

    #[tokio::test]
    async fn downloads_interrupted_by_an_app_exit_come_back_paused() {
        let f = Fixture::new(150_000).await;
        f.server.inject(Fault::StallAfter(50_000));
        f.downloads.start(&f.request()).unwrap();
        f.until("50 kB have arrived", || {
            std::fs::metadata(f.part()).map(|m| m.len()).unwrap_or(0) == 50_000
        })
        .await;

        // The app exits: transfers stop, partial files stay.
        f.downloads.shutdown().await;
        assert_eq!(std::fs::metadata(f.part()).unwrap().len(), 50_000);
        // What was learned from the server is kept for the resume.
        assert_eq!(
            f.db.download("book-1").unwrap().unwrap().sha256,
            Some(f.server.sha256())
        );

        // The next launch creates a new manager over the same database.
        let next = Downloads::new(
            f.db.clone(),
            f.libraries.clone(),
            reqwest::Client::builder().no_proxy().build().unwrap(),
            Handle::current(),
            RetryPolicy::default(),
            |_: &DownloadInfo| {},
            || {},
        )
        .unwrap();
        let info = &next.list().unwrap()[0];
        assert_eq!(info.status, DownloadStatus::Paused);
        assert_eq!(info.downloaded_bytes, 50_000);

        f.server.release();
        next.resume("book-1").unwrap();
        for _ in 0..1000 {
            if next.list().unwrap().is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(
            std::fs::read(f.folder().join("book.zim")).unwrap(),
            f.server.content()
        );
    }

    #[tokio::test]
    async fn progress_is_announced_while_the_transfer_runs() {
        let f = Fixture::new(150_000).await;
        f.server.inject(Fault::StallAfter(50_000));
        f.downloads.start(&f.request()).unwrap();
        f.until("progress at 50 kB is announced", || {
            f.progress
                .lock()
                .unwrap()
                .iter()
                .any(|info| info.downloaded_bytes == 50_000)
        })
        .await;

        let seen = f.progress.lock().unwrap().clone();
        let at_stall = seen
            .iter()
            .rev()
            .find(|info| info.downloaded_bytes == 50_000)
            .unwrap();
        assert_eq!(at_stall.status, DownloadStatus::Downloading);
        assert_eq!(at_stall.total_bytes, Some(150_000));
        assert_eq!(at_stall.id, "book-1");
        f.downloads.cancel("book-1").await.unwrap();
    }

    #[test]
    fn the_speed_meter_needs_two_samples_and_then_smooths() {
        let mut meter = SpeedMeter::default();
        assert_eq!(meter.sample(0), None);
        std::thread::sleep(Duration::from_millis(20));
        let rate = meter.sample(20_000).expect("a rate after two samples");
        assert!(rate > 100_000 && rate < 2_000_000, "{rate} B/s");
    }
}
