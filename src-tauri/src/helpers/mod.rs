//! The two helper programs Ember runs: what they need, and starting and
//! stopping them through their supervisors.

pub mod kiwix;
pub mod llama;
pub mod setup;

use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::runtime::Handle;

use crate::db::{keys, Db};
use crate::error::{AppError, AppResult};
use crate::paths::AppPaths;
use crate::settings::Settings;
use crate::supervisor::{Launcher, LogLine, ServiceId, ServiceStatus, Supervisor};
use kiwix::KiwixLauncher;
use llama::LlamaLauncher;
use setup::{SetupItem, SetupItemId, SetupReport};

pub struct Helpers {
    paths: AppPaths,
    db: Arc<Db>,
    /// For talking to the helpers on 127.0.0.1. Never goes through a proxy.
    http: reqwest::Client,
    kiwix: Supervisor,
    llm: Supervisor,
    /// Made up afresh on every run and required by llama-server on every
    /// request, so that only Ember can use the model.
    llm_api_key: String,
    /// The context window llama-server was last launched with.
    llm_context: AtomicU32,
}

/// Where the language model answers, and the key it requires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmEndpoint {
    /// e.g. `http://127.0.0.1:43211`
    pub base_url: String,
    pub api_key: String,
    /// The context window the model was started with, in tokens.
    pub context_size: u32,
}

