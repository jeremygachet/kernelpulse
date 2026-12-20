//! The collector builds the usual ranges of the programs from its history and lowers the
//! alerts that stay within them: wiring of the local analysis, over a leak that grows steadily.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kernelpulse_collector::run::{Collector, RunContext, SnapshotSource};
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::config::Settings;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::model::{ProcInfo, ProcState, Snapshot, SystemStats};

const BASE_WALL: f64 = 1_700_000_000.0;
const MIB: u64 = 1 << 20;
/// One cycle every five seconds of the test clock.
const CYCLE_SECS: f64 = 5.0;
/// Cycles of ten minutes: a first build after a minute, a leak seen after four.
const CYCLES: u32 = 120;

/// A program whose memory grows by 10 MiB a minute, from 200 MiB.
struct Leaker {
    cycle: Arc<AtomicU64>,
}

impl SnapshotSource for Leaker {
    fn sample(&mut self) -> Snapshot {
        let i = self.cycle.fetch_add(1, Ordering::SeqCst);
        let process = |pid: u32, name: &str, mem: u64| ProcInfo {
            pid,
            ppid: Some(1),
            name: name.into(),
            exe: None,
            cmd: vec![name.into()],
            user: Some("fixture".into()),
            state: ProcState::Sleeping,
            cpu: 0.1,
            mem,
            vmem: mem,
            threads: Some(1),
            read_bps: 0.0,
            write_bps: 0.0,
            start_time: BASE_WALL as u64 - 3600,
            run_time: 3600,
            nice: None,
        };
        let processes = vec![
            process(std::process::id(), "collector-fixture", 4 * MIB),
            process(900_001, "leaker", (200 + i * 10 / 12) * MIB),
        ];
        Snapshot {
            system: SystemStats {
                ts: BASE_WALL + i as f64 * CYCLE_SECS,
                mem_total: 64 << 30,
                mem_used: 1 << 30,
                mem_available: 63 << 30,
                proc_count: processes.len(),
                thread_count: processes.len(),
                ..SystemStats::default()
            },
            processes,
            extras: Default::default(),
        }
    }
}

/// `minutes` minute rows of "leaker" in the history, weighing `mem_mib` MiB each.
fn seed_history(db: &Path, minutes: i64, mem_mib: u64) {
    drop(Store::open(db).expect("creates the schema"));
    let mut conn = rusqlite::Connection::open(db).expect("open");
    let tx = conn.transaction().expect("tx");
    for i in 0..minutes {
        tx.execute(
            "INSERT INTO process_minute (ts, name, n, avg_cpu, max_cpu, avg_mem, max_mem, \
             avg_read_bps, max_read_bps, avg_write_bps, max_write_bps, instances) \
             VALUES (?1, 'leaker', 2, 1.0, 1.0, ?2, ?2, 0, 0, 0, 0, 1)",
            rusqlite::params![BASE_WALL as i64 - 86_400 + i * 60, (mem_mib * MIB) as f64],
        )
        .expect("insert");
    }
    tx.commit().expect("commit");
}

/// `cycles` cycles, each followed by the turns the loop gives the background tasks until they
/// have nothing left to do (the loop does this in the sleeps between two cycles).
fn run_cycles(collector: &mut Collector, cycles: u32) {
    for _ in 0..cycles {
        collector.cycle();
        while collector.advance_jobs() {}
    }
}

/// The leak alert the collector shows after ten minutes, if it raised one.
fn leak_after_ten_minutes(db: &Path, settings: Settings) -> Option<Anomaly> {
    let ctx = RunContext::new(settings, vec![]);
    let live = ctx.live.clone();
    let cycle = Arc::new(AtomicU64::new(0));
    let mut collector = Collector::new(ctx, db.to_path_buf(), Leaker { cycle });
    collector.disable_executable_watch();
    run_cycles(&mut collector, CYCLES);
    let state = live.read().unwrap();
    state
        .anomalies
        .iter()
        .find(|a| a.kind == AnomalyKind::MemoryLeak)
        .cloned()
}

#[test]
fn a_leak_within_the_usual_memory_is_lowered_by_the_collector() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    seed_history(&db, 1_000, 1_500);
    let leak = leak_after_ten_minutes(&db, Settings::default()).expect("a leak alert");
    assert_eq!(leak.severity, Severity::Info);
    assert!(leak.is_lowered_by_triage());
}

