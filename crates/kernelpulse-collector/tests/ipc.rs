//! The collector loop and its IPC server working together (the server itself is covered by
//! `kernelpulse-core/tests/ipc.rs`).

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kernelpulse_collector::run::{Collector, RunContext, SnapshotSource};
use kernelpulse_core::config::Settings;
use kernelpulse_core::history::buffer::PendingRow;
use kernelpulse_core::ipc::client::{IpcClient, IpcWriteControl, PeerPolicy};
use kernelpulse_core::ipc::server::IpcServer;
use kernelpulse_core::ipc::transport::{Endpoint, IpcError};
use kernelpulse_core::ipc::{Request, Response, WriteControl};
use kernelpulse_core::model::{ProcInfo, ProcState, Snapshot, SystemStats};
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
            let policy = PeerPolicy::path_only([std::env::current_exe().unwrap()]);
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

// ------------------------------------------------------------------------------- W5

const BASE_WALL: f64 = 1_700_000_000.0;

fn process(pid: u32, name: &str, cmd: &[&str]) -> ProcInfo {
    ProcInfo {
        pid,
        ppid: None,
        name: name.into(),
        exe: None,
        cmd: cmd.iter().map(|s| s.to_string()).collect(),
        user: Some("fixture".into()),
        state: ProcState::Sleeping,
        cpu: 0.1,
        mem: 4 << 20,
        vmem: 8 << 20,
        threads: Some(1),
        read_bps: 0.0,
        write_bps: 0.0,
        start_time: BASE_WALL as u64 - 3600,
        run_time: 3600,
        nice: None,
    }
}

/// A process list that never reads the machine: the collector itself, one idle process, plus
/// whatever the test adds; the clock moves only when the test says so.
struct FixedSource {
    elapsed: Arc<AtomicU64>,
    extra: Arc<Mutex<Vec<ProcInfo>>>,
}

impl SnapshotSource for FixedSource {
    fn sample(&mut self) -> Snapshot {
        let mut processes = vec![
            process(std::process::id(), "collector-fixture", &["collector"]),
            process(900_001, "fixture-a", &["fixture-a"]),
        ];
        processes.extend(self.extra.lock().unwrap().iter().cloned());
        let system = SystemStats {
            ts: BASE_WALL + f64::from_bits(self.elapsed.load(Ordering::SeqCst)),
            cpu_total: 12.0,
            mem_total: 8 << 30,
            mem_used: 1 << 30,
            ..SystemStats::default()
        };
        Snapshot {
            system,
            processes,
            extras: Default::default(),
        }
    }
}

/// A collector loop driven by hand, with its IPC server on a private endpoint.
struct Running {
    collector: Collector,
    elapsed: Arc<AtomicU64>,
    extra: Arc<Mutex<Vec<ProcInfo>>>,
    endpoint: Endpoint,
    db: std::path::PathBuf,
    _server: IpcServer,
    _dir: tempfile::TempDir,
}

impl Running {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let name = format!(
            "kernelpulse-test-{}",
            dir.path().file_name().unwrap().to_string_lossy()
        );
        let endpoint = Endpoint::in_dir(dir.path(), &name);
        let db = dir.path().join("history.sqlite3");
        let elapsed = Arc::new(AtomicU64::new(0f64.to_bits()));
        let extra = Arc::new(Mutex::new(Vec::new()));
        let ctx = RunContext::new(Settings::default(), Vec::new());
        let mut config = ctx.ipc_config();
        config.endpoint = endpoint.clone();
        let server = IpcServer::start(config).unwrap();
        let source = FixedSource {
            elapsed: elapsed.clone(),
            extra: extra.clone(),
        };
        let mut collector = Collector::new(ctx, db.clone(), source);
        collector.disable_executable_watch();
        Self {
            collector,
            elapsed,
            extra,
            endpoint,
            db,
            _server: server,
            _dir: dir,
        }
    }

    fn step(&mut self, secs: f64) {
        let now = f64::from_bits(self.elapsed.load(Ordering::SeqCst));
        self.elapsed.store((now + secs).to_bits(), Ordering::SeqCst);
        self.collector.cycle();
    }

    fn control(&self) -> IpcWriteControl {
        IpcWriteControl::new(
            self.endpoint.clone(),
            PeerPolicy::path_only([std::env::current_exe().unwrap()]),
        )
    }

    fn system_rows(&self) -> i64 {
        let conn = rusqlite::Connection::open(&self.db).unwrap();
        conn.query_row("SELECT COUNT(*) FROM system_samples", [], |r| r.get(0))
            .unwrap()
    }
}

#[test]
fn pending_rows_are_redacted() {
    let mut running = Running::new();
    running.step(5.0);
    running.extra.lock().unwrap().push(process(
        900_200,
        "leaky",
        &["leaky", "--password=hunter2", &"x".repeat(10_000)],
    ));
    running.step(5.0);

    let pending = running.control().pending_rows(0.0).expect("answered");
    assert!(pending.info.rows > 0);
    let started: Vec<String> = pending
        .rows
        .iter()
        .filter_map(|r| match r {
            PendingRow::Event(e) if e.pid == 900_200 => Some(e.cmd.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(started.len(), 1, "the start of the process is waiting");
    assert!(!started[0].contains("hunter2"), "{}", &started[0][..80]);
    assert!(started[0].len() <= kernelpulse_core::redact::MAX_PERSISTED_CMDLINE);
    // Nothing is written yet: the rows came from the buffer.
    assert_eq!(running.system_rows(), 0);
}

#[test]
fn pending_rows_extend_past_the_database() {
    let mut running = Running::new();
    for _ in 0..4 {
        running.step(5.0);
    }
    let pending = running.control().pending_rows(0.0).expect("answered");
    let newest = pending
        .rows
        .iter()
        .filter_map(|r| match r {
            PendingRow::System(s) => Some(s.ts),
            _ => None,
        })
        .fold(f64::NEG_INFINITY, f64::max);
    // System rows are kept every `persist_every_secs` (10 s): the newest is the one of 15 s.
    assert!((newest - (BASE_WALL + 15.0)).abs() < 1e-6, "{newest}");
    assert_eq!(pending.info.since_ts, BASE_WALL + 5.0);
    assert_eq!(running.system_rows(), 0, "none of them is written yet");
}

#[test]
fn flush_now_flushes_and_reports() {
    let mut running = Running::new();
    running.step(5.0);
    running.step(5.0);
    assert_eq!(
        running.system_rows(),
        0,
        "nothing written before the interval"
    );

    let control = running.control();
    let asker = std::thread::spawn(move || control.flush_now());
    let deadline = Instant::now() + Duration::from_secs(20);
    while !asker.is_finished() {
        assert!(Instant::now() < deadline, "the request was never answered");
        running.step(5.0);
        std::thread::sleep(Duration::from_millis(10));
    }
    let report = asker.join().unwrap().expect("the write worked");
    assert!(report.rows_written > 0);
    assert!(report.at_ts >= BASE_WALL + 10.0);
    assert!(running.system_rows() > 0, "written to the database");
}
