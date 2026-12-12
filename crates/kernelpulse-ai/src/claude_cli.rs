//! Owned by T09.
//!
//! Claude Code CLI provider.
//!
//! Runs `claude -p` as a child process: the dossier goes to its standard input (never on the
//! command line), every tool and MCP server is disabled, it runs from an empty scratch directory
//! so no project `CLAUDE.md` is picked up, and on timeout the whole process tree is killed.
//! No shell is involved (a Windows `.cmd` shim is started through `cmd /C` with fixed arguments
//! only: the system prompt is handed over as a file in the scratch directory, never as text on
//! the command line, so no `cmd` metacharacter or length limit can come into play).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use kernelpulse_core::platform::child_kill;

use crate::provider::{AiError, AiProvider, AiReport};

/// Largest output accepted from the CLI (bytes).
const MAX_OUTPUT: u64 = 4 * 1024 * 1024;
/// Longest stderr excerpt put in an error message (characters).
const MAX_ERR_CHARS: usize = 500;
/// How long to wait for the output pipes after the process exited (a leaked descendant could
/// hold them open).
const PIPE_GRACE: Duration = Duration::from_secs(2);

/// Name of the system prompt file inside the scratch directory.
const SYSTEM_FILE: &str = "system.txt";

pub struct ClaudeCliProvider {
    bin: PathBuf,
    timeout: Duration,
}

impl ClaudeCliProvider {
    /// Looks for the CLI in `PATH` (`claude.exe` then `claude.cmd` on Windows).
    pub fn detect() -> Option<PathBuf> {
        let names: &[&str] = if cfg!(windows) {
            &["claude.exe", "claude.cmd"]
        } else {
            &["claude"]
        };
        let path = std::env::var_os("PATH")?;
        for name in names {
            for dir in std::env::split_paths(&path) {
                let candidate = dir.join(name);
                if is_executable_file(&candidate) {
                    return Some(candidate);
                }
            }
        }
        None
    }

    pub fn new(bin: PathBuf, timeout: Duration) -> Self {
        Self { bin, timeout }
    }

    /// Builds the command (no shell). Exposed so tests can check how the CLI is invoked.
    pub fn build_command(&self, args: &[&str]) -> Command {
        let is_cmd_shim = self
            .bin
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
        let mut cmd = if cfg!(windows) && is_cmd_shim {
            // A `.cmd` shim can only run through `cmd`; the arguments below are fixed.
            let mut c = Command::new("cmd");
            c.arg("/C").arg(&self.bin);
            c
        } else {
            Command::new(&self.bin)
        };
        cmd.args(args);
        cmd
    }

    /// Runs the CLI in `dir` with `input` on stdin and returns its standard output.
    fn run(&self, args: &[&str], input: &str, dir: &Path) -> Result<String> {
        let mut cmd = self.build_command(args);
        cmd.current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        child_kill::configure(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                anyhow::Error::from(AiError::NotInstalled)
            } else {
                anyhow::Error::from(AiError::CliFailed(format!("cannot start: {}", e.kind())))
            }
        })?;
        let guard = child_kill::attach(&child);

        let stdin = child.stdin.take();
        let input = input.to_owned();
        std::thread::spawn(move || {
            if let Some(mut stdin) = stdin {
                // The CLI may exit without reading everything: ignore a broken pipe.
                let _ = stdin.write_all(input.as_bytes());
            }
        });
        let out_rx = read_in_thread(child.stdout.take());
        let err_rx = read_in_thread(child.stderr.take());

        let deadline = Instant::now() + self.timeout;
        // `try_wait_and_kill` also stops the helpers the CLI left behind once it has exited, as
        // dropping the Job Object does on Windows.
        let status = loop {
            match guard.try_wait_and_kill(&mut child) {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() >= deadline => {
                    guard.kill();
                    let _ = child.kill();
                    let _ = child.wait();
                    guard.mark_reaped();
                    return Err(AiError::Timeout.into());
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Err(e) => {
                    guard.kill();
                    let _ = child.kill();
                    let _ = child.wait();
                    guard.mark_reaped();
                    return Err(anyhow::Error::from(e).context("waiting for the CLI"));
                }
            }
        };
        let stdout = out_rx.recv_timeout(PIPE_GRACE).unwrap_or_default();
        let stderr = err_rx.recv_timeout(PIPE_GRACE).unwrap_or_default();

        if !status.success() {
            let detail = sanitize(&String::from_utf8_lossy(&stderr), dir);
            return Err(AiError::CliFailed(detail).into());
        }
        Ok(String::from_utf8_lossy(&stdout).into_owned())
    }
}