impl Helpers {
    pub fn new(
        paths: AppPaths,
        db: Arc<Db>,
        runtime: Handle,
        on_status: impl Fn(&ServiceStatus) + Send + Sync + Clone + 'static,
    ) -> AppResult<Self> {
        let http = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|e| AppError::msg(format!("could not create the HTTP client: {e}")))?;
        Ok(Self {
            kiwix: Supervisor::new(
                ServiceId::Kiwix,
                runtime.clone(),
                Box::new(on_status.clone()),
            ),
            llm: Supervisor::new(ServiceId::Llm, runtime, Box::new(on_status)),
            llm_api_key: random_key()?,
            llm_context: AtomicU32::new(Settings::default().context_size),
            paths,
            db,
            http,
        })
    }

    fn supervisor(&self, service: ServiceId) -> &Supervisor {
        match service {
            ServiceId::Kiwix => &self.kiwix,
            ServiceId::Llm => &self.llm,
        }
    }

    pub fn status(&self, service: ServiceId) -> ServiceStatus {
        self.supervisor(service).status()
    }

    /// The client for talking to the helpers on 127.0.0.1.
    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// How to reach the language model, if it is ready to answer.
    pub fn llm_endpoint(&self) -> Option<LlmEndpoint> {
        let status = self.llm.status();
        let port = status
            .port
            .filter(|_| status.state == crate::supervisor::ServiceState::Ready)?;
        Some(LlmEndpoint {
            base_url: format!("http://127.0.0.1:{port}"),
            api_key: self.llm_api_key.clone(),
            context_size: self.llm_context.load(Ordering::Relaxed),
        })
    }

    /// The `.gguf` models in the models folder, sorted by name.
    pub fn model_files(&self) -> Vec<PathBuf> {
        setup::list_models(&self.paths.models_dir())
    }

    /// The model llama-server loads, if one can be found.
    pub fn current_model(&self) -> AppResult<Option<PathBuf>> {
        Ok(self.resolve(SetupItemId::Model)?.ok())
    }

    /// Use one of the models in the models folder.
    pub fn select_model(&self, path: &Path) -> AppResult<()> {
        if !self.model_files().iter().any(|model| model == path) {
            return Err(AppError::msg("That model is not in the models folder."));
        }
        self.set_custom_path(SetupItemId::Model, Some(&path.display().to_string()))
    }

    /// The archives kiwix-serve should be serving: every library that has
    /// not been removed and whose file is still there.
    fn served_zims(&self) -> AppResult<Vec<PathBuf>> {
        Ok(self
            .db
            .all_libraries()?
            .into_iter()
            .filter(|library| !library.ignored)
            .map(|library| PathBuf::from(library.path))
            .filter(|path| path.is_file())
            .collect())
    }

    pub fn statuses(&self) -> Vec<ServiceStatus> {
        vec![self.kiwix.status(), self.llm.status()]
    }

    pub fn logs(&self, service: ServiceId, after: u64) -> Vec<LogLine> {
        self.supervisor(service).logs().since(after)
    }

    // --- what is installed ---------------------------------------------------

    fn custom_path(&self, key: &str) -> AppResult<Option<PathBuf>> {
        Ok(self.db.get_setting(key)?.map(PathBuf::from))
    }

    fn resolve(&self, item: SetupItemId) -> AppResult<Result<PathBuf, String>> {
        let custom = self.custom_path(setting_key(item))?;
        let custom = custom.as_deref();
        Ok(match item {
            SetupItemId::KiwixServe => {
                setup::resolve_binary(custom, &self.paths.bin_dir(), "kiwix-serve")
            }
            SetupItemId::LlamaServer => {
                setup::resolve_binary(custom, &self.paths.bin_dir(), "llama-server")
            }
            SetupItemId::Model => setup::resolve_model(custom, &self.paths.models_dir()),
        })
    }

    fn setup_item(&self, id: SetupItemId) -> AppResult<SetupItem> {
        let (title, purpose, expected_name, expected_dir) = match id {
            SetupItemId::KiwixServe => (
                "kiwix-serve",
                "Serves the offline archives to the viewer and to search.",
                setup::binary_file_name("kiwix-serve"),
                self.paths.bin_dir(),
            ),
            SetupItemId::LlamaServer => (
                "llama-server",
                "Runs the language model. Copy it together with the library files from the same llama.cpp release.",
                setup::binary_file_name("llama-server"),
                self.paths.bin_dir(),
            ),
            SetupItemId::Model => (
                "Gemma model",
                "The language model that answers questions.",
                "any .gguf file".to_owned(),
                self.paths.models_dir(),
            ),
        };
        let resolved = self.resolve(id)?;
        Ok(SetupItem {
            id,
            title: title.to_owned(),
            purpose: purpose.to_owned(),
            ok: resolved.is_ok(),
            path: resolved
                .as_ref()
                .ok()
                .map(|path| path.display().to_string()),
            expected_name,
            expected_dir: expected_dir.display().to_string(),
            custom_path: self.db.get_setting(setting_key(id))?,
            problem: resolved.err(),
        })
    }

    /// Check which of the needed files are present. Reads the disk afresh
    /// every time.
    pub fn setup_report(&self) -> AppResult<SetupReport> {
        let items = vec![
            self.setup_item(SetupItemId::KiwixServe)?,
            self.setup_item(SetupItemId::LlamaServer)?,
            self.setup_item(SetupItemId::Model)?,
        ];
        let ok = |id| {
            items
                .iter()
                .any(|item: &SetupItem| item.id == id && item.ok)
        };
        Ok(SetupReport {
            reader_ready: ok(SetupItemId::KiwixServe),
            chat_ready: ok(SetupItemId::LlamaServer) && ok(SetupItemId::Model),
            reader_only: self.db.get_setting(keys::READER_ONLY)?.as_deref() == Some("1"),
            items,
        })
    }

    /// Remember a user-chosen file for `item`, or forget it with `None`.
    pub fn set_custom_path(&self, item: SetupItemId, path: Option<&str>) -> AppResult<()> {
        match path {
            Some(path) => self.db.set_setting(setting_key(item), path),
            None => self.db.delete_setting(setting_key(item)),
        }
    }

    pub fn set_reader_only(&self, enabled: bool) -> AppResult<()> {
        if enabled {
            self.db.set_setting(keys::READER_ONLY, "1")
        } else {
            self.db.delete_setting(keys::READER_ONLY)
        }
    }

    /// The folder the setup screen tells the user to put `item` in.
    pub fn expected_dir(&self, item: SetupItemId) -> PathBuf {
        match item {
            SetupItemId::KiwixServe | SetupItemId::LlamaServer => self.paths.bin_dir(),
            SetupItemId::Model => self.paths.models_dir(),
        }
    }

    // --- running them --------------------------------------------------------

    /// Work out how to launch `service` right now, or why it cannot be.
    fn launcher(&self, service: ServiceId) -> AppResult<Result<Arc<dyn Launcher>, String>> {
        Ok(match service {
            ServiceId::Kiwix => match self.resolve(SetupItemId::KiwixServe)? {
                Err(problem) => Err(problem),
                Ok(binary) => {
                    let empty_library = self.paths.kiwix_dir().join("empty-library.xml");
                    std::fs::create_dir_all(self.paths.kiwix_dir())?;
                    std::fs::write(&empty_library, kiwix::EMPTY_LIBRARY_XML)?;
                    Ok(Arc::new(KiwixLauncher {
                        binary,
                        port: free_port()?,
                        zims: self.served_zims()?,
                        empty_library,
                        parent_pid: std::process::id(),
                        http: self.http.clone(),
                    }) as Arc<dyn Launcher>)
                }
            },
            ServiceId::Llm => {
                let binary = self.resolve(SetupItemId::LlamaServer)?;
                let model = self.resolve(SetupItemId::Model)?;
                match (binary, model) {
                    (Err(problem), _) | (_, Err(problem)) => Err(problem),
                    (Ok(binary), Ok(model)) => {
                        let context_size = Settings::load(&self.db)?.context_size;
                        self.llm_context.store(context_size, Ordering::Relaxed);
                        Ok(Arc::new(LlamaLauncher {
                            binary,
                            model,
                            port: free_port()?,
                            context_size,
                            api_key: self.llm_api_key.clone(),
                            http: self.http.clone(),
                        }) as Arc<dyn Launcher>)
                    }
                }
            }
        })
    }

    /// Start `service` if its files are present; otherwise mark it as not
    /// installed, with the reason. Starting something already running with
    /// the same files is a no-op.
    pub async fn start(&self, service: ServiceId) -> AppResult<()> {
        match self.launcher(service)? {
            Ok(launcher) => {
                self.supervisor(service).start(launcher);
            }
            Err(problem) => self.supervisor(service).mark_not_installed(problem).await,
        }
        Ok(())
    }

    pub async fn stop(&self, service: ServiceId) {
        self.supervisor(service).stop().await;
    }

    pub async fn restart(&self, service: ServiceId) -> AppResult<()> {
        self.stop(service).await;
        self.start(service).await
    }

    /// Bring both helpers in line with what is on disk, and report it.
    pub async fn sync(&self) -> AppResult<SetupReport> {
        self.start(ServiceId::Kiwix).await?;
        self.start(ServiceId::Llm).await?;
        self.setup_report()
    }

    /// Stop everything. Called when the app exits.
    pub async fn shutdown(&self) {
        tokio::join!(self.kiwix.stop(), self.llm.stop());
    }
}

