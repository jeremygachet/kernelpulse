//! Batched history writes of the collector (W4): the write buffer, the six flush triggers, the
//! failure policy, the exposed state and the stop path.
//!
//! The clock is injected (the timestamp of the snapshot): no test depends on the real time,
//! except the bounded waits, which only check an upper bound.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kernelpulse_collector::flush::{FlushHandle, write_bisecting};
use kernelpulse_collector::notify::Notifier;
use kernelpulse_collector::run::{Collector, RunContext, SnapshotSource, run_with};
use kernelpulse_core::config::Settings;
use kernelpulse_core::history::buffer::{Batch, PendingRow};
use kernelpulse_core::history::store::Store;
use kernelpulse_core::history::store::persist::ProcessRow;
use kernelpulse_core::ipc::WriteControl;
use kernelpulse_core::model::{ProcInfo, ProcState, Snapshot, SystemStats};
use kernelpulse_core::platform::session_end::{SESSION_END_WAIT, on_session_end};
use kernelpulse_core::platform::shutdown::{mark_complete, wait_complete, wait_until_set};

const BASE_WALL: f64 = 1_700_000_000.0;

/// Clock that only moves when the test says so.
#[derive(Clone)]
struct TestClock(Arc<AtomicU64>);

impl TestClock {
    fn new() -> Self {
        Self(Arc::new(AtomicU64::new(0f64.to_bits())))
    }

    fn advance(&self, secs: f64) {
        let now = self.elapsed();
        self.0.store((now + secs).to_bits(), Ordering::SeqCst);
    }

    fn elapsed(&self) -> f64 {
        f64::from_bits(self.0.load(Ordering::SeqCst))
    }

    fn now(&self) -> f64 {
        BASE_WALL + self.elapsed()
    }
}

fn process(pid: u32, name: &str) -> ProcInfo {
    ProcInfo {
        pid,
        ppid: None,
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
    }
}

/// Quiet process list that never reads the machine: the collector's own process (the status
/// reads it), two idle ones, plus whatever the test adds to `extra`.
struct FixedSource {
    clock: TestClock,
    extra: Arc<Mutex<Vec<ProcInfo>>>,
}

impl FixedSource {
    fn base() -> Vec<ProcInfo> {
        vec![
            process(std::process::id(), "collector-fixture"),
            process(900_001, "fixture-a"),
            process(900_002, "fixture-b"),
        ]
    }
}

