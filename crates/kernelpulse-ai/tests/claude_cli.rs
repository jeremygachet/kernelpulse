//! Tests of the Claude Code CLI provider against a fake `claude` script.
//!
//! Spike (Step 0, Linux only). The real CLI is not installed on the machine where this was
//! written, so the options below come from the documented CLI reference and must be re-checked
//! against a real install, and on Windows, in T26:
//! `-p` (print mode, non interactive, prompt read on stdin), `--output-format json` (one JSON
//! object: answer in `result`, token counts in `usage`, model names as keys of `modelUsage`),
//! `--tools ""` (disables every built-in tool), `--strict-mcp-config` (only MCP servers given by
//! `--mcp-config`, i.e. none), `--no-session-persistence`, `--system-prompt`.

#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use kernelpulse_ai::claude_cli::ClaudeCliProvider;
use kernelpulse_ai::context::transcript;
use kernelpulse_ai::{AiError, AiProvider, Turn};

/// Links the fake CLI into a fresh directory with the given mode.
fn fake(mode: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fake_claude/claude");
    let bin = dir.path().join("claude");
    // A symlink, not a copy: writing an executable while other tests fork can fail with ETXTBSY.
    std::os::unix::fs::symlink(src, &bin).unwrap();
    fs::write(dir.path().join("mode"), mode).unwrap();
    (dir, bin)
}

fn read(dir: &tempfile::TempDir, name: &str) -> String {
    fs::read_to_string(dir.path().join(name)).unwrap()
}

fn alive(pid: &str) -> bool {
    match fs::read_to_string(format!("/proc/{}/stat", pid.trim())) {
        // The state is the field after the closing parenthesis of the command name.
        Ok(stat) => !stat.rsplit(") ").next().unwrap_or("").starts_with('Z'),
        Err(_) => false,
    }
}

#[test]
fn cli_missing_reports_not_installed() {
    let p = ClaudeCliProvider::new(
        PathBuf::from("/nonexistent/dir/claude"),
        Duration::from_secs(5),
    );
    let err = p.converse("sys", "ctx", &[]).unwrap_err();
    assert_eq!(err.downcast_ref::<AiError>(), Some(&AiError::NotInstalled));
}

#[test]
fn cli_success_parses_result() {
    let (_d, bin) = fake("success");
    let p = ClaudeCliProvider::new(bin, Duration::from_secs(10));
    let r = p.converse("sys", "ctx", &[]).unwrap();
    assert_eq!(r.text, "hello report");
    assert_eq!(r.model, "claude-fake-1");
    assert_eq!((r.input_tokens, r.output_tokens), (3, 5));
}

