//! Claude Code CLI provider.
//!
//! Runs `claude -p` as a child process: the dossier and the conversation so far go to its standard
//! input (never on the command line; the CLI keeps no session, so everything is sent each time),
//! every tool and MCP server is disabled, it runs from an empty scratch directory
//! so no project `CLAUDE.md` is picked up, and on timeout, or when the request is abandoned, the
//! whole process tree is killed.
//! No shell is involved (a Windows `.cmd` shim is started through `cmd /C` with fixed arguments
//! only: the system prompt is handed over as a file in the scratch directory, never as text on
//! the command line, so no `cmd` metacharacter or length limit can come into play).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use kernelpulse_core::platform::child_kill;

use crate::context::transcript;
use crate::provider::{AiError, AiProvider, AiReport, Turn, claude_input_tokens};

/// Largest output accepted from the CLI (bytes).
const MAX_OUTPUT: u64 = 4 * 1024 * 1024;
/// Longest stderr excerpt put in an error message (characters).
const MAX_ERR_CHARS: usize = 500;
/// How long to wait for the output pipes after the process exited (a leaked descendant could
/// hold them open).
const PIPE_GRACE: Duration = Duration::from_secs(2);

/// Error of an abandoned request: the interface drops it without showing it.
const ABANDONED: &str = "the request was abandoned";

/// Name of the system prompt file inside the scratch directory.
const SYSTEM_FILE: &str = "system.txt";

pub struct ClaudeCliProvider {
    bin: PathBuf,
    timeout: Duration,
    /// Set by the interface when the request is abandoned.
    cancel: Arc<AtomicBool>,
}

impl ClaudeCliProvider {
    /// Looks for the CLI in `PATH` (`claude.exe` then `claude.cmd` on Windows).
    pub fn detect() -> Option<PathBuf> {
        Self::detect_in(&std::env::var_os("PATH")?)
    }

    /// Looks for the CLI in the given `PATH` value. Empty and relative entries (which mean the
    /// current directory) are skipped, so a `claude` file lying in the working directory is
    /// never selected.
    pub fn detect_in(path: &std::ffi::OsStr) -> Option<PathBuf> {
        let names: &[&str] = if cfg!(windows) {
            &["claude.exe", "claude.cmd"]
        } else {
            &["claude"]
        };
        for name in names {
            for dir in std::env::split_paths(path) {
                if !dir.is_absolute() {
                    continue;
                }
                let candidate = dir.join(name);
                if is_executable_file(&candidate) {
                    return Some(candidate);
                }
            }
        }
        None
    }

    pub fn new(bin: PathBuf, timeout: Duration) -> Self {
        Self {
            bin,
            timeout,
            cancel: Arc::default(),
        }
    }

    /// Builds the command (no shell). Exposed so tests can check how the CLI is invoked.
    pub fn build_command(&self, args: &[&str]) -> Command {
        let is_cmd_shim = self
            .bin
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
        #[cfg(windows)]
        if is_cmd_shim {
            // A `.cmd` shim can only run through `cmd`; the arguments are fixed. The line is
            // built by hand because `Command::arg` quoting does not survive cmd's own rules.
            use std::os::windows::process::CommandExt;
            let mut c = Command::new("cmd");
            c.raw_arg(cmd_shim_command_line(&self.bin, args));
            return c;
        }
        #[cfg(not(windows))]
        let _ = is_cmd_shim;
        let mut cmd = Command::new(&self.bin);
        cmd.args(args);
        cmd
    }

    /// Runs the CLI in `dir` with `input` on stdin and returns its standard output.
    fn run(&self, args: &[&str], input: &str, dir: &Path) -> Result<String> {
        if self.cancel.load(Ordering::SeqCst) {
            anyhow::bail!(ABANDONED);
        }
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
        let out_pipe = read_in_thread(child.stdout.take());
        let err_pipe = read_in_thread(child.stderr.take());

        let deadline = Instant::now() + self.timeout;
        let stop_tree = |child: &mut Child| {
            guard.kill();
            let _ = child.kill();
            let _ = child.wait();
            guard.mark_reaped();
        };
        // `try_wait_and_kill` also stops the helpers the CLI left behind once it has exited, as
        // dropping the Job Object does on Windows.
        let status = loop {
            match guard.try_wait_and_kill(&mut child) {
                Ok(Some(status)) => break status,
                Ok(None) if self.cancel.load(Ordering::SeqCst) => {
                    stop_tree(&mut child);
                    anyhow::bail!(ABANDONED);
                }
                Ok(None) if Instant::now() >= deadline => {
                    stop_tree(&mut child);
                    return Err(AiError::Timeout.into());
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
                Err(e) => {
                    stop_tree(&mut child);
                    return Err(anyhow::Error::from(e).context("waiting for the CLI"));
                }
            }
        };
        // The CLI is done: stop whatever it left running (on Unix dropping the guard would not),
        // which also closes the pipes a descendant could still hold.
        guard.kill();
        let grace = Instant::now() + PIPE_GRACE;
        let stdout = out_pipe.collect(grace);
        let stderr = err_pipe.collect(grace);

        if !status.success() {
            let detail = sanitize(&String::from_utf8_lossy(&stderr.data), dir);
            return Err(AiError::CliFailed(detail).into());
        }
        if stdout.overflow {
            return Err(AiError::Malformed("the CLI output is too large".into()).into());
        }
        Ok(String::from_utf8_lossy(&stdout.data).into_owned())
    }
}

impl AiProvider for ClaudeCliProvider {
    fn converse(&self, system: &str, dossier: &str, turns: &[Turn]) -> Result<AiReport> {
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
        let out = self.run(&args, &transcript(dossier, turns), scratch.path())?;
        parse_output(&out)
    }