impl SnapshotSource for FixedSource {
    fn sample(&mut self) -> Snapshot {
        let mut processes = Self::base();
        processes.extend(self.extra.lock().unwrap().iter().cloned());
        let system = SystemStats {
            ts: self.clock.now(),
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

/// Records the notifications instead of showing them.
#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<String>>>);

impl Notifier for Recorder {
    fn send(&self, title: &str, body: &str) -> anyhow::Result<()> {
        self.0.lock().unwrap().push(format!("{title}: {body}"));
        Ok(())
    }
}

struct Rig {
    collector: Collector,
    ctx: RunContext,
    clock: TestClock,
    extra: Arc<Mutex<Vec<ProcInfo>>>,
    notes: Recorder,
    db: PathBuf,
    _dir: tempfile::TempDir,
}

impl Rig {
    fn new(settings: Settings) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("history.sqlite3");
        let clock = TestClock::new();
        let extra = Arc::new(Mutex::new(Vec::new()));
        let source = FixedSource {
            clock: clock.clone(),
            extra: extra.clone(),
        };
        let ctx = RunContext::new(settings, Vec::new());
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
        let mut collector = Collector::new(ctx, db.clone(), source);
        collector.disable_executable_watch();
        let notes = Recorder::default();
        collector.set_notifier(Box::new(notes.clone()));
        Self {
            collector,
            ctx: observer,
            clock,
            extra,
            notes,
            db,
            _dir: dir,
        }
    }

    fn with_interval(secs: u32) -> Self {
        Self::new(Settings {
            flush_interval_secs: secs,
            ..Settings::default()
        })
    }

    /// Advances the clock by `secs` and runs one cycle.
    fn step(&mut self, secs: f64) {
        self.clock.advance(secs);
        self.collector.cycle();
    }

    /// Runs cycles of `secs` until the clock reaches `until` (seconds since the start).
    fn run_until(&mut self, until: f64, secs: f64) {
        while self.clock.elapsed() + secs <= until + 1e-9 {
            self.step(secs);
        }
    }

    fn count(&self, sql: &str) -> u64 {
        count(&self.db, sql)
    }

    fn system_rows(&self) -> u64 {
        self.count("SELECT COUNT(*) FROM system_samples")
    }

    fn process_rows(&self) -> u64 {
        self.count("SELECT COUNT(*) FROM process_samples")
    }

    fn process_writes(&self) -> u64 {
        self.count("SELECT COUNT(DISTINCT ts) FROM process_samples")
    }

    fn store_error(&self) -> Option<String> {
        self.ctx.live.read().unwrap().status.store_error.clone()
    }

    fn store_bytes(&self) -> u64 {
        self.ctx.live.read().unwrap().status.store_bytes
    }

    fn attempts(&self) -> u64 {
        self.ctx.flush.write_attempts()
    }

    fn buffered(&self) -> usize {
        self.ctx.flush.buffer().len()
    }

    /// Adds `n` new processes (pids from `first_pid`), each one a `Started` event.
    fn spawn_processes(&self, first_pid: u32, n: u32) {
        let mut extra = self.extra.lock().unwrap();
        for pid in first_pid..first_pid + n {
            extra.push(process(pid, "flood"));
        }
    }

    fn set_interval(&self, secs: u32) {
        self.ctx.settings.write().unwrap().flush_interval_secs = secs;
    }
}

fn count(db: &Path, sql: &str) -> u64 {
    let conn = rusqlite::Connection::open(db).unwrap();
    conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap() as u64
}

/// Renames a table of the database behind the collector, which makes the writes to it fail.
fn rename_table(db: &Path, from: &str, to: &str) {
    let conn = rusqlite::Connection::open(db).unwrap();
    conn.execute_batch(&format!("ALTER TABLE {from} RENAME TO {to}"))
        .unwrap();
}

#[test]
fn nothing_written_before_interval() {
    let mut rig = Rig::new(Settings::default());
    // 55 s of 5 s cycles: before the interval (300 s) and before the first maintenance (60 s).
    rig.run_until(55.0, 5.0);
    assert_eq!(
        rig.system_rows(),
        0,
        "no system row reaches the database yet"
    );
    assert_eq!(
        rig.process_rows(),
        0,
        "no process row reaches the database yet"
    );
    assert_eq!(rig.attempts(), 0, "no write was even tried");
    assert!(rig.buffered() > 0, "the rows wait in the buffer");
}

#[test]
fn flush_after_interval_writes_one_transaction() {
    let mut rig = Rig::with_interval(30);
    // First cycle at 5 s: the interval runs from there.
    rig.run_until(30.0, 5.0);
    assert_eq!(rig.system_rows(), 0);
    assert_eq!(rig.attempts(), 0);
    rig.step(5.0); // 35 s: 30 s since the first cycle
    assert_eq!(rig.attempts(), 1, "one write, one transaction");
    assert_eq!(rig.system_rows(), 4, "system rows of 5, 15, 25 and 35 s");
    assert_eq!(rig.process_writes(), 1, "the process window of 30 s");
    assert_eq!(rig.buffered(), 0, "the buffer is empty after the write");
}

#[test]
fn cap_triggers_flush() {
    let mut rig = Rig::new(Settings {
        flush_max_rows: 500,
        ..Settings::default()
    });
    rig.step(5.0);
    // 450 new processes in one cycle: 450 events, past 80 % of the 500-row cap.
    rig.spawn_processes(100_000, 450);
    rig.step(5.0);
    assert_eq!(
        rig.attempts(),
        1,
        "the cap forces a write long before the interval"
    );
    assert!(rig.count("SELECT COUNT(*) FROM process_events") >= 450);
    assert_eq!(
        rig.ctx.flush.pending_info().dropped_total,
        0,
        "nothing dropped"
    );
}

#[test]
fn shutdown_flushes_pending() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    let clock = TestClock::new();
    let source = FixedSource {
        clock: clock.clone(),
        extra: Arc::new(Mutex::new(Vec::new())),
    };
    let ctx = RunContext::new(Settings::default(), Vec::new());
    ctx.cadence.store(500, Ordering::SeqCst);
    let live = ctx.live.clone();
    let shutdown = ctx.shutdown.clone();
    let loop_thread = {
        let db = db.clone();
        std::thread::spawn(move || run_with(ctx, db, source))
    };
    // Wait for a first cycle (the clock does not move: the timestamps are all the same).
    let deadline = Instant::now() + Duration::from_secs(30);
    while live.read().unwrap().status.last_sample_ts == 0.0 {
        assert!(Instant::now() < deadline, "the loop never sampled");
        std::thread::sleep(Duration::from_millis(20));
    }
    clock.advance(5.0);
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM system_samples"),
        0,
        "the interval (300 s) is far: nothing is written yet"
    );
    shutdown.store(true, Ordering::SeqCst);
    loop_thread.join().unwrap().unwrap();
    assert!(
        count(&db, "SELECT COUNT(*) FROM system_samples") >= 1,
        "the clean stop writes what was pending"
    );
    assert!(count(&db, "SELECT COUNT(*) FROM process_samples") >= 1);
}

