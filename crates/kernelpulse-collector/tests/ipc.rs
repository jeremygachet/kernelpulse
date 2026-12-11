//! The collector loop and its IPC server working together (the server itself is covered by
//! `kernelpulse-core/tests/ipc.rs`).

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use kernelpulse_collector::run::{Collector, RunContext};
use kernelpulse_core::config::Settings;
use kernelpulse_core::ipc::client::{IpcClient, PeerPolicy};
use kernelpulse_core::ipc::server::IpcServer;
use kernelpulse_core::ipc::transport::{Endpoint, IpcError};
use kernelpulse_core::ipc::{Request, Response};
use kernelpulse_core::sampler::{Clock, Sampler};

/// Clock that only moves when the test says so.
#[derive(Clone)]
struct TestClock(Arc<AtomicU64>);

impl Clock for TestClock {
    fn now_wall(&self) -> f64 {
        1_700_000_000.0 + f64::from_bits(self.0.load(Ordering::SeqCst))
    }

    fn now_mono(&self) -> f64 {
        f64::from_bits(self.0.load(Ordering::SeqCst))
    }
}

/// Starts a collector writing to `db` with its IPC server, asks it for a maintenance over IPC
/// while its loop runs (driven by hand), and returns the answer.
fn maintenance_over_ipc(dir: &Path, db: &Path) -> Result<Response, IpcError> {
    let name = format!(
        "kernelpulse-test-{}",
        dir.file_name().unwrap().to_string_lossy()
    );
    let endpoint = Endpoint::in_dir(dir, &name);

    let ticks = Arc::new(AtomicU64::new(0f64.to_bits()));
    let sampler = Sampler::with_clock(Box::new(TestClock(ticks.clone()))).unwrap();
    let ctx = RunContext::new(Settings::default(), Vec::new());
    let mut config = ctx.ipc_config();
    config.endpoint = endpoint.clone();
    let _server = IpcServer::start(config).unwrap();
    let mut collector = Collector::new(ctx, db.to_path_buf(), sampler);

    let done = Arc::new(AtomicBool::new(false));
    let client_thread = {
        let done = done.clone();
        std::thread::spawn(move || {
            let policy = PeerPolicy {
                expected_exes: vec![std::env::current_exe().unwrap()],
                expected_sha256: None,
            };
            let mut client = IpcClient::connect(&endpoint, &policy).unwrap();
            let reply = client.request(&Request::MaintenanceNow);
            done.store(true, Ordering::SeqCst);
            reply
        })
    };

    // The collector loop: one cycle every few milliseconds, 5 s of clock each.
    let mut cycles = 0;
    while !done.load(Ordering::SeqCst) && cycles < 1000 {
        let now = f64::from_bits(ticks.load(Ordering::SeqCst));
        ticks.store((now + 5.0).to_bits(), Ordering::SeqCst);
        collector.cycle();
        std::thread::sleep(Duration::from_millis(10));
        cycles += 1;
    }
    client_thread.join().unwrap()
}

#[test]
fn maintenance_requested_over_ipc_runs_in_the_collector_loop() {
    let dir = tempfile::tempdir().unwrap();
    let reply = maintenance_over_ipc(dir.path(), &dir.path().join("history.sqlite3"))
        .expect("the request is answered");
    match reply {
        Response::MaintenanceDone(report) => assert!(report.size_bytes > 0),
        other => panic!("unexpected reply {other:?}"),
    }
}

#[test]
fn maintenance_requested_without_a_database_is_answered_with_an_error() {
    let dir = tempfile::tempdir().unwrap();
    // A directory cannot be created under an ordinary file: the database never opens.
    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, b"not a directory").unwrap();
    let reply = maintenance_over_ipc(dir.path(), &blocker.join("history.sqlite3"))
        .expect("the request is answered");
    assert!(matches!(reply, Response::Error(_)), "got {reply:?}");
}
