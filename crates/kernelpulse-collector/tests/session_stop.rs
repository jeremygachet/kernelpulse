//! The Windows installation scripts stop a collector through its hidden window: for the history
//! this is an end of the session, not a run that was killed.
//!
//! This file must keep a single test: the window, the reason of the stop and the end of the
//! shutdown exist once per process. The script only writes to the windows of this very process.

#![cfg(windows)]

use std::path::Path;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use kernelpulse_collector::run::{RunContext, SnapshotSource, run_with};
use kernelpulse_core::config::Settings;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::model::Snapshot;
use kernelpulse_core::platform::session_end;
use kernelpulse_core::platform::shutdown::{StopReason, mark_complete, stop_reason};

/// A machine without any process.
struct Empty;

impl SnapshotSource for Empty {
    fn sample(&mut self) -> Snapshot {
        Snapshot::default()
    }
}

#[test]
fn the_installation_scripts_stop_a_collector_cleanly() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/windows/common.ps1");
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    let ctx = RunContext::new(Settings::default(), Vec::new());
    let stop = ctx.shutdown.clone();
    session_end::watch(stop.clone()).expect("the hidden window");
    let collector = std::thread::spawn({
        let db = db.clone();
        move || {
            let result = run_with(ctx, db, Empty);
            mark_complete();
            result
        }
    });
    assert_eq!(stop_reason(), None);

    let sent = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
        ])
        .arg("-Command")
        .arg(format!(
            "$ErrorActionPreference = 'Stop'; . '{}'; Send-SessionEnd {}",
            script.display().to_string().replace('\'', "''"),
            std::process::id()
        ))
        .output()
        .unwrap();
    assert!(sent.status.success(), "{sent:?}");

    let begin = Instant::now();
    while !collector.is_finished() && begin.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
    }
    let answered = collector.is_finished();
    stop.store(true, Ordering::Release);
    collector.join().unwrap().unwrap();
    assert!(answered, "the window received nothing");
    assert_eq!(stop_reason(), Some(StopReason::SessionEnd));
    let killed = Store::open(&db)
        .unwrap()
        .begin_run(1_700_000_000.0)
        .unwrap();
    assert!(!killed, "the next collector has nothing to report");
}