#[test]
fn maintenance_flushes_first() {
    let mut rig = Rig::new(Settings::default());
    rig.run_until(10.0, 5.0);
    assert_eq!(rig.system_rows(), 0);
    // "Maintenance now": the buffer is written before the maintenance runs.
    rig.ctx.maintenance_now.store(true, Ordering::SeqCst);
    rig.step(5.0);
    assert_eq!(
        rig.system_rows(),
        2,
        "system rows of 5 and 15 s, written first"
    );
    assert_eq!(
        rig.ctx.live.read().unwrap().status.last_maintenance_ts,
        Some(BASE_WALL + 15.0)
    );
    assert_eq!(rig.buffered(), 0);

    // The first maintenance after the start (60 s after the first cycle) also writes first.
    let mut rig = Rig::new(Settings::default());
    rig.run_until(60.0, 5.0);
    assert_eq!(rig.system_rows(), 0);
    assert_eq!(
        rig.ctx.live.read().unwrap().status.last_maintenance_ts,
        None
    );
    rig.step(5.0); // 65 s
    assert_eq!(
        rig.ctx.live.read().unwrap().status.last_maintenance_ts,
        Some(BASE_WALL + 65.0)
    );
    assert_eq!(rig.system_rows(), 7, "every system row up to 65 s");
    assert_eq!(rig.buffered(), 0);
}

#[test]
fn time_gap_flushes_before_resuming() {
    let mut rig = Rig::new(Settings::default());
    rig.run_until(10.0, 5.0);
    // The machine slept for 40 s (more than three cycles and than 30 s).
    rig.step(40.0); // 50 s
    let resumed = BASE_WALL + 50.0;
    assert_eq!(rig.attempts(), 1, "one write at the resumption");
    assert_eq!(
        rig.count(&format!(
            "SELECT COUNT(*) FROM system_samples WHERE ts < {resumed}"
        )),
        1,
        "the row from before the gap is written"
    );
    assert_eq!(
        rig.count(&format!(
            "SELECT COUNT(*) FROM system_samples WHERE ts >= {resumed}"
        )),
        0,
        "the rows after the gap are not part of that write"
    );
    assert_eq!(
        rig.process_writes(),
        1,
        "the process window cut by the gap is written"
    );
    assert!(
        rig.buffered() > 0,
        "the new samples wait for the next write"
    );
}

#[test]
fn failed_write_keeps_buffer_and_retries() {
    let mut rig = Rig::with_interval(30);
    rig.step(5.0);
    rename_table(&rig.db, "system_samples", "system_samples_away");
    rig.run_until(35.0, 5.0);
    assert_eq!(rig.attempts(), 1, "the write was tried at 35 s");
    assert!(rig.store_error().is_some(), "the failure is reported");
    assert_eq!(rig.process_rows(), 0, "a failed batch writes nothing");
    let kept = rig.buffered();
    assert!(kept > 0, "the rows are kept in the buffer");
    assert!(rig.ctx.flush.pending_info().last_error.is_some());

    rename_table(&rig.db, "system_samples_away", "system_samples");
    rig.step(5.0); // 40 s: too early for another try
    assert_eq!(rig.attempts(), 1);
    rig.step(5.0); // 45 s: 10 s after the failure
    assert_eq!(rig.attempts(), 2, "the write is tried again");
    assert_eq!(rig.store_error(), None, "the success clears the error");
    assert_eq!(rig.buffered(), 0);
    assert_eq!(
        rig.count(&format!(
            "SELECT COUNT(*) FROM system_samples WHERE ts = {}",
            BASE_WALL + 5.0
        )),
        1,
        "the oldest kept row is written"
    );
    assert_eq!(rig.ctx.flush.pending_info().last_error, None);
}

