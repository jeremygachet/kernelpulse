//! Tests of the headless collector: lock, loop, persistence cadence, status, priority.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use kernelpulse_collector::cli::{Parsed, parse};
use kernelpulse_collector::lock::{InstanceLock, LockError};
use kernelpulse_collector::run::{Collector, RunContext, SnapshotSource};
#[cfg_attr(not(target_os = "linux"), allow(unused_imports))]
use kernelpulse_collector::{CappedLog, Cli, data_dir_warnings, data_dir_with_env};
use kernelpulse_core::config::{Settings, SettingsFault, SettingsRead};
use kernelpulse_core::history::store::Store;
#[cfg_attr(not(target_os = "linux"), allow(unused_imports))]
use kernelpulse_core::ipc::client::{IpcClient, PeerPolicy};
#[cfg_attr(not(target_os = "linux"), allow(unused_imports))]
use kernelpulse_core::ipc::transport::Endpoint;
#[cfg_attr(not(target_os = "linux"), allow(unused_imports))]
use kernelpulse_core::ipc::{Request, Response};
use kernelpulse_core::model::{ProcInfo, ProcState, Snapshot, SystemStats};
use kernelpulse_core::retention::{Preset, RetentionPolicy};
use kernelpulse_core::sampler::Clock;

const BASE_WALL: f64 = 1_700_000_000.0;

/// Clock that only moves when the test says so.
#[derive(Clone)]
struct TestClock(Arc<AtomicU64>);

impl TestClock {
    fn new() -> Self {
        Self(Arc::new(AtomicU64::new(0f64.to_bits())))
    }

    fn advance(&self, secs: f64) {
        let now = f64::from_bits(self.0.load(Ordering::SeqCst));
        self.0.store((now + secs).to_bits(), Ordering::SeqCst);
    }

    fn elapsed(&self) -> f64 {
        f64::from_bits(self.0.load(Ordering::SeqCst))
    }
}

impl Clock for TestClock {
    fn now_wall(&self) -> f64 {
        BASE_WALL + self.elapsed()
    }

    fn now_mono(&self) -> f64 {
        self.elapsed()
    }
}

/// Quiet, fixed process list: the collector tests never read the machine they run on, so the
/// processes of a loaded computer cannot raise anomalies or change the rows written.
struct FixedSource {
    clock: TestClock,
}

impl FixedSource {
    /// The collector's own process (the status reads it) and two idle ones.
    fn processes() -> Vec<ProcInfo> {
        let process = |pid: u32, name: &str| ProcInfo {
            pid,
            ppid: Some(1),
            name: name.into(),
            exe: None,
            cmd: vec![name.into()],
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
        };
        vec![
            process(std::process::id(), "collector-fixture"),
            process(900_001, "fixture-a"),
            process(900_002, "fixture-b"),
        ]
    }
}

impl SnapshotSource for FixedSource {
    fn sample(&mut self) -> Snapshot {
        let processes = Self::processes();
        let system = SystemStats {
            ts: self.clock.now_wall(),
            mem_total: 8 << 30,
            mem_used: 1 << 30,
            mem_available: 7 << 30,
            proc_count: processes.len(),
            thread_count: processes.len(),
            ..SystemStats::default()
        };
        Snapshot {
            system,
            processes,
            extras: Default::default(),
        }
    }
}

fn collector_on(db: PathBuf, warnings: Vec<String>) -> (Collector, RunContext, TestClock) {
    collector_with(db, Settings::default(), warnings)
}

fn collector_with(
    db: PathBuf,
    settings: Settings,
    warnings: Vec<String>,
) -> (Collector, RunContext, TestClock) {
    collector_from(db, RunContext::new(settings, warnings))
}

