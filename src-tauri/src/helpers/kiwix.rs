//! Launching `kiwix-serve`.
//!
//! Checked against kiwix-tools 3.8.2:
//! - ZIM files given as arguments are read by kiwix-serve itself, so its
//!   catalog reports their real metadata. Books listed in a library XML are
//!   trusted as written and would show up with empty titles.
//! - It refuses to start with no ZIM at all, but accepts an empty library
//!   XML, which is how it is run before the first library is added.
//! - `--attachToProcess` makes it exit when the given process is gone.
//! - A ZIM it cannot read makes it exit at startup unless `--skipInvalid`
//!   is given, in which case that file is left out of the catalog.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::supervisor::process::{self, CommandSpec};
use crate::supervisor::{BoxFuture, Launcher, LogBuffer, Process};

pub const EMPTY_LIBRARY_XML: &str =
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<library version=\"20110515\">\n</library>\n";

pub struct KiwixLauncher {
    pub binary: PathBuf,
    pub port: u16,
    /// The archives to serve.
    pub zims: Vec<PathBuf>,
    /// An empty library file, used when `zims` is empty.
    pub empty_library: PathBuf,
    /// Ember's own process id.
    pub parent_pid: u32,
    pub http: reqwest::Client,
}

impl KiwixLauncher {
    fn command(&self) -> CommandSpec {
        let mut args: Vec<OsString> = vec![
            // Loopback only: the archives are never offered to the network.
            "--address".into(),
            "127.0.0.1".into(),
            "--port".into(),
            self.port.to_string().into(),
            "--attachToProcess".into(),
            self.parent_pid.to_string().into(),
            // Without this, one damaged archive stops every archive from
            // being served.
            "--skipInvalid".into(),
        ];
        if self.zims.is_empty() {
            args.push("--library".into());
            args.push(self.empty_library.clone().into());
        } else {
            args.extend(self.zims.iter().map(|zim| zim.clone().into_os_string()));
        }
        CommandSpec {
            program: self.binary.clone(),
            args,
            env: Vec::new(),
        }
    }
}

impl Launcher for KiwixLauncher {
    fn name(&self) -> &str {
        "kiwix-serve"
    }

    fn key(&self) -> String {
        format!("{:?} {:?}", self.binary, self.zims)
    }

    fn port(&self) -> Option<u16> {
        Some(self.port)
    }

    fn startup_timeout(&self) -> Duration {
        Duration::from_secs(30)
    }

    fn describe(&self) -> String {
        self.command().display()
    }

    fn spawn(&self, logs: Arc<LogBuffer>) -> Result<Box<dyn Process>, String> {
        process::spawn(&self.command(), logs)
    }

    fn probe(&self) -> BoxFuture<'_, bool> {
        let url = format!("http://127.0.0.1:{}/catalog/v2/root.xml", self.port);
        Box::pin(super::responds_ok(&self.http, url))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launcher(zims: &[&str]) -> KiwixLauncher {
        KiwixLauncher {
            binary: PathBuf::from("/data/bin/kiwix-serve"),
            port: 43210,
            zims: zims.iter().map(PathBuf::from).collect(),
            empty_library: PathBuf::from("/data/kiwix/empty-library.xml"),
            parent_pid: 777,
            http: reqwest::Client::new(),
        }
    }

    fn args(launcher: &KiwixLauncher) -> Vec<String> {
        launcher
            .command()
            .args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn serves_on_loopback_only_and_watches_the_parent() {
        let args = args(&launcher(&["/z/a.zim"]));
        assert_eq!(
            args[..7],
            [
                "--address",
                "127.0.0.1",
                "--port",
                "43210",
                "--attachToProcess",
                "777",
                "--skipInvalid"
            ]
        );
    }

    #[test]
    fn passes_zim_files_as_arguments_so_metadata_is_read_from_them() {
        let args = args(&launcher(&["/z/a.zim", "/z/b with space.zim"]));
        assert_eq!(args[7..], ["/z/a.zim", "/z/b with space.zim"]);
        assert!(!args.contains(&"--library".to_owned()));
    }

    #[test]
    fn falls_back_to_an_empty_library_when_there_are_no_zims() {
        let args = args(&launcher(&[]));
        assert_eq!(args[7..], ["--library", "/data/kiwix/empty-library.xml"]);
    }

    #[test]
    fn the_key_changes_with_the_archives_but_not_with_the_port() {
        let a = launcher(&["/z/a.zim"]);
        let mut same_but_other_port = launcher(&["/z/a.zim"]);
        same_but_other_port.port = 5;
        assert_eq!(a.key(), same_but_other_port.key());
        assert_ne!(a.key(), launcher(&["/z/a.zim", "/z/b.zim"]).key());
        assert_ne!(a.key(), launcher(&[]).key());
    }
}