#[test]
fn cap_overflow_drops_oldest_and_reports() {
    let mut rig = Rig::new(Settings {
        flush_max_rows: 500,
        ..Settings::default()
    });
    rig.step(5.0);
    rename_table(&rig.db, "system_samples", "system_samples_away");
    // Writes fail: the buffer cannot be emptied while 300 new processes arrive every cycle.
    for i in 0..4 {
        rig.spawn_processes(100_000 + i * 1000, 300);
        rig.step(5.0);
    }
    let info = rig.ctx.flush.pending_info();
    assert!(
        info.rows <= 500,
        "the buffer stays under its cap: {}",
        info.rows
    );
    assert!(info.dropped_total >= 400, "dropped {}", info.dropped_total);
    assert!(
        info.since_ts > BASE_WALL + 5.0,
        "the oldest rows (first cycle) were the ones dropped"
    );
    let error = rig.store_error().expect("the loss is reported");
    assert!(error.contains("dropped"), "{error}");
}

#[test]
fn interval_change_takes_effect_without_restart() {
    let mut rig = Rig::new(Settings::default());
    rig.run_until(30.0, 5.0);
    assert_eq!(rig.attempts(), 0);
    rig.set_interval(30);
    rig.step(5.0); // 35 s: 30 s since the first cycle
    assert_eq!(rig.attempts(), 1, "the new interval is used at once");
    assert!(rig.system_rows() > 0);
}

#[test]
fn notifications_are_not_delayed() {
    let mut rig = Rig::new(Settings::default());
    // Past the five minutes of grace that follow the start of the collector.
    rig.run_until(310.0, 5.0);
    // 6 GiB of 8 GiB: a critical memory hog from the next sample.
    let mut hog = process(900_100, "memory-hog");
    hog.mem = 6 << 30;
    rig.extra.lock().unwrap().push(hog);
    rig.step(5.0);
    assert!(
        !rig.notes.0.lock().unwrap().is_empty(),
        "the notification is sent in the cycle that found the anomaly"
    );
    assert!(
        !rig.ctx.live.read().unwrap().anomalies.is_empty(),
        "the alert feed has it at once"
    );
    assert_eq!(
        rig.count("SELECT COUNT(*) FROM anomalies"),
        0,
        "while the database does not have it yet"
    );
}

#[test]
fn size_bytes_computed_only_after_flush() {
    let mut rig = Rig::with_interval(30);
    rig.step(5.0);
    let before = rig.store_bytes();
    assert!(before > 0);
    // Someone else grows the database by 1 MiB.
    let conn = rusqlite::Connection::open(&rig.db).unwrap();
    conn.execute_batch(
        "CREATE TABLE padding (x BLOB); INSERT INTO padding VALUES (zeroblob(1048576));",
    )
    .unwrap();
    drop(conn);
    // System rows are due at 15 and 25 s, but nothing is written: the size is not read again.
    rig.run_until(30.0, 5.0);
    assert_eq!(
        rig.store_bytes(),
        before,
        "no size computation without a write"
    );
    rig.step(5.0); // 35 s: write
    assert!(
        rig.store_bytes() > before + 1_000_000,
        "the size is read after the write: {} vs {before}",
        rig.store_bytes()
    );
}