fn collector_from(db: PathBuf, ctx: RunContext) -> (Collector, RunContext, TestClock) {
    let clock = TestClock::new();
    let source = FixedSource {
        clock: clock.clone(),
    };
    // The collector shares the context's `Arc`s: keep a second handle for the assertions.
    let observer = RunContext {
        settings: ctx.settings.clone(),
        shutdown: ctx.shutdown.clone(),
        cadence: ctx.cadence.clone(),
        live: ctx.live.clone(),
        maintenance_now: ctx.maintenance_now.clone(),
        maintenance_log: ctx.maintenance_log.clone(),
        flush: ctx.flush.clone(),
        startup_warnings: ctx.startup_warnings.clone(),
        settings_fault: ctx.settings_fault.clone(),
        settings_reader: ctx.settings_reader.clone(),
        jobs: ctx.jobs.clone(),
    };
    let mut collector = Collector::new(ctx, db, source);
    // The executable watcher reads the real files behind the processes: keep it off.
    collector.disable_executable_watch();
    (collector, observer, clock)
}

/// F05: the collector tests are deterministic only if the collector never reads the machine.
#[test]
fn collector_reads_only_the_injected_source() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    let (mut collector, observer, clock) = collector_on(db.clone(), vec![]);
    for _ in 0..7 {
        clock.advance(5.0);
        collector.cycle();
    }
    let live = observer.live.read().unwrap();
    let mut pids: Vec<u32> = live.snapshot.processes.iter().map(|p| p.pid).collect();
    pids.sort_unstable();
    let mut expected: Vec<u32> = FixedSource::processes().iter().map(|p| p.pid).collect();
    expected.sort_unstable();
    assert_eq!(pids, expected, "only the fixture processes are seen");
    assert!(live.anomalies.is_empty(), "{:?}", live.anomalies);
    assert!(live.status.self_rss > 0);
}

#[test]
fn second_instance_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let first = InstanceLock::acquire(dir.path()).expect("the first instance gets the lock");
    assert!(
        InstanceLock::acquire(dir.path()).is_err(),
        "a second instance must be refused"
    );
    drop(first);
    assert!(
        InstanceLock::acquire(dir.path()).is_ok(),
        "the lock is released when its owner goes away"
    );
}

/// CR17: contention is the only benign lock failure; every other one is a real error.
#[test]
fn lock_errors_tell_contention_from_io_failures() {
    let dir = tempfile::tempdir().unwrap();
    let held = InstanceLock::acquire(dir.path()).unwrap();
    assert!(
        matches!(
            InstanceLock::acquire(dir.path()),
            Err(LockError::AlreadyRunning)
        ),
        "a held lock is reported as AlreadyRunning"
    );
    drop(held);

    // A directory cannot be created under an ordinary file.
    let file = dir.path().join("plain-file");
    std::fs::write(&file, b"x").unwrap();
    let err = InstanceLock::acquire(&file.join("runtime")).expect_err("the directory is unusable");
    assert!(
        !matches!(err, LockError::AlreadyRunning),
        "an I/O failure is not 'already running': {err}"
    );
}

/// CR21: the autostart actions are real command-line flags: the usage text must list them.
#[test]
fn usage_lists_the_autostart_actions() {
    for flag in [
        "--install-autostart",
        "--uninstall-autostart",
        "--autostart-status",
    ] {
        assert!(
            kernelpulse_collector::cli::usage(kernelpulse_core::lang::Lang::En).contains(flag),
            "{flag}"
        );
    }
}

