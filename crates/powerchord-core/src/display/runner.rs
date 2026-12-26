//! Injectable, time-bounded execution of the desktop's display tools.

use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_OUTPUT_BYTES: u64 = 4 * 1024 * 1024;

/// A display tool invocation. Never passed through a shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    pub program: &'static str,
    pub args: Vec<String>,
}

impl CommandSpec {
    pub fn new<S: Into<String>>(
        program: &'static str,
        args: impl IntoIterator<Item = S>,
    ) -> Self {
        Self {
            program,
            args: args.into_iter().map(Into::into).collect(),
        }
    }

    pub fn command_line(&self) -> String {
        let mut line = self.program.to_string();
        for arg in &self.args {
            line.push(' ');
            line.push_str(arg);
        }
        line
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandOutput {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

pub trait CommandRunner {
    fn run(&self, command: &CommandSpec) -> Result<CommandOutput, String>;

    /// Waits between read-back attempts; compositors apply modes asynchronously.
    fn pause(&self, duration: Duration);
}

/// Runs real processes with a timeout.
pub struct SystemRunner {
    timeout: Duration,
}

impl Default for SystemRunner {
    fn default() -> Self {
        Self {
            timeout: COMMAND_TIMEOUT,
        }
    }
}

impl SystemRunner {
    pub fn with_timeout(timeout: Duration) -> Self {
        Self { timeout }
    }
}

fn read_in_background(source: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = source.take(MAX_OUTPUT_BYTES).read_to_end(&mut bytes);
        let _ = tx.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    rx
}

impl CommandRunner for SystemRunner {
    fn run(&self, command: &CommandSpec) -> Result<CommandOutput, String> {
        let program = command.program;
        let mut child = Command::new(program)
            .args(&command.args)
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Own process group, so that a timeout also ends helpers the tool started.
            .process_group(0)
            .spawn()
            .map_err(|err| match err.kind() {
                std::io::ErrorKind::NotFound => format!("{program} bulunamadı"),
                _ => format!("{program} çalıştırılamadı: {err}"),
            })?;
        let stdout = child.stdout.take().map(read_in_background);
        let stderr = child.stderr.take().map(read_in_background);

        let deadline = Instant::now() + self.timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
                result => {
                    // SAFETY: plain syscall. The child is not reaped yet, so its id, which is also
                    // the group id, cannot have been reused.
                    unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
                    let _ = child.wait();
                    return Err(match result {
                        Err(err) => format!("{program} beklenemedi: {err}"),
                        _ => format!("{program} zaman aşımına uğradı"),
                    });
                }
            }
        };
        // A grandchild may still hold the pipes open, so never block on the readers.
        let collect = |rx: Option<mpsc::Receiver<String>>| {
            let left = deadline.saturating_duration_since(Instant::now());
            rx.and_then(|rx| rx.recv_timeout(left.max(Duration::from_millis(50))).ok())
                .ok_or_else(|| format!("{program} çıktısı okunamadı"))
        };
        Ok(CommandOutput {
            success: status.success(),
            stdout: collect(stdout)?,
            stderr: collect(stderr)?,
        })
    }

    fn pause(&self, duration: Duration) {
        thread::sleep(duration);
    }
}