#[test]
fn buffered_rows_are_redacted_before_push() {
    let mut rig = Rig::new(Settings::default());
    rig.step(5.0);
    let mut leaky = process(900_200, "leaky");
    leaky.cmd = vec![
        "leaky".into(),
        "--password=hunter2".into(),
        "x".repeat(10_000),
    ];
    rig.extra.lock().unwrap().push(leaky);
    rig.step(5.0);
    let batch = rig.ctx.flush.buffer().drain();
    let started: Vec<_> = batch
        .rows
        .iter()
        .filter_map(|r| match r {
            PendingRow::Event(e) if e.pid == 900_200 => Some(e.cmd.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(started.len(), 1, "the start of the process is buffered");
    assert!(!started[0].contains("hunter2"), "{}", &started[0][..80]);
    assert!(
        started[0].len() <= kernelpulse_core::redact::MAX_PERSISTED_CMDLINE,
        "capped at 4 KiB: {} bytes",
        started[0].len()
    );
}

#[test]
fn failed_write_retry_is_throttled_to_10s() {
    let mut rig = Rig::with_interval(30);
    rig.ctx.cadence.store(1000, Ordering::SeqCst);
    rig.step(1.0);
    rename_table(&rig.db, "system_samples", "system_samples_away");
    let mut tries: Vec<f64> = Vec::new();
    let mut seen = rig.attempts();
    for _ in 0..90 {
        rig.step(1.0);
        if rig.attempts() > seen {
            seen = rig.attempts();
            tries.push(rig.clock.elapsed());
        }
    }
    assert!(tries.len() >= 3, "the write is tried again: {tries:?}");
    for pair in tries.windows(2) {
        assert!(
            pair[1] - pair[0] >= 10.0 - 1e-9,
            "two tries less than 10 s apart: {tries:?}"
        );
    }
    assert!(
        tries.len() <= 9,
        "at most one try per 10 s over 90 s: {tries:?}"
    );
}

#[test]
fn dropped_rows_are_reported_in_store_error() {
    let mut rig = Rig::new(Settings {
        flush_max_rows: 500,
        ..Settings::default()
    });
    rig.step(5.0);
    assert_eq!(rig.store_error(), None);
    rename_table(&rig.db, "system_samples", "system_samples_away");
    for i in 0..3 {
        rig.spawn_processes(200_000 + i * 1000, 300);
        rig.step(5.0);
    }
    let dropped = rig.ctx.flush.pending_info().dropped_total;
    assert!(dropped > 0);
    let error = rig.store_error().expect("reported");
    assert!(
        error.contains(&format!("{dropped} ")) && error.contains("dropped"),
        "the count is in the status: {error}"
    );

    // Once writes work again, the loss stays reported: it happened.
    rename_table(&rig.db, "system_samples_away", "system_samples");
    rig.extra.lock().unwrap().clear();
    rig.ctx.maintenance_now.store(true, Ordering::SeqCst);
    rig.step(10.0);
    assert_eq!(rig.buffered(), 0, "the buffer was written");
    let error = rig.store_error().expect("still reported");
    assert!(error.contains("dropped"), "{error}");
}

#[test]
fn default_interval_is_300_seconds() {
    assert_eq!(Settings::default().flush_interval_secs, 300);
    let handle = FlushHandle::new(&Settings::default());
    assert_eq!(handle.buffer().interval_secs(), 300.0);
    let mut rig = Rig::new(Settings::default());
    rig.step(5.0);
    assert_eq!(
        rig.ctx.flush.pending_info().next_flush_ts,
        BASE_WALL + 5.0 + 300.0,
        "the first write is planned 300 s after the first cycle"
    );
}

#[test]
fn existing_cadence_tests_still_pass() {
    // T04's `process_rows_written_every_30s_not_every_cycle`: the rows reach the buffer at the
    // same cadences (system every 10 s, processes every 30 s), whatever is already written.
    let mut rig = Rig::new(Settings::default());
    rig.run_until(300.0, 5.0);
    let batch = rig.ctx.flush.buffer().drain();
    let buffered_system = batch
        .rows
        .iter()
        .filter(|r| matches!(r, PendingRow::System(_)))
        .count() as u64;
    let buffered_windows = batch
        .rows
        .iter()
        .filter(|r| matches!(r, PendingRow::Processes { .. }))
        .count() as u64;
    assert_eq!(
        rig.system_rows() + buffered_system,
        30,
        "one system row every 10 s"
    );
    assert_eq!(
        rig.process_writes() + buffered_windows,
        10,
        "one process window every 30 s"
    );
}

#[test]
fn flush_interval_longer_than_maintenance_cadence_is_honoured() {
    // W7: the maintenance runs every hour (the longest write interval), so the 15 min and
    // 1 h intervals are checked.
    for interval in [900, 3_600] {
        let mut rig = Rig::with_interval(interval);
        let mut writes = Vec::new();
        let mut maintenances = Vec::new();
        let mut seen = 0;
        let mut last_maintenance = None;
        while rig.clock.elapsed() < 8_000.0 {
            rig.step(5.0);
            if rig.attempts() > seen {
                seen = rig.attempts();
                writes.push(rig.clock.elapsed());
            }
            let m = rig.ctx.live.read().unwrap().status.last_maintenance_ts;
            if m != last_maintenance {
                last_maintenance = m;
                maintenances.push(rig.clock.elapsed());
            }
        }
        // The first maintenance (60 s after the first cycle) writes first; afterwards one write
        // per interval, and the periodic maintenance follows the writes, once an hour, instead
        // of forcing one of its own.
        let expected: Vec<f64> = (0..)
            .map(|k| 65.0 + f64::from(interval * k))
            .take_while(|&t| t < 8_000.0)
            .collect();
        assert_eq!(writes, expected, "interval {interval} s");
        assert_eq!(
            maintenances,
            vec![65.0, 3_665.0, 7_265.0],
            "interval {interval} s"
        );
    }
}

#[test]
fn flush_interval_longer_than_maintenance_cadence_is_honoured_with_jittered_cycles() {
    // Real cycles land a few milliseconds short of the 5 s cadence, so a write fires up to
    // half a cycle before its interval is exactly over. The periodic maintenance must still
    // follow that write instead of waiting for the next one. W7: a slow cycle (60 s, set by
    // hand) with the 30 s preset writes once a cycle; the maintenance must still wait its hour.
    for (interval, step) in [(300, 4.98_f64), (900, 4.98), (900, 4.998), (30, 60.0)] {
        let mut rig = Rig::with_interval(interval);
        rig.ctx
            .cadence
            .store((step * 1000.0).round() as u32, Ordering::SeqCst);
        let mut writes = Vec::new();
        let mut maintenances = Vec::new();
        let mut seen = 0;
        let mut last_maintenance = None;
        while rig.clock.elapsed() < 11_000.0 {
            rig.step(step);
            if rig.attempts() > seen {
                seen = rig.attempts();
                writes.push(rig.clock.elapsed());
            }
            let m = rig.ctx.live.read().unwrap().status.last_maintenance_ts;
            if m != last_maintenance {
                last_maintenance = m;
                maintenances.push(rig.clock.elapsed());
            }
        }
        let case = format!("interval {interval} s, cycle {step} s: maintenances {maintenances:?}");
        assert!(maintenances.len() >= 4, "{case}");
        for m in &maintenances {
            assert!(
                writes.contains(m),
                "{case}: maintenance at {m} without a write"
            );
        }
        // W7: hourly. Each write of the hour may come up to half a cycle early, so the write
        // that carries the maintenance may be that much early too (12 writes at 5 min), plus
        // one cycle of rounding; never a whole write early.
        let every = f64::from(interval.max(3_600));
        let write_every = f64::from(interval).max(step);
        let writes = every / write_every;
        for pair in maintenances.windows(2) {
            let gap = pair[1] - pair[0];
            assert!(
                (gap - every).abs() <= writes * step / 2.0 + step + 1e-9,
                "{case}: gap {gap} instead of {every}"
            );
            assert!(
                gap >= every - write_every,
                "{case}: gap {gap}, a whole write early"
            );
        }
    }
}

#[test]
fn poisoned_row_is_dropped_and_rest_is_written() {
    // Straight to the database: a NaN binds as NULL and breaks a NOT NULL constraint.
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    let mut store = Store::open(&db).unwrap();
    let system = |ts: f64, cpu: f32| {
        PendingRow::System(SystemStats {
            ts,
            cpu_total: cpu,
            ..SystemStats::default()
        })
    };
    let row = |pid: u32, cpu: f32| ProcessRow {
        pid,
        name: format!("p{pid}"),
        cpu,
        mem: 1,
        read_bps: 0.0,
        write_bps: 0.0,
    };
    let batch = Batch {
        rows: vec![
            system(1.0, 1.0),
            system(2.0, f32::NAN),
            system(3.0, 3.0),
            PendingRow::Processes {
                ts: 4.0,
                rows: vec![row(1, 1.0), row(2, f32::NAN), row(3, 3.0), row(4, 4.0)],
            },
            system(5.0, 5.0),
        ],
    };
    let outcome = write_bisecting(&mut store, batch);
    assert_eq!(outcome.rows_dropped, 2, "the two poisoned rows only");
    assert_eq!(outcome.rows_written, 6);
    assert!(outcome.error.is_none(), "{:?}", outcome.error);
    assert!(outcome.kept.is_empty());
    drop(store);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM system_samples"), 3);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM process_samples"), 3);

    // Through the collector: a process whose CPU is NaN loses its own row, not the window.
    let mut rig = Rig::with_interval(30);
    let mut broken = process(900_300, "broken");
    broken.cpu = f32::NAN;
    rig.extra.lock().unwrap().push(broken);
    rig.run_until(35.0, 5.0);
    assert_eq!(rig.attempts(), 1);
    assert_eq!(
        rig.process_rows(),
        3,
        "the three other processes are written"
    );
    assert_eq!(rig.ctx.flush.pending_info().dropped_total, 1);
}

#[test]
fn finish_flushes_buffer_for_once_mode() {
    // `--once` is one cycle then `finish`: the sample must reach the database.
    let mut rig = Rig::new(Settings::default());
    rig.step(5.0);
    assert_eq!(rig.system_rows(), 0);
    rig.collector.finish();
    assert_eq!(rig.system_rows(), 1);
    assert_eq!(rig.process_writes(), 1, "the partial process window too");
    assert_eq!(rig.buffered(), 0);
}

thread_local! {
    static CAPTURED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Keeps the log lines of the thread that emits them (tests run in parallel).
struct ThreadCapture;

impl log::Log for ThreadCapture {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            CAPTURED.with(|c| c.borrow_mut().push(record.args().to_string()));
        }
    }

    fn flush(&self) {}
}