/// CR16: SIGTERM (logout, reboot, `kill`) must end the loop cleanly so that the process rows
/// still aggregated in memory are written.
#[cfg(unix)]
#[test]
fn sigterm_stops_the_collector_cleanly_and_flushes_the_history() {
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    let mut child = Command::new(env!("CARGO_BIN_EXE_kernelpulse-collector"))
        .env("KERNELPULSE_DATA_DIR", dir.path())
        .env("XDG_CONFIG_HOME", dir.path().join("config"))
        .env("XDG_RUNTIME_DIR", dir.path().join("runtime"))
        // Without a terminal the log goes to `collector.log`, read below.
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("the collector binary starts");

    // Wait for the first cycle, asked over IPC: the rows stay in the write buffer (5 min by
    // default), so the database says nothing yet.
    let runtime = dir.path().join("runtime").to_string_lossy().into_owned();
    let endpoint = Endpoint::for_user(&|k| (k == "XDG_RUNTIME_DIR").then(|| runtime.clone()));
    let policy =
        PeerPolicy::path_only([PathBuf::from(env!("CARGO_BIN_EXE_kernelpulse-collector"))]);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let sampled = IpcClient::connect(&endpoint, &policy)
            .ok()
            .and_then(|mut client| client.request(&Request::Status).ok())
            .is_some_and(|r| matches!(r, Response::Status(s) if s.last_sample_ts > 0.0));
        if sampled {
            break;
        }
        assert!(Instant::now() < deadline, "the collector never sampled");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        Store::open_read_only(&db)
            .unwrap()
            .sample_counts()
            .unwrap()
            .system_rows,
        0,
        "the first rows wait in the buffer"
    );

    let killed = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(killed.success());

    // A stop that never comes is still caught, but a loaded machine (the whole workspace is
    // tested in parallel) gets as long to finish the cycle and the flush as it got to start.
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() > deadline {
            child.kill().unwrap();
            panic!("the collector ignored SIGTERM");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(
        status.success(),
        "a clean stop exits with code 0, not by signal: {status}"
    );
    let counts = Store::open_read_only(&db).unwrap().sample_counts().unwrap();
    assert!(
        counts.system_rows >= 1,
        "the buffered rows are flushed on the way out"
    );
    assert!(
        counts.process_writes >= 1,
        "the pending process rows are flushed on the way out"
    );
    let log = std::fs::read_to_string(dir.path().join("collector.log")).unwrap();
    assert!(log.contains("stopping: stop requested"), "{log}");
    assert!(log.contains("collector stopped"), "{log}");
}

/// CR17: a collector that cannot even create its lock must not exit as if all were well.
#[test]
fn unusable_runtime_dir_makes_the_collector_fail() {
    let dir = tempfile::tempdir().unwrap();
    let not_a_dir = dir.path().join("plain-file");
    std::fs::write(&not_a_dir, b"x").unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_kernelpulse-collector"))
        .env("KERNELPULSE_DATA_DIR", dir.path())
        .env("XDG_CONFIG_HOME", dir.path().join("config"))
        .env("XDG_RUNTIME_DIR", &not_a_dir)
        .status()
        .expect("the collector binary starts");
    assert!(
        !status.success(),
        "a lock that cannot be taken for a real reason is a failure: {status}"
    );
}

/// CR17: the second launch (autostart + manual start) stays a quiet success.
#[test]
fn second_launch_exits_quietly() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("runtime");
    let _held = InstanceLock::acquire(&runtime.join("kernelpulse")).unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_kernelpulse-collector"))
        .env("KERNELPULSE_DATA_DIR", dir.path())
        .env("XDG_CONFIG_HOME", dir.path().join("config"))
        .env("XDG_RUNTIME_DIR", &runtime)
        .status()
        .expect("the collector binary starts");
    assert!(
        status.success(),
        "a second launch is not a failure: {status}"
    );
}

#[test]
fn once_mode_writes_one_sample() {
    let dir = tempfile::tempdir().unwrap();
    let status = Command::new(env!("CARGO_BIN_EXE_kernelpulse-collector"))
        .arg("--once")
        .env("KERNELPULSE_DATA_DIR", dir.path())
        // Keeps the child away from the real settings of the user (Linux).
        .env("XDG_CONFIG_HOME", dir.path().join("config"))
        .status()
        .expect("the collector binary starts");
    assert!(status.success(), "--once exits cleanly: {status}");
    let store = Store::open_read_only(&dir.path().join("history.sqlite3")).unwrap();
    assert_eq!(store.sample_counts().unwrap().system_rows, 1);
}