#[test]
fn without_enough_history_the_leak_stays_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    seed_history(&db, 100, 1_500);
    let leak = leak_after_ten_minutes(&db, Settings::default()).expect("a leak alert");
    assert_eq!(leak.severity, Severity::Warning);
}

#[test]
fn a_leak_above_the_usual_memory_stays_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    seed_history(&db, 1_000, 100);
    let leak = leak_after_ten_minutes(&db, Settings::default()).expect("a leak alert");
    assert_eq!(leak.severity, Severity::Warning);
}

#[test]
fn nothing_is_built_or_lowered_while_the_analysis_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    seed_history(&db, 1_000, 1_500);
    for (enabled, triage) in [(false, true), (true, false)] {
        let mut settings = Settings::default();
        settings.insights.enabled = enabled;
        settings.insights.triage = triage;
        let leak = leak_after_ten_minutes(&db, settings).expect("a leak alert");
        assert_eq!(
            leak.severity,
            Severity::Warning,
            "enabled {enabled}, triage {triage}"
        );
    }
}

/// A collector on `db` that has run `cycles` cycles of the leaker, and the shared tasks.
fn collector_after(
    db: &Path,
    settings: Settings,
    cycles: u32,
) -> (Collector, Arc<kernelpulse_core::jobs::JobHost>) {
    let ctx = RunContext::new(settings, vec![]);
    let cycle = Arc::new(AtomicU64::new(0));
    let mut collector = Collector::new(ctx, db.to_path_buf(), Leaker { cycle });
    collector.disable_executable_watch();
    run_cycles(&mut collector, cycles);
    let host = collector.jobs();
    (collector, host)
}

#[test]
fn the_refresh_is_a_task_in_the_list_created_after_the_first_minute() {
    use kernelpulse_core::ipc::server::JobsAccess;
    use kernelpulse_core::jobs::{JobKind, JobState};
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    seed_history(&db, 1_000, 1_500);
    // Eleven cycles of five seconds: the first minute is not over.
    let (_, host) = collector_after(&db, Settings::default(), 11);
    assert!(host.list().is_empty(), "{:?}", host.list());
    let (_, host) = collector_after(&db, Settings::default(), 30);
    let list = host.list();
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].kind, JobKind::BaselineRefresh);
    assert_eq!(list[0].state, JobState::Done);
}

#[test]
fn a_suspended_refresh_leaves_the_set_alone_until_it_goes_on() {
    use kernelpulse_core::ipc::server::JobsAccess;
    use kernelpulse_core::jobs::{JobAction, JobState};
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    seed_history(&db, 1_000, 1_500);
    let ctx = RunContext::new(Settings::default(), vec![]);
    let cycle = Arc::new(AtomicU64::new(0));
    let mut collector = Collector::new(ctx, db.clone(), Leaker { cycle });
    collector.disable_executable_watch();
    let host = collector.jobs();
    // The task is created at the first cycle after the minute; suspend it before it runs.
    for _ in 0..13 {
        collector.cycle();
    }
    let id = host.list()[0].id;
    host.control(id, JobAction::Suspend).unwrap();
    for _ in 0..10 {
        collector.cycle();
        assert!(!collector.advance_jobs(), "a suspended task does not step");
    }
    assert_eq!(host.list()[0].state, JobState::Suspended);
    assert!(
        collector.usual().is_empty(),
        "no set before the end of a build"
    );
    host.control(id, JobAction::Resume).unwrap();
    while collector.advance_jobs() {}
    collector.cycle();
    assert_eq!(host.list()[0].state, JobState::Done);
    assert!(collector.usual().get("leaker").is_some());
}

#[test]
fn no_refresh_is_created_while_the_analysis_is_off() {
    use kernelpulse_core::ipc::server::JobsAccess;
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    seed_history(&db, 1_000, 1_500);
    let mut settings = Settings::default();
    settings.insights.enabled = false;
    let (collector, host) = collector_after(&db, settings, 40);
    assert!(host.list().is_empty(), "{:?}", host.list());
    assert!(collector.usual().is_empty());
}

