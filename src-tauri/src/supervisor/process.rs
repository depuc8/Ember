//! Running a real operating-system process for the supervisor.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};

use super::{BoxFuture, LogBuffer, LogStream, Process};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// Extra environment variables. Used for secrets, which must not be put
    /// on the command line where other programs can read them.
    pub env: Vec<(String, String)>,
}

impl CommandSpec {
    /// The command line as one string, for the log. Environment variables
    /// are left out: they may hold secrets.
    pub fn display(&self) -> String {
        let mut parts = vec![self.program.display().to_string()];
        parts.extend(self.args.iter().map(|arg| {
            let arg = arg.to_string_lossy();
            if arg.contains(' ') {
                format!("\"{arg}\"")
            } else {
                arg.into_owned()
            }
        }));
        parts.join(" ")
    }
}

/// Start the process with its output captured into `logs`. Must be called
/// from within the Tokio runtime.
pub fn spawn(spec: &CommandSpec, logs: Arc<LogBuffer>) -> Result<Box<dyn Process>, String> {
    let mut command = Command::new(&spec.program);
    command
        .args(&spec.args)
        .envs(spec.env.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // Backstop: if the supervising task is ever dropped, the child goes too.
        .kill_on_drop(true);

    // Don't flash a console window for each helper.
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

    // If Ember itself is killed, the kernel takes the helper down with it
    // instead of leaving an orphan holding a port and the model's memory.
    // The signal is tied to the spawning thread; this runs on a Tokio worker
    // thread, which lives as long as the runtime does.
    #[cfg(target_os = "linux")]
    unsafe {
        command.pre_exec(|| {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let mut child = command
        .spawn()
        .map_err(|e| format!("{} could not be run: {e}", spec.program.display()))?;

    if let Some(stdout) = child.stdout.take() {
        tokio::spawn(forward_lines(stdout, LogStream::Stdout, logs.clone()));
    }
    if let Some(stderr) = child.stderr.take() {
        tokio::spawn(forward_lines(stderr, LogStream::Stderr, logs));
    }

    Ok(Box::new(ChildProcess { child }))
}

async fn forward_lines(reader: impl AsyncRead + Unpin, stream: LogStream, logs: Arc<LogBuffer>) {
    let mut reader = BufReader::new(reader);
    let mut buffer = Vec::new();
    // Read raw bytes: helper output is not guaranteed to be valid UTF-8.
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(_) => logs.push(stream, &String::from_utf8_lossy(&buffer)),
        }
    }
}

struct ChildProcess {
    child: Child,
}

impl Process for ChildProcess {
    fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    fn wait(&mut self) -> BoxFuture<'_, String> {
        Box::pin(async move {
            match self.child.wait().await {
                Ok(status) => describe_exit(status),
                Err(error) => format!("its exit status could not be read: {error}"),
            }
        })
    }

    fn kill(&mut self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            // Sends the kill and waits for the process to be reaped.
            let _ = self.child.kill().await;
        })
    }
}

fn describe_exit(status: ExitStatus) -> String {
    if let Some(code) = status.code() {
        return format!("exit code {code}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return format!("killed by signal {signal}");
        }
    }
    "no exit code".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_quotes_arguments_with_spaces() {
        let spec = CommandSpec {
            program: PathBuf::from("/opt/bin/llama-server"),
            args: vec![
                "-m".into(),
                "/models/my model.gguf".into(),
                "--port".into(),
                "8080".into(),
            ],
            env: vec![("LLAMA_API_KEY".to_owned(), "secret".to_owned())],
        };
        let shown = spec.display();
        assert_eq!(
            shown,
            "/opt/bin/llama-server -m \"/models/my model.gguf\" --port 8080"
        );
        assert!(!shown.contains("secret"), "secrets stay out of the log");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn captures_output_and_reports_the_exit_code() {
        let logs = Arc::new(LogBuffer::new(100));
        let spec = CommandSpec {
            program: PathBuf::from("/bin/sh"),
            args: vec![
                "-c".into(),
                "echo out; echo $EMBER_TEST_VALUE 1>&2; exit 3".into(),
            ],
            env: vec![("EMBER_TEST_VALUE".to_owned(), "err".to_owned())],
        };
        let mut process = spawn(&spec, logs.clone()).expect("sh runs");
        assert!(process.pid().is_some());
        assert_eq!(process.wait().await, "exit code 3");

        // The reader tasks finish shortly after the process closes its pipes.
        for _ in 0..200 {
            if logs.since(0).len() == 2 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let mut lines: Vec<_> = logs
            .since(0)
            .into_iter()
            .map(|l| (l.stream, l.text))
            .collect();
        lines.sort_by(|a, b| a.1.cmp(&b.1));
        assert_eq!(
            lines,
            [
                (LogStream::Stderr, "err".to_owned()),
                (LogStream::Stdout, "out".to_owned()),
            ]
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn kill_ends_a_long_running_process() {
        let logs = Arc::new(LogBuffer::new(100));
        let spec = CommandSpec {
            program: PathBuf::from("/bin/sh"),
            args: vec!["-c".into(), "sleep 600".into()],
            env: Vec::new(),
        };
        let mut process = spawn(&spec, logs).expect("sh runs");
        process.kill().await;
        assert_eq!(process.wait().await, "killed by signal 9");
    }

    #[tokio::test]
    async fn a_missing_program_is_a_readable_error() {
        let logs = Arc::new(LogBuffer::new(100));
        let spec = CommandSpec {
            program: PathBuf::from("/definitely/not/here/kiwix-serve"),
            args: vec![],
            env: Vec::new(),
        };
        let error = spawn(&spec, logs).err().expect("spawn fails");
        assert!(
            error.contains("/definitely/not/here/kiwix-serve"),
            "{error}"
        );
        assert!(error.contains("could not be run"), "{error}");
    }
}