#[test]
fn store_error_is_reported_not_fatal() {
    let dir = tempfile::tempdir().unwrap();
    // A directory cannot be created under an ordinary file, even as root.
    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, b"not a directory").unwrap();
    let (mut collector, observer, clock) = collector_on(blocker.join("history.sqlite3"), vec![]);

    let mut last_ts = 0.0;
    for _ in 0..3 {
        clock.advance(5.0);
        collector.cycle();
        let live = observer.live.read().unwrap();
        assert!(
            live.status.store_error.is_some(),
            "the failure is reported in the status"
        );
        assert!(
            live.status.last_sample_ts > last_ts,
            "the loop keeps sampling"
        );
        assert!(
            !live.snapshot.processes.is_empty(),
            "snapshots keep flowing"
        );
        last_ts = live.status.last_sample_ts;
    }
}

/// Renames a table of the database behind the collector, which makes the writes to it fail.
fn rename_table(db: &Path, from: &str, to: &str) {
    let conn = rusqlite::Connection::open(db).unwrap();
    conn.execute_batch(&format!("ALTER TABLE {from} RENAME TO {to}"))
        .unwrap();
}

#[test]
fn write_failure_is_kept_until_a_write_succeeds() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    let settings = Settings {
        flush_interval_secs: 30,
        ..Settings::default()
    };
    let (mut collector, observer, clock) = collector_with(db.clone(), settings, vec![]);
    let error = || observer.live.read().unwrap().status.store_error.clone();

    // Cycle 1 (5 s) buffers its rows and works.
    clock.advance(5.0);
    collector.cycle();
    assert_eq!(error(), None);

    rename_table(&db, "system_samples", "system_samples_away");
    // Up to 30 s no write is attempted (the buffer is written 30 s after the first cycle).
    for _ in 0..5 {
        clock.advance(5.0);
        collector.cycle();
        assert_eq!(error(), None);
    }
    // 35 s: the buffer is written and fails.
    clock.advance(5.0);
    collector.cycle();
    assert!(error().is_some(), "the failed write is reported");
    // 40 s: no new try yet (at most one every 10 s): the failure must not be cleared by the
    // mere absence of a write.
    clock.advance(5.0);
    collector.cycle();
    assert!(
        error().is_some(),
        "a cycle without any write does not clear the error"
    );

    rename_table(&db, "system_samples_away", "system_samples");
    // 45 s: the write is tried again and works: the error clears.
    clock.advance(5.0);
    collector.cycle();
    assert_eq!(error(), None, "a successful write clears the error");
    assert!(
        Store::open_read_only(&db)
            .unwrap()
            .sample_counts()
            .unwrap()
            .system_rows
            >= 4
    );
}

#[test]
fn maintenance_failure_is_kept_until_a_maintenance_succeeds() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    let (mut collector, observer, clock) = collector_on(db.clone(), vec![]);
    let error = || observer.live.read().unwrap().status.store_error.clone();

    clock.advance(5.0);
    collector.cycle();
    rename_table(&db, "anomalies", "anomalies_away");
    observer.maintenance_now.store(true, Ordering::SeqCst);
    clock.advance(5.0);
    collector.cycle();
    assert!(
        error().is_some_and(|e| e.contains("maintenance failed")),
        "the failed maintenance is reported"
    );
    // The system rows written by the next cycles succeed: they must not hide the failure.
    for _ in 0..3 {
        clock.advance(5.0);
        collector.cycle();
        assert!(error().is_some(), "successful writes do not clear it");
    }

    rename_table(&db, "anomalies_away", "anomalies");
    observer.maintenance_now.store(true, Ordering::SeqCst);
    clock.advance(5.0);
    collector.cycle();
    assert_eq!(error(), None, "a successful maintenance clears it");
}

#[test]
fn process_rows_written_every_30s_not_every_cycle() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    let (mut collector, _observer, clock) = collector_on(db.clone(), vec![]);

    // 60 cycles of 5 s = 300 s, default settings (system every 10 s, processes every 30 s).
    for _ in 0..60 {
        clock.advance(5.0);
        collector.cycle();
    }
    // The rows wait in the write buffer (300 s by default): write them before counting.
    collector.finish();
    let counts = Store::open_read_only(&db).unwrap().sample_counts().unwrap();
    assert_eq!(counts.system_rows, 30, "one system row every 10 s");
    assert_eq!(counts.process_writes, 10, "one process write every 30 s");
    assert!(counts.process_rows >= 10);
}