static CAPTURE: ThreadCapture = ThreadCapture;

#[test]
fn flush_is_logged_with_row_count() {
    let _ = log::set_logger(&CAPTURE);
    log::set_max_level(log::LevelFilter::Info);
    CAPTURED.with(|c| c.borrow_mut().clear());

    let mut rig = Rig::with_interval(30);
    rig.run_until(35.0, 5.0);
    let total = rig.system_rows() + rig.process_rows();
    let lines: Vec<String> = CAPTURED.with(|c| {
        c.borrow()
            .iter()
            .filter(|l| l.contains("history write:"))
            .cloned()
            .collect()
    });
    assert_eq!(lines.len(), 1, "one log line per write: {lines:?}");
    assert!(
        lines[0].contains(&format!("{total} rows")),
        "the line gives the row count ({total}): {}",
        lines[0]
    );
}

#[test]
fn session_end_waits_for_flush_completion() {
    // The hidden window of Windows asks the loop to stop, then holds the system back until
    // the flush is done, never longer than the time Windows gives (about 5 s).
    assert!(SESSION_END_WAIT <= Duration::from_secs(4));

    let stop = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    // The collector loop: sees the stop, flushes for a while, says it is done.
    let worker = {
        let (stop, done) = (stop.clone(), done.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(150));
            done.store(true, Ordering::Release);
        })
    };
    let started = Instant::now();
    let completed = on_session_end(&stop, |timeout| wait_until_set(&done, timeout));
    assert!(completed, "the handler returns once the flush is done");
    assert!(started.elapsed() >= Duration::from_millis(150), "it waited");
    assert!(started.elapsed() < Duration::from_secs(3), "but not longer");
    worker.join().unwrap();

    // A flush that never ends does not hold the system back forever.
    let never = AtomicBool::new(false);
    let started = Instant::now();
    assert!(!wait_until_set(&never, Duration::from_millis(100)));
    let waited = started.elapsed();
    assert!(waited >= Duration::from_millis(100) && waited < Duration::from_secs(2));

    // The shared completion flag of the process: `mark_complete` releases `wait_complete`.
    assert!(!wait_complete(Duration::from_millis(20)));
    let marker = std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(50));
        mark_complete();
    });
    let started = Instant::now();
    assert!(wait_complete(Duration::from_secs(4)));
    assert!(started.elapsed() < Duration::from_secs(2));
    marker.join().unwrap();
}

#[test]
fn flush_request_waits_boundedly() {
    // No collector loop serves the request: the wait ends on its own.
    let handle = FlushHandle::new(&Settings::default());
    let started = Instant::now();
    assert!(handle.flush_now_within(Duration::from_millis(200)).is_err());
    assert!(started.elapsed() < Duration::from_secs(2));

    // A loop that runs serves it at its next cycle, through the `WriteControl` of the IPC.
    let mut rig = Rig::new(Settings::default());
    rig.step(5.0);
    let control: Arc<dyn WriteControl> = rig.ctx.flush.clone();
    let asker = std::thread::spawn(move || control.flush_now());
    let deadline = Instant::now() + Duration::from_secs(20);
    while !asker.is_finished() {
        assert!(Instant::now() < deadline, "the request was never answered");
        rig.step(5.0);
        std::thread::sleep(Duration::from_millis(10));
    }
    let report = asker.join().unwrap().expect("the write worked");
    assert!(report.rows_written > 0);
    assert!(rig.system_rows() > 0);
    assert_eq!(rig.buffered(), 0);
}