#[test]
fn the_refresh_starts_when_the_analysis_is_switched_on_while_running() {
    use kernelpulse_core::ipc::server::JobsAccess;
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    seed_history(&db, 1_000, 1_500);
    let mut settings = Settings::default();
    settings.insights.enabled = false;
    let ctx = RunContext::new(settings, vec![]);
    let live_settings = ctx.settings.clone();
    let cycle = Arc::new(AtomicU64::new(0));
    let mut collector = Collector::new(ctx, db, Leaker { cycle });
    collector.disable_executable_watch();
    run_cycles(&mut collector, 40);
    let host = collector.jobs();
    assert!(host.list().is_empty());
    live_settings.write().unwrap().insights.enabled = true;
    run_cycles(&mut collector, 10);
    assert_eq!(host.list().len(), 1, "{:?}", host.list());
    assert!(collector.usual().get("leaker").is_some());
}

/// Cost of the refresh in the collector. Not a check: `cargo test -p kernelpulse-collector --test
/// usual_ranges --release -- --ignored --nocapture measure` prints what the report quotes.
#[test]
#[ignore = "measurement"]
fn measure_the_cost_of_the_refresh() {
    use kernelpulse_core::ipc::server::JobsAccess;
    use std::time::{Duration, Instant};
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    // About five days of the real database: 288 programs, 115 000 minute rows.
    drop(Store::open(&db).expect("creates the schema"));
    let mut conn = rusqlite::Connection::open(&db).unwrap();
    let tx = conn.transaction().unwrap();
    for m in 0..7_200_i64 {
        for p in (0..288_i64).filter(|p| (m + p) % 18 == 0) {
            tx.execute(
                "INSERT INTO process_minute (ts, name, n, avg_cpu, max_cpu, avg_mem, max_mem, \
                 avg_read_bps, max_read_bps, avg_write_bps, max_write_bps, instances) \
                 VALUES (?1, ?2, 2, ?3, ?3, ?4, ?4, 0, 0, 0, 0, 1)",
                rusqlite::params![
                    BASE_WALL as i64 - 86_400 * 5 + m * 60,
                    format!("program-{p:03}.exe"),
                    0.1 + ((m * 31 + p * 17) % 100) as f64 / 10.0,
                    ((100 + (m * 7 + p) % 400) as u64 * MIB) as f64
                ],
            )
            .unwrap();
        }
    }
    tx.commit().unwrap();
    drop(conn);

    // An idle turn of the loop: the cycle without a task due, and the turn of the host.
    let ctx = RunContext::new(Settings::default(), vec![]);
    let cycle = Arc::new(AtomicU64::new(0));
    let mut collector = Collector::new(ctx, db.clone(), Leaker { cycle });
    collector.disable_executable_watch();
    let turns = 200_000u32;
    let started = Instant::now();
    for _ in 0..turns {
        collector.advance_jobs();
    }
    println!(
        "idle turn of the host: {:?} (4 a second)",
        started.elapsed() / turns
    );

    // What a cycle gained over the old tick: asking the schedule (nothing due) and the shared
    // handle for the set.
    let host = kernelpulse_core::jobs::JobHost::new();
    let mut every = kernelpulse_core::insights::baseline_schedule();
    let shared = kernelpulse_core::insights::SharedBaseline::default();
    let held = shared.get();
    let loops = 1_000_000u32;
    let started = Instant::now();
    let mut same = 0u32;
    for n in 0..loops {
        every.tick(&host, BASE_WALL + f64::from(n % 50) * 0.001, true);
        same += u32::from(Arc::ptr_eq(&shared.get(), &held));
    }
    println!(
        "schedule and shared set, per cycle: {:?} ({same})",
        started.elapsed() / loops
    );
    let started = Instant::now();
    for _ in 0..2_000 {
        collector.cycle();
    }
    println!(
        "a whole cycle of the fixture source, nothing due: {:?}",
        started.elapsed() / 2_000
    );

    // The task itself, on the rhythm of the real loop: a turn, then a slice of sleep.
    let host = collector.jobs();
    for _ in 0..13 {
        collector.cycle();
    }
    let (mut busy, mut worst, mut turns) = (Duration::ZERO, Duration::ZERO, 0u32);
    let started = Instant::now();
    while host.list()[0].state != kernelpulse_core::jobs::JobState::Done {
        let turn = Instant::now();
        collector.advance_jobs();
        let took = turn.elapsed();
        busy += took;
        worst = worst.max(took);
        turns += 1;
        std::thread::sleep(Duration::from_millis(250));
    }
    let wall = started.elapsed();
    println!(
        "one refresh: {wall:.1?} wall in {turns} turns, {busy:.1?} busy ({:.1} % of one core \
         while it runs), longest turn {worst:?}",
        busy.as_secs_f64() / wall.as_secs_f64() * 100.0
    );
}