/// CR22: real timestamps drift a few ms below the nominal cadence (the sample is taken a little
/// after the loop deadline); the cadence check must not slip a whole cycle because of it.
#[test]
fn persist_cadence_tolerates_timestamp_jitter() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    let (mut collector, _observer, clock) = collector_on(db.clone(), vec![]);

    // 60 cycles that are 20 ms shorter than the nominal 5 s: 298.8 s covered.
    for _ in 0..60 {
        clock.advance(4.98);
        collector.cycle();
    }
    collector.finish();
    let counts = Store::open_read_only(&db).unwrap().sample_counts().unwrap();
    assert_eq!(
        counts.system_rows, 30,
        "one system row every second cycle despite the jitter"
    );
    assert_eq!(
        counts.process_writes, 10,
        "one process write every sixth cycle despite the jitter"
    );
}

#[test]
fn status_reports_self_cpu_and_rss() {
    let dir = tempfile::tempdir().unwrap();
    let (mut collector, observer, clock) = collector_on(dir.path().join("h.sqlite3"), vec![]);
    clock.advance(5.0);
    collector.cycle();
    let live = observer.live.read().unwrap();
    assert!(live.status.self_rss > 0, "the collector sees its own RSS");
    assert!(live.status.self_cpu.is_finite() && live.status.self_cpu >= 0.0);
    assert_eq!(live.status.pid, std::process::id());
    assert_eq!(live.status.interval_ms, 5000);
    assert!(live.status.store_error.is_none());
    assert!(live.status.store_bytes > 0);
    assert!(live.status.last_sample_ts > BASE_WALL);
}

#[test]
fn startup_warnings_are_exposed_in_status() {
    let dir = tempfile::tempdir().unwrap();
    let (mut collector, observer, clock) = collector_on(
        dir.path().join("h.sqlite3"),
        vec!["autostart_hash_changed".to_string()],
    );
    for _ in 0..3 {
        clock.advance(5.0);
        collector.cycle();
        let live = observer.live.read().unwrap();
        assert_eq!(live.status.warnings, vec!["autostart_hash_changed"]);
    }
}

#[test]
fn maintenance_runs_on_request_and_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let (mut collector, observer, clock) = collector_on(dir.path().join("h.sqlite3"), vec![]);
    clock.advance(5.0);
    collector.cycle();
    assert_eq!(
        observer.live.read().unwrap().status.last_maintenance_ts,
        None
    );

    observer.maintenance_now.store(true, Ordering::SeqCst);
    clock.advance(5.0);
    collector.cycle();
    let live = observer.live.read().unwrap();
    assert_eq!(
        live.status.last_maintenance_ts,
        Some(BASE_WALL + 10.0),
        "maintenance ran at the second cycle"
    );
    assert!(
        observer.flush.buffer().is_empty(),
        "the buffer is written before the maintenance"
    );
    assert!(
        !observer.maintenance_now.load(Ordering::SeqCst),
        "flag consumed"
    );
}

#[test]
fn cadence_is_read_live_by_the_cycle() {
    let dir = tempfile::tempdir().unwrap();
    let (mut collector, observer, clock) = collector_on(dir.path().join("h.sqlite3"), vec![]);
    observer.cadence.store(1000, Ordering::SeqCst);
    clock.advance(1.0);
    collector.cycle();
    assert_eq!(observer.live.read().unwrap().status.interval_ms, 1000);
}

#[test]
fn finish_flushes_the_pending_process_rows() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    let (mut collector, _observer, clock) = collector_on(db.clone(), vec![]);
    clock.advance(5.0);
    collector.cycle();
    let before = Store::open_read_only(&db).unwrap().sample_counts().unwrap();
    assert_eq!(before.process_writes, 0, "nothing is due after one cycle");
    assert_eq!(before.system_rows, 0, "the system row waits in the buffer");
    collector.finish();
    let after = Store::open_read_only(&db).unwrap().sample_counts().unwrap();
    assert_eq!(after.process_writes, 1);
    assert_eq!(after.system_rows, 1);
}