    fn test_connection(&self) -> Result<String> {
        let scratch = ScratchDir::create()?;
        let out = self.run(&["--version"], "", scratch.path())?;
        Ok(out.trim().to_string())
    }

    fn set_cancel(&mut self, cancel: Arc<AtomicBool>) {
        self.cancel = cancel;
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
    let model = main_model(&v).unwrap_or_else(|| "claude-code".to_string());
    Ok(AiReport {
        text: text.to_string(),
        model,
        input_tokens: claude_input_tokens(v.get("usage")),
        output_tokens: v
            .pointer("/usage/output_tokens")
            .and_then(|n| n.as_u64())
            .unwrap_or(0),
    })
}

/// The model that did most of the work: the largest token count in `modelUsage` (its keys are
/// ordered alphabetically, which says nothing). A tie keeps the first name.
fn main_model(v: &serde_json::Value) -> Option<String> {
    let usage = v.get("modelUsage")?.as_object()?;
    let weight = |m: &serde_json::Value| {
        [
            "inputTokens",
            "outputTokens",
            "cacheReadInputTokens",
            "cacheCreationInputTokens",
        ]
        .iter()
        .filter_map(|k| m.get(k).and_then(|n| n.as_u64()))
        .fold(0u64, u64::saturating_add)
    };
    let mut best: Option<(&String, u64)> = None;
    for (name, m) in usage {
        let w = weight(m);
        if best.is_none_or(|(_, bw)| w > bw) {
            best = Some((name, w));
        }
    }
    best.map(|(name, _)| name.clone())
}

/// What a reader thread has gathered from a pipe.
struct Collected {
    data: Vec<u8>,
    /// More than [`MAX_OUTPUT`] bytes were written; the excess was discarded.
    overflow: bool,
}

/// A pipe drained on its own thread into a shared buffer: what was read so far survives even if
/// the pipe never reaches its end (a descendant holding it open).
struct PipeReader {
    buf: Arc<Mutex<Vec<u8>>>,
    overflow: Arc<AtomicBool>,
    done: mpsc::Receiver<()>,
}

impl PipeReader {
    /// Waits for the end of the pipe until `deadline`, then returns what has been read.
    fn collect(self, deadline: Instant) -> Collected {
        let _ = self
            .done
            .recv_timeout(deadline.saturating_duration_since(Instant::now()));
        let data = std::mem::take(&mut *self.buf.lock().unwrap_or_else(|e| e.into_inner()));
        Collected {
            data,
            overflow: self.overflow.load(Ordering::Relaxed),
        }
    }
}

/// Drains a pipe on its own thread. Only the first [`MAX_OUTPUT`] bytes are kept, but the pipe
/// is read to its end so that the child never blocks on a full pipe.
fn read_in_thread<R: Read + Send + 'static>(pipe: Option<R>) -> PipeReader {
    let buf = Arc::new(Mutex::new(Vec::new()));
    let overflow = Arc::new(AtomicBool::new(false));
    let (tx, done) = mpsc::channel();
    let (thread_buf, thread_overflow) = (Arc::clone(&buf), Arc::clone(&overflow));
    std::thread::spawn(move || {
        if let Some(mut pipe) = pipe {
            let mut chunk = [0u8; 8192];
            while let Ok(n) = pipe.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                let mut kept = thread_buf.lock().unwrap_or_else(|e| e.into_inner());
                let room = usize::try_from(MAX_OUTPUT)
                    .unwrap_or(usize::MAX)
                    .saturating_sub(kept.len());
                if n > room {
                    thread_overflow.store(true, Ordering::Relaxed);
                }
                kept.extend_from_slice(&chunk[..n.min(room)]);
            }
        }
        let _ = tx.send(());
    });
    PipeReader {
        buf,
        overflow,
        done,
    }
}

/// Raw argument line that runs the `.cmd` shim `bin` through `cmd.exe`.
///
/// `cmd /C` removes the first and the last quote of its line when the line holds more than two
/// quotes, which cuts a quoted path with spaces and a trailing empty argument. `/S` makes the
/// rule unconditional (only the outermost pair is removed), so the whole command is wrapped in
/// one explicit pair. Every argument of the CLI is a fixed constant of this module.
pub fn cmd_shim_command_line(bin: &Path, args: &[&str]) -> String {
    let quote = |a: &str| {
        let needs = a.is_empty() || a.contains([' ', '\t', '&', '|', '<', '>', '^', '(', ')']);
        if needs {
            format!("\"{a}\"")
        } else {
            a.to_string()
        }
    };
    let mut line = format!("/S /C \"\"{}\"", bin.display());
    for a in args {
        line.push(' ');
        line.push_str(&quote(a));
    }
    line.push('"');
    line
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

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::cmd_shim_command_line;

    #[test]
    fn cmd_shim_line_survives_a_path_with_spaces() {
        // CR25: `cmd /C` strips the first and the last quote of the line when there are more
        // than two; `/S` plus one explicit outer pair keeps the inner quotes intact.
        let line = cmd_shim_command_line(
            Path::new(r"C:\Users\John Doe\AppData\Roaming\npm\claude.cmd"),
            &["-p", "--tools", "", "--system-prompt-file", "system.txt"],
        );
        assert_eq!(
            line,
            r#"/S /C ""C:\Users\John Doe\AppData\Roaming\npm\claude.cmd" -p --tools "" --system-prompt-file system.txt""#
        );
    }

    #[test]
    fn cmd_shim_line_without_spaces_is_still_wrapped() {
        let line = cmd_shim_command_line(Path::new(r"C:\npm\claude.cmd"), &["--version"]);
        assert_eq!(line, r#"/S /C ""C:\npm\claude.cmd" --version""#);
    }
}