impl AiProvider for ClaudeCliProvider {
    fn analyze(&self, system: &str, context: &str) -> Result<AiReport> {
        let scratch = ScratchDir::create()?;
        // The command runs inside the scratch directory: a fixed relative name keeps every
        // argument constant.
        std::fs::write(scratch.path().join(SYSTEM_FILE), system)
            .context("cannot write the system prompt")?;
        let args = [
            "-p",
            "--output-format",
            "json",
            "--tools",
            "",
            "--strict-mcp-config",
            "--no-session-persistence",
            "--system-prompt-file",
            SYSTEM_FILE,
        ];
        let out = self.run(&args, context, scratch.path())?;
        parse_output(&out)
    }

    fn test_connection(&self) -> Result<String> {
        let scratch = ScratchDir::create()?;
        let out = self.run(&["--version"], "", scratch.path())?;
        Ok(out.trim().to_string())
    }
}

fn parse_output(out: &str) -> Result<AiReport> {
    let v: serde_json::Value = serde_json::from_str(out.trim())
        .map_err(|_| AiError::Malformed("the CLI output is not JSON".into()))?;
    let text = v
        .get("result")
        .and_then(|r| r.as_str())
        .ok_or_else(|| AiError::Malformed("no result field".into()))?;
    if v.get("is_error").and_then(|e| e.as_bool()) == Some(true) {
        return Err(AiError::CliFailed(sanitize(text, Path::new(""))).into());
    }
    let tokens = |key: &str| {
        v.get("usage")
            .and_then(|u| u.get(key))
            .and_then(|n| n.as_u64())
            .unwrap_or(0)
    };
    let model = v
        .get("modelUsage")
        .and_then(|m| m.as_object())
        .and_then(|m| m.keys().next().cloned())
        .unwrap_or_else(|| "claude-code".to_string());
    Ok(AiReport {
        text: text.to_string(),
        model,
        input_tokens: tokens("input_tokens"),
        output_tokens: tokens("output_tokens"),
    })
}

/// Reads a pipe to the end (bounded) on its own thread.
fn read_in_thread<R: Read + Send + 'static>(pipe: Option<R>) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(pipe) = pipe {
            let _ = pipe.take(MAX_OUTPUT).read_to_end(&mut buf);
        }
        let _ = tx.send(buf);
    });
    rx
}

/// Makes CLI text safe to show: personal paths masked, scratch directory hidden, truncated.
fn sanitize(text: &str, scratch: &Path) -> String {
    let scratch = scratch.to_string_lossy();
    let mut s = text.to_string();
    if !scratch.is_empty() {
        s = s.replace(scratch.as_ref(), "<tmp>");
    }
    let joined = s
        .split_whitespace()
        .map(|w| kernelpulse_core::redact::redact_home(w.trim_matches(['\'', '"'])))
        .collect::<Vec<_>>()
        .join(" ");
    joined.chars().take(MAX_ERR_CHARS).collect()
}

fn is_executable_file(p: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(p) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Empty private scratch directory, removed on drop.
struct ScratchDir(PathBuf);

impl ScratchDir {
    fn create() -> Result<Self> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "kernelpulse-claude-{}-{nanos}-{n}",
            std::process::id()
        ));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder
            .create(&path)
            .context("cannot create the scratch directory")?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