#[cfg(target_os = "linux")]
#[test]
fn own_priority_is_lowered() {
    use kernelpulse_core::platform::priority::{current_nice, lower_own_priority};
    // The nice value is per thread on Linux: lower it on a throw-away thread.
    std::thread::spawn(|| {
        lower_own_priority().expect("lowering the priority needs no privilege");
        let nice = current_nice().expect("getpriority works on Linux");
        assert!(nice >= 10, "nice is {nice}");
    })
    .join()
    .unwrap();
}

#[test]
fn no_gui_dependency() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = Command::new(env!("CARGO"))
        .args([
            "tree",
            "-p",
            "kernelpulse-collector",
            "--locked",
            "--prefix",
            "none",
        ])
        .current_dir(manifest_dir)
        .output()
        .expect("cargo tree runs");
    assert!(
        out.status.success(),
        "cargo tree failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let tree = String::from_utf8_lossy(&out.stdout);
    for forbidden in ["egui", "eframe", "winit", "tokio"] {
        assert!(
            !tree.lines().any(|l| l.starts_with(forbidden)),
            "the collector must not depend on {forbidden}"
        );
    }
}

#[test]
fn arguments_are_parsed_strictly() {
    let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(parse(&args(&[])), Ok(Parsed::Run(Cli::default())));
    assert_eq!(
        parse(&args(&["--foreground", "--once"])),
        Ok(Parsed::Run(Cli {
            foreground: true,
            once: true
        }))
    );
    assert!(parse(&args(&["--bogus"])).is_err());
}

#[test]
fn data_dir_can_be_overridden_by_the_injected_environment() {
    let env = |k: &str| (k == "KERNELPULSE_DATA_DIR").then(|| "/somewhere/else".to_string());
    assert_eq!(data_dir_with_env(&env), PathBuf::from("/somewhere/else"));
    let empty = |k: &str| (k == "KERNELPULSE_DATA_DIR").then(String::new);
    assert_eq!(
        data_dir_with_env(&empty),
        kernelpulse_core::config::data_dir(),
        "an empty value is ignored"
    );
}

#[cfg(unix)]
fn env_with_data_dir(dir: &Path) -> impl Fn(&str) -> Option<String> {
    let value = dir.to_string_lossy().into_owned();
    move |k: &str| (k == "KERNELPULSE_DATA_DIR").then(|| value.clone())
}

/// T23-03: a data folder chosen through the environment is not tightened by the application,
/// so a group-writable one is reported to the interface (Diagnostic tab).
#[cfg(unix)]
#[test]
fn explicit_data_dir_that_is_group_writable_is_reported() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o775)).unwrap();
    assert_eq!(
        data_dir_warnings(&env_with_data_dir(dir.path())),
        vec!["data_dir_exposed".to_string()]
    );
}

#[cfg(unix)]
#[test]
fn private_or_default_data_dir_is_not_reported() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(data_dir_warnings(&env_with_data_dir(dir.path())).is_empty());
    // No override: the folder of the application is tightened by the store, not reported.
    assert!(data_dir_warnings(&|_: &str| None).is_empty());
}

#[test]
fn log_file_is_capped() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("collector.log");
    let mut log = CappedLog::open(&path, 1024).unwrap();
    for i in 0..200 {
        writeln!(log, "line {i:04} {}", "x".repeat(40)).unwrap();
    }
    log.flush().unwrap();
    let size = std::fs::metadata(&path).unwrap().len();
    assert!(size > 0 && size <= 1024, "size {size}");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("line 0199"), "the newest line survives");
    assert!(!text.contains("line 0000"), "the oldest lines are dropped");

    // An oversized file left by a previous run is truncated when reopened.
    std::fs::write(&path, vec![b'y'; 5000]).unwrap();
    drop(CappedLog::open(&path, 1024).unwrap());
    assert!(std::fs::metadata(&path).unwrap().len() <= 1024);
}