fn setting_key(item: SetupItemId) -> &'static str {
    match item {
        SetupItemId::KiwixServe => keys::KIWIX_SERVE_PATH,
        SetupItemId::LlamaServer => keys::LLAMA_SERVER_PATH,
        SetupItemId::Model => keys::MODEL_PATH,
    }
}

/// 32 random bytes from the operating system, as hex.
fn random_key() -> AppResult<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|e| AppError::msg(format!("the system could not provide random bytes: {e}")))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Ask the operating system for a port nobody is using on the loopback
/// interface.
fn free_port() -> AppResult<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    Ok(listener.local_addr()?.port())
}

/// One readiness check: does `url` answer with a success status?
async fn responds_ok(http: &reqwest::Client, url: String) -> bool {
    matches!(http.get(url).send().await, Ok(response) if response.status().is_success())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supervisor::ServiceState;
    use std::path::Path;

    fn helpers(data_dir: &Path) -> Helpers {
        let paths = AppPaths::new(data_dir);
        paths.ensure_dirs().unwrap();
        Helpers::new(
            paths,
            Arc::new(Db::open_in_memory()),
            Handle::current(),
            |_status: &ServiceStatus| {},
        )
        .unwrap()
    }

    fn install(path: &Path) {
        std::fs::write(path, b"x").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    fn item(report: &SetupReport, id: SetupItemId) -> &SetupItem {
        report.items.iter().find(|item| item.id == id).unwrap()
    }

    #[tokio::test]
    async fn an_empty_data_folder_reports_every_missing_file_and_where_it_goes() {
        let dir = tempfile::tempdir().unwrap();
        let helpers = helpers(dir.path());
        let report = helpers.setup_report().unwrap();

        assert!(!report.reader_ready && !report.chat_ready && !report.reader_only);
        assert_eq!(report.items.len(), 3);

        let kiwix = item(&report, SetupItemId::KiwixServe);
        assert!(!kiwix.ok);
        assert_eq!(kiwix.path, None);
        assert_eq!(kiwix.expected_name, setup::binary_file_name("kiwix-serve"));
        assert_eq!(
            kiwix.expected_dir,
            dir.path().join("bin").display().to_string()
        );
        assert!(kiwix
            .problem
            .as_deref()
            .unwrap()
            .contains("was not found in"));

        let model = item(&report, SetupItemId::Model);
        assert_eq!(
            model.expected_dir,
            dir.path().join("models").display().to_string()
        );
        assert!(model
            .problem
            .as_deref()
            .unwrap()
            .starts_with("No .gguf model"));
    }

    #[tokio::test]
    async fn the_report_follows_the_disk_without_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let helpers = helpers(dir.path());

        install(
            &dir.path()
                .join("bin")
                .join(setup::binary_file_name("kiwix-serve")),
        );
        let report = helpers.setup_report().unwrap();
        assert!(report.reader_ready && !report.chat_ready);

        install(
            &dir.path()
                .join("bin")
                .join(setup::binary_file_name("llama-server")),
        );
        assert!(
            !helpers.setup_report().unwrap().chat_ready,
            "still no model"
        );

        install(&dir.path().join("models").join("gemma.gguf"));
        let report = helpers.setup_report().unwrap();
        assert!(report.reader_ready && report.chat_ready);
        assert_eq!(
            item(&report, SetupItemId::Model).path,
            Some(
                dir.path()
                    .join("models")
                    .join("gemma.gguf")
                    .display()
                    .to_string()
            )
        );
    }

    #[tokio::test]
    async fn a_custom_path_is_saved_used_and_can_be_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let helpers = helpers(dir.path());
        let elsewhere = dir.path().join("my-model.gguf");
        install(&elsewhere);
        let elsewhere = elsewhere.display().to_string();

        helpers
            .set_custom_path(SetupItemId::Model, Some(&elsewhere))
            .unwrap();
        let report = helpers.setup_report().unwrap();
        let model = item(&report, SetupItemId::Model);
        assert!(model.ok);
        assert_eq!(model.custom_path.as_deref(), Some(elsewhere.as_str()));
        assert_eq!(model.path.as_deref(), Some(elsewhere.as_str()));

        helpers.set_custom_path(SetupItemId::Model, None).unwrap();
        let report = helpers.setup_report().unwrap();
        let model = item(&report, SetupItemId::Model);
        assert!(!model.ok);
        assert_eq!(model.custom_path, None);
    }

    #[tokio::test]
    async fn reader_only_is_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let helpers = helpers(dir.path());
        helpers.set_reader_only(true).unwrap();
        assert!(helpers.setup_report().unwrap().reader_only);
        helpers.set_reader_only(false).unwrap();
        assert!(!helpers.setup_report().unwrap().reader_only);
    }

    #[tokio::test]
    async fn syncing_with_nothing_installed_marks_both_helpers_with_the_reason() {
        let dir = tempfile::tempdir().unwrap();
        let helpers = helpers(dir.path());
        helpers.sync().await.unwrap();

        let statuses = helpers.statuses();
        assert_eq!(statuses.len(), 2);
        for status in &statuses {
            assert_eq!(status.state, ServiceState::NotInstalled, "{status:?}");
            assert_eq!((status.port, status.pid), (None, None));
        }
        assert!(statuses[0]
            .message
            .as_deref()
            .unwrap()
            .contains("kiwix-serve"));
        assert!(statuses[1]
            .message
            .as_deref()
            .unwrap()
            .contains("llama-server"));
    }

    #[tokio::test]
    async fn a_missing_model_alone_is_named_as_the_reason_chat_cannot_start() {
        let dir = tempfile::tempdir().unwrap();
        let helpers = helpers(dir.path());
        install(
            &dir.path()
                .join("bin")
                .join(setup::binary_file_name("llama-server")),
        );
        helpers.start(ServiceId::Llm).await.unwrap();

        let llm = &helpers.statuses()[1];
        assert_eq!(llm.state, ServiceState::NotInstalled);
        assert!(
            llm.message
                .as_deref()
                .unwrap()
                .starts_with("No .gguf model"),
            "{llm:?}"
        );
    }

    #[tokio::test]
    async fn a_model_can_only_be_selected_from_the_models_folder() {
        let dir = tempfile::tempdir().unwrap();
        let helpers = helpers(dir.path());
        let (a, b) = (
            dir.path().join("models/a.gguf"),
            dir.path().join("models/b.gguf"),
        );
        install(&a);
        install(&b);
        assert_eq!(helpers.model_files(), [a.clone(), b.clone()]);
        assert_eq!(
            helpers.current_model().unwrap(),
            Some(a.clone()),
            "the first one by default"
        );

        helpers.select_model(&b).unwrap();
        assert_eq!(helpers.current_model().unwrap(), Some(b));

        let elsewhere = dir.path().join("elsewhere.gguf");
        install(&elsewhere);
        assert!(helpers.select_model(&elsewhere).is_err());
    }

    #[test]
    fn keys_are_long_and_never_repeat() {
        let (a, b) = (random_key().unwrap(), random_key().unwrap());
        assert_eq!(a.len(), 64);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[tokio::test]
    async fn the_model_has_no_endpoint_until_it_is_ready() {
        let dir = tempfile::tempdir().unwrap();
        let helpers = helpers(dir.path());
        assert_eq!(helpers.llm_endpoint(), None);
        helpers.sync().await.unwrap();
        assert_eq!(helpers.llm_endpoint(), None, "not installed is not ready");
    }

    #[test]
    fn free_ports_are_on_loopback_and_usable() {
        let port = free_port().unwrap();
        assert_ne!(port, 0);
        TcpListener::bind((Ipv4Addr::LOCALHOST, port)).expect("the port can be bound");
    }
}
