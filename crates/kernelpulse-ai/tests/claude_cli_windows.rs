//! Abandoning a request of the Claude Code provider on Windows, against a fake `claude.cmd`.
#![cfg(windows)]

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use kernelpulse_ai::AiProvider;
use kernelpulse_ai::claude_cli::ClaudeCliProvider;

/// Waits until `cond` holds, for ten seconds at most.
fn wait_until(cond: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !cond() {
        if start.elapsed() > Duration::from_secs(10) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// A fake CLI that starts `ping`, which keeps `out` open for a minute.
fn hanging_cli(dir: &Path) -> ClaudeCliProvider {
    let bin = dir.join("claude.cmd");
    std::fs::write(&bin, "@echo off\r\nping -n 60 127.0.0.1 > \"%~dp0out\"\r\n").unwrap();
    ClaudeCliProvider::new(bin, Duration::from_secs(50))
}

#[test]
fn an_abandoned_request_kills_the_process_tree() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let mut provider = hanging_cli(dir.path());
    let cancel = Arc::new(AtomicBool::new(false));
    provider.set_cancel(cancel.clone());
    let request = std::thread::spawn(move || provider.converse("sys", "ctx", &[]).is_err());

    assert!(wait_until(|| out.exists()), "the fake CLI never started");
    // Windows refuses to delete a file that a running program writes to.
    assert!(std::fs::remove_file(&out).is_err(), "ping is not running");
    let start = Instant::now();
    cancel.store(true, Ordering::SeqCst);
    assert!(
        request.join().unwrap(),
        "an abandoned request has no answer"
    );
    assert!(start.elapsed() < Duration::from_secs(10));
    assert!(
        wait_until(|| std::fs::remove_file(&out).is_ok()),
        "the program started by the CLI survived"
    );
}

#[test]
fn a_request_abandoned_before_it_starts_runs_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut provider = hanging_cli(dir.path());
    provider.set_cancel(Arc::new(AtomicBool::new(true)));
    assert!(provider.converse("sys", "ctx", &[]).is_err());
    assert!(!dir.path().join("out").exists());
}