/// CR18: two processes can hold the same log (a second launch, `--once` next to a running
/// collector). Each keeps its own state: neither may overwrite the other or leave a hole.
#[test]
fn log_shared_by_two_writers_keeps_every_line_and_has_no_hole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("collector.log");
    let mut first = CappedLog::open(&path, 1024).unwrap();
    writeln!(first, "first: running").unwrap();
    let mut second = CappedLog::open(&path, 1024).unwrap();
    writeln!(second, "second: not starting").unwrap();
    writeln!(first, "first: still running").unwrap();
    first.flush().unwrap();
    second.flush().unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    for line in [
        "first: running",
        "second: not starting",
        "first: still running",
    ] {
        assert!(text.contains(line), "`{line}` was overwritten: {text:?}");
    }

    // Past the cap, whoever crosses it empties the file; the other keeps writing at the new end.
    for i in 0..100 {
        writeln!(first, "first {i:03} {}", "x".repeat(30)).unwrap();
        writeln!(second, "second {i:03} {}", "y".repeat(30)).unwrap();
    }
    let bytes = std::fs::read(&path).unwrap();
    assert!(bytes.len() <= 1024, "size {}", bytes.len());
    assert!(!bytes.contains(&0), "the log has a NUL-filled hole");
}

// ---------------------------------------------------------------------------------------------
// A settings file that exists but cannot be read must never make the collector purge with the
// default retention.

/// What the settings file "contains" for the collector: the test changes it between two tries.
type FileState = Arc<Mutex<SettingsRead>>;

fn damaged_file() -> SettingsRead {
    SettingsRead {
        settings: Settings::default(),
        fault: Some(SettingsFault::Damaged("not json".into())),
    }
}

fn long_term_file() -> SettingsRead {
    SettingsRead {
        settings: Settings {
            retention: RetentionPolicy::preset(Preset::LongTerm),
            ..Settings::default()
        },
        fault: None,
    }
}

/// A collector started while the file was damaged: it runs on the defaults and re-reads `file`.
fn collector_after_a_bad_read(db: PathBuf, file: &FileState) -> (Collector, RunContext, TestClock) {
    let file = file.clone();
    let ctx = RunContext::from_read(damaged_file(), Vec::new())
        .with_settings_reader(Arc::new(move || file.lock().unwrap().clone()));
    collector_from(db, ctx)
}

/// One event 60 days old: Standard keeps events 30 days, LongTerm 90.
fn add_event_of_60_days(db: &Path) {
    let mut store = Store::open(db).unwrap();
    store
        .record_events(&[kernelpulse_core::model::ProcEvent {
            ts: BASE_WALL - 60.0 * 86_400.0,
            pid: 4_242,
            name: "old".into(),
            kind: kernelpulse_core::model::ProcEventKind::Started,
            lifetime: 0.0,
            cmd: "old".into(),
            parent: String::new(),
        }])
        .unwrap();
}