#[test]
fn cli_nonzero_exit_reports_stderr() {
    let (_d, bin) = fake("fail");
    let p = ClaudeCliProvider::new(bin, Duration::from_secs(10));
    let err = p.converse("sys", "ctx", &[]).unwrap_err();
    match err.downcast_ref::<AiError>() {
        Some(AiError::CliFailed(msg)) => {
            assert!(msg.contains("boom"), "{msg}");
            assert!(!msg.contains("alice"), "personal path leaked: {msg}");
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[test]
fn cli_timeout_kills_child() {
    let (d, bin) = fake("hang");
    let p = ClaudeCliProvider::new(bin, Duration::from_secs(1));
    let start = Instant::now();
    let err = p.converse("sys", "ctx", &[]).unwrap_err();
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(err.downcast_ref::<AiError>(), Some(&AiError::Timeout));
    std::thread::sleep(Duration::from_millis(200));
    assert!(!alive(&read(&d, "main.pid")), "main process survived");
    assert!(!alive(&read(&d, "child.pid")), "grandchild survived");
}

/// "New analysis" or another process: the request in progress is abandoned, tree included.
#[test]
fn an_abandoned_request_kills_the_process_tree() {
    let (d, bin) = fake("hang");
    let mut p = ClaudeCliProvider::new(bin, Duration::from_secs(50));
    let cancel = Arc::new(AtomicBool::new(false));
    p.set_cancel(cancel.clone());
    let request = std::thread::spawn(move || p.converse("sys", "ctx", &[]).is_err());
    // `main.pid` is written last.
    let written = || fs::read_to_string(d.path().join("main.pid")).is_ok_and(|s| !s.is_empty());
    let start = Instant::now();
    while !written() {
        assert!(start.elapsed() < Duration::from_secs(10), "never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    let start = Instant::now();
    cancel.store(true, Ordering::SeqCst);
    assert!(
        request.join().unwrap(),
        "an abandoned request has no answer"
    );
    assert!(start.elapsed() < Duration::from_secs(10));
    std::thread::sleep(Duration::from_millis(200));
    assert!(!alive(&read(&d, "main.pid")), "main process survived");
    assert!(!alive(&read(&d, "child.pid")), "grandchild survived");
}

/// On a normal exit the helpers the CLI left behind are stopped too, as on Windows (Job Object
/// closed with the guard).
#[test]
fn cli_success_stops_helpers_left_behind() {
    let (d, bin) = fake("leftover");
    let p = ClaudeCliProvider::new(bin, Duration::from_secs(10));
    let report = p.converse("sys", "ctx", &[]).unwrap();
    assert_eq!(report.text, "hello report");
    let helper = read(&d, "child.pid");
    let deadline = Instant::now() + Duration::from_secs(3);
    while alive(&helper) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let survived = alive(&helper);
    if survived {
        let _ = std::process::Command::new("kill")
            .args(["-KILL", helper.trim()])
            .status();
    }
    assert!(!survived, "the helper left behind survived the run");
}

#[test]
fn prompt_sent_on_stdin_not_args() {
    let (d, bin) = fake("success");
    let p = ClaudeCliProvider::new(bin, Duration::from_secs(10));
    p.converse("the system prompt", "DOSSIER-MARKER-42", &[])
        .unwrap();
    assert!(!read(&d, "args").contains("DOSSIER-MARKER-42"));
    assert!(read(&d, "stdin").contains("DOSSIER-MARKER-42"));
}

#[test]
fn every_turn_is_sent_on_stdin_without_a_session() {
    let (d, bin) = fake("success");
    let p = ClaudeCliProvider::new(bin, Duration::from_secs(10));
    let turns = [Turn::assistant("the sheet"), Turn::user("why?")];
    p.converse("sys", "the dossier", &turns).unwrap();
    assert_eq!(read(&d, "stdin"), transcript("the dossier", &turns));
    let args = read(&d, "args");
    assert!(!args.contains("the sheet") && !args.contains("why?"));
    assert!(args.lines().any(|a| a == "--no-session-persistence"));
}

#[test]
fn system_prompt_sent_via_file_not_args() {
    let (d, bin) = fake("success");
    let p = ClaudeCliProvider::new(bin, Duration::from_secs(10));
    p.converse("SYSTEM-MARKER-7 & whoami", "ctx", &[]).unwrap();
    let args = read(&d, "args");
    assert!(
        !args.contains("SYSTEM-MARKER-7"),
        "system prompt leaked into args"
    );
    let lines: Vec<&str> = args.lines().collect();
    let i = lines
        .iter()
        .position(|a| *a == "--system-prompt-file")
        .expect("--system-prompt-file");
    // A fixed relative name: no caller-controlled or path-dependent text on the command line.
    assert_eq!(lines[i + 1], "system.txt");
    assert_eq!(read(&d, "system"), "SYSTEM-MARKER-7 & whoami");
}

#[test]
fn cli_runs_with_no_tools() {
    let (d, bin) = fake("success");
    let p = ClaudeCliProvider::new(bin, Duration::from_secs(10));
    p.converse("sys", "ctx", &[]).unwrap();
    let args: Vec<String> = read(&d, "args").lines().map(String::from).collect();
    let i = args.iter().position(|a| a == "--tools").expect("--tools");
    assert_eq!(args[i + 1], "", "tools must be disabled");
    for expected in ["-p", "--output-format", "json", "--strict-mcp-config"] {
        assert!(args.iter().any(|a| a == expected), "missing {expected}");
    }
}

#[test]
fn cli_runs_in_empty_temp_dir() {
    let (d, bin) = fake("success");
    let p = ClaudeCliProvider::new(bin, Duration::from_secs(10));
    p.converse("sys", "ctx", &[]).unwrap();
    let cwd = PathBuf::from(read(&d, "cwd").trim());
    assert!(cwd.starts_with(std::env::temp_dir().canonicalize().unwrap()));
    assert_ne!(cwd, std::env::current_dir().unwrap());
    // The scratch directory is removed after the run.
    assert!(!cwd.exists());
}

#[test]
fn no_shell_invocation() {
    let p = ClaudeCliProvider::new(PathBuf::from("/opt/x/claude"), Duration::from_secs(1));
    let cmd = p.build_command(&["--version"]);
    assert_eq!(cmd.get_program(), "/opt/x/claude");
    let args: Vec<_> = cmd
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args, ["--version"]);
}

#[test]
fn successful_run_keeps_output_when_a_descendant_holds_the_pipes() {
    // CR24: the CLI exits 0 after its answer, a helper it started still holds stdout.
    let (d, bin) = fake("linger");
    let p = ClaudeCliProvider::new(bin, Duration::from_secs(10));
    let start = Instant::now();
    let r = p
        .converse("sys", "ctx", &[])
        .expect("the answer must not be lost");
    assert_eq!(r.text, "hello report");
    assert!(
        start.elapsed() < Duration::from_millis(1500),
        "waited for the pipe grace period: {:?}",
        start.elapsed()
    );
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        !alive(&read(&d, "child.pid")),
        "the lingering descendant survived"
    );
}

#[test]
fn oversized_output_is_a_size_error_not_a_timeout() {
    // CR62: past the cap the pipe is still drained, so the child is not blocked until timeout.
    let (_d, bin) = fake("flood");
    let p = ClaudeCliProvider::new(bin, Duration::from_secs(3));
    let start = Instant::now();
    let err = p.converse("sys", "ctx", &[]).unwrap_err();
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "{:?}",
        start.elapsed()
    );
    assert!(
        matches!(err.downcast_ref::<AiError>(), Some(AiError::Malformed(m)) if m.contains("too large")),
        "{err:?}"
    );
}

#[test]
fn reported_model_is_the_most_used_one() {
    // CR62: `modelUsage` keys are alphabetical, the first one is arbitrary.
    let (_d, bin) = fake("multimodel");
    let p = ClaudeCliProvider::new(bin, Duration::from_secs(10));
    assert_eq!(
        p.converse("sys", "ctx", &[]).unwrap().model,
        "claude-z-main"
    );
}

/// T23-07: only absolute `PATH` entries may select a CLI, so a `claude` file sitting in the
/// current directory (relative or empty entry) is never run.
#[test]
fn relative_path_entries_are_ignored() {
    // Relative to the crate directory (the test working directory) this entry holds an
    // executable file named `claude`.
    assert!(Path::new("tests/fake_claude/claude").is_file());
    let relative = std::ffi::OsString::from("tests/fake_claude");
    assert_eq!(ClaudeCliProvider::detect_in(&relative), None);
    let dotted = std::ffi::OsString::from("./tests/fake_claude");
    assert_eq!(ClaudeCliProvider::detect_in(&dotted), None);
    // An empty entry means the current directory: skipped, the absolute entry still wins.
    let (dir, _bin) = fake("ok");
    let empty_then_abs = std::env::join_paths([Path::new(""), dir.path()]).unwrap();
    assert_eq!(
        ClaudeCliProvider::detect_in(&empty_then_abs),
        Some(dir.path().join("claude"))
    );
}