fn events_in(db: &Path) -> i64 {
    rusqlite::Connection::open(db)
        .unwrap()
        .query_row("SELECT COUNT(*) FROM process_events", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn the_defaults_do_purge_when_the_file_was_read() {
    // The control of the tests below: the same data goes with the default retention.
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    let (mut collector, observer, clock) = collector_on(db.clone(), vec![]);
    clock.advance(5.0);
    collector.cycle();
    add_event_of_60_days(&db);
    observer.maintenance_now.store(true, Ordering::SeqCst);
    clock.advance(5.0);
    collector.cycle();
    assert_eq!(events_in(&db), 0);
}

#[test]
fn no_purge_runs_while_the_settings_file_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    let file: FileState = Arc::new(Mutex::new(damaged_file()));
    let (mut collector, observer, clock) = collector_after_a_bad_read(db.clone(), &file);
    clock.advance(5.0);
    collector.cycle();
    add_event_of_60_days(&db);

    // Asked for, and due: neither purges, and the status says why.
    observer.maintenance_now.store(true, Ordering::SeqCst);
    clock.advance(5.0);
    collector.cycle();
    assert_eq!(events_in(&db), 1, "the history is kept");
    let live = observer.live.read().unwrap();
    assert!(
        live.status
            .store_error
            .as_deref()
            .is_some_and(|e| e.contains("settings")),
        "{:?}",
        live.status.store_error
    );
    assert_eq!(live.status.last_maintenance_ts, None);
    drop(live);
    for _ in 0..800 {
        clock.advance(5.0);
        collector.cycle();
    }
    assert_eq!(events_in(&db), 1, "the periodic maintenance does not purge");
    assert!(
        observer.live.read().unwrap().status.last_sample_ts > BASE_WALL,
        "the collector keeps collecting"
    );
}

#[test]
fn the_purge_follows_the_file_once_it_can_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    let file: FileState = Arc::new(Mutex::new(damaged_file()));
    let (mut collector, observer, clock) = collector_after_a_bad_read(db.clone(), &file);
    clock.advance(5.0);
    collector.cycle();
    add_event_of_60_days(&db);
    observer.maintenance_now.store(true, Ordering::SeqCst);
    clock.advance(5.0);
    collector.cycle();
    assert_eq!(events_in(&db), 1);

    // The antivirus lets go: the next maintenance reads the file again and uses its retention.
    *file.lock().unwrap() = long_term_file();
    observer.maintenance_now.store(true, Ordering::SeqCst);
    clock.advance(5.0);
    collector.cycle();
    assert_eq!(events_in(&db), 1, "LongTerm keeps events 90 days");
    assert_eq!(
        observer.settings.read().unwrap().retention,
        RetentionPolicy::preset(Preset::LongTerm)
    );
    assert_eq!(*observer.settings_fault.read().unwrap(), None);
    let live = observer.live.read().unwrap();
    assert_eq!(
        live.status.store_error, None,
        "the skipped one is forgotten"
    );
    assert!(live.status.last_maintenance_ts.is_some());
}

#[test]
fn a_reload_that_cannot_read_the_file_keeps_the_settings_in_force() {
    let file: FileState = Arc::new(Mutex::new(damaged_file()));
    let reader_file = file.clone();
    let ctx = RunContext::from_read(damaged_file(), Vec::new())
        .with_settings_reader(Arc::new(move || reader_file.lock().unwrap().clone()));
    ctx.settings.write().unwrap().refresh_ms = 4_321;
    let config = ctx.ipc_config();

    let kept = (config.reload_settings)();
    assert_eq!(kept.refresh_ms, 4_321, "not the defaults");
    assert!(ctx.settings_fault.read().unwrap().is_some());

    *file.lock().unwrap() = long_term_file();
    let fresh = (config.reload_settings)();
    assert_eq!(fresh.retention, RetentionPolicy::preset(Preset::LongTerm));
    assert_eq!(*ctx.settings_fault.read().unwrap(), None);
}

#[test]
fn a_file_read_at_the_start_leaves_no_fault() {
    let ctx = RunContext::from_read(long_term_file(), Vec::new());
    assert_eq!(*ctx.settings_fault.read().unwrap(), None);
    assert_eq!(
        ctx.settings.read().unwrap().retention,
        RetentionPolicy::preset(Preset::LongTerm)
    );
}

/// The fault goes only once the settings of the file are in force: a maintenance due in between
/// must not purge with the defaults.
#[test]
fn a_reload_stores_the_settings_before_it_clears_the_fault() {
    let file: FileState = Arc::new(Mutex::new(long_term_file()));
    let reader_file = file.clone();
    let ctx = RunContext::from_read(damaged_file(), Vec::new())
        .with_settings_reader(Arc::new(move || reader_file.lock().unwrap().clone()));
    let config = ctx.ipc_config();
    let _ = (config.reload_settings)();
    // The server stores what the closure returns only after it returns.
    assert_eq!(*ctx.settings_fault.read().unwrap(), None);
    assert_eq!(
        ctx.settings.read().unwrap().retention,
        RetentionPolicy::preset(Preset::LongTerm),
        "the fault was cleared while the defaults were in force"
    );
}
