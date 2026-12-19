//! Retention engine of the history database: schema migration (v1 to the current v3), roll-ups,
//! purge, size ceiling, secrets at rest and file permissions (T05).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};

use kernelpulse_core::history::curve::Measure;
use kernelpulse_core::history::purge::DirectMaintenance;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::ipc::MaintenanceRunner;
use kernelpulse_core::model::{ProcEvent, ProcEventKind};
use kernelpulse_core::redact::MAX_PERSISTED_CMDLINE;
use kernelpulse_core::retention::RetentionPolicy;
use proptest::prelude::*;
use rusqlite::Connection;

/// Schema written by the prototype (it never set `user_version`).
const V1_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS system_samples (
    ts        REAL NOT NULL,
    cpu       REAL NOT NULL,
    mem_used  INTEGER NOT NULL,
    mem_total INTEGER NOT NULL,
    swap_used INTEGER NOT NULL,
    load1     REAL NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_system_ts ON system_samples(ts);

CREATE TABLE IF NOT EXISTS process_samples (
    ts        REAL NOT NULL,
    pid       INTEGER NOT NULL,
    name      TEXT NOT NULL,
    cpu       REAL NOT NULL,
    mem       INTEGER NOT NULL,
    read_bps  REAL NOT NULL,
    write_bps REAL NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_proc_ts ON process_samples(ts);
CREATE INDEX IF NOT EXISTS idx_proc_name ON process_samples(name, ts);

CREATE TABLE IF NOT EXISTS process_events (
    ts       REAL NOT NULL,
    pid      INTEGER NOT NULL,
    name     TEXT NOT NULL,
    kind     TEXT NOT NULL,
    lifetime REAL NOT NULL,
    cmd      TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_events_ts ON process_events(ts);

CREATE TABLE IF NOT EXISTS anomalies (
    ts       REAL NOT NULL,
    pid      INTEGER NOT NULL,
    name     TEXT NOT NULL,
    kind     TEXT NOT NULL,
    severity TEXT NOT NULL,
    message  TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_anomalies_ts ON anomalies(ts);
"#;

const DAY: f64 = 86_400.0;
const HOUR: f64 = 3_600.0;
/// A round "now", far from zero, aligned on a day boundary.
const NOW: f64 = 1_700_000_000.0 - (1_700_000_000.0 % 86_400.0);

fn raw(path: &Path) -> Connection {
    let conn = Connection::open(path).unwrap();
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    conn
}

/// Builds a database the way the prototype did: WAL, v1 tables, no `user_version`.
fn make_v1_db(path: &Path, cmd_rows: usize) {
    let conn = Connection::open(path).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.execute_batch(V1_SCHEMA).unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    for i in 0..5 {
        tx.execute(
            "INSERT INTO system_samples VALUES (?1, 10.0, 100, 1000, 0, 0.5)",
            [100.0 + i as f64],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO process_samples VALUES (?1, 7, 'firefox', 5.0, 50, 0.0, 0.0)",
            [100.0 + i as f64],
        )
        .unwrap();
    }
    for i in 0..cmd_rows {
        tx.execute(
            "INSERT INTO process_events VALUES (?1, 7, 'tool', 'start', 0.0, 'tool --password hunter2 --port 80')",
            [200.0 + i as f64],
        )
        .unwrap();
    }
    tx.execute(
        "INSERT INTO anomalies VALUES (300.0, 7, 'firefox', 'cpu', 'warning', 'busy')",
        [],
    )
    .unwrap();
    tx.commit().unwrap();
    drop(conn);
    let c = raw(path);
    assert_eq!(user_version(&c), 0, "the prototype never set user_version");
}

fn user_version(conn: &Connection) -> i64 {
    conn.pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

fn auto_vacuum(conn: &Connection) -> i64 {
    conn.pragma_query_value(None, "auto_vacuum", |r| r.get(0))
        .unwrap()
}

fn count(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn db_path(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("history.sqlite3")
}

fn plenty_of_space() -> impl Fn(&Path) -> Option<u64> {
    |_| Some(u64::MAX / 4)
}

fn insert_system(conn: &Connection, ts: f64, cpu: f64) {
    conn.execute(
        "INSERT INTO system_samples VALUES (?1, ?2, 1000, 4000, 10, 0.5)",
        rusqlite::params![ts, cpu],
    )
    .unwrap();
}

fn insert_proc(conn: &Connection, ts: f64, pid: i64, name: &str, cpu: f64, mem: i64) {
    conn.execute(
        "INSERT INTO process_samples VALUES (?1, ?2, ?3, ?4, ?5, 1.0, 2.0)",
        rusqlite::params![ts, pid, name, cpu, mem],
    )
    .unwrap();
}

fn event(ts: f64, cmd: &str) -> ProcEvent {
    ProcEvent {
        ts,
        pid: 42,
        name: "tool".into(),
        kind: ProcEventKind::Started,
        lifetime: 0.0,
        cmd: cmd.into(),
        parent: String::new(),
    }
}

// ---------------------------------------------------------------- migration

#[test]
fn migration_preserves_v1_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    make_v1_db(&path, 3);
    {
        let store = Store::open_with_free_space(&path, &plenty_of_space()).unwrap();
        drop(store);
    }
    let c = raw(&path);
    assert_eq!(user_version(&c), 4);
    assert_eq!(count(&c, "system_samples"), 5);
    assert_eq!(count(&c, "process_samples"), 5);
    assert_eq!(count(&c, "process_events"), 3);
    assert_eq!(count(&c, "anomalies"), 1);
    // The new tiers exist and are empty.
    for t in [
        "system_minute",
        "system_hour",
        "process_minute",
        "process_hour",
        "meta",
    ] {
        assert_eq!(count(&c, t), 0, "{t}");
    }
}

#[test]
fn migration_sets_incremental_auto_vacuum() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    make_v1_db(&path, 1);
    assert_eq!(auto_vacuum(&raw(&path)), 0);
    Store::open_with_free_space(&path, &plenty_of_space()).unwrap();
    let c = raw(&path);
    assert_eq!(auto_vacuum(&c), 2, "INCREMENTAL");
    assert_eq!(count(&c, "system_samples"), 5, "rows survive the VACUUM");
}

#[test]
fn fresh_database_is_incremental_auto_vacuum() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    Store::open(&path).unwrap();
    let c = raw(&path);
    assert_eq!(auto_vacuum(&c), 2);
    assert_eq!(user_version(&c), 4);
}

#[test]
fn migration_defers_vacuum_when_disk_space_insufficient() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    make_v1_db(&path, 1);
    // Not enough room for the temporary copy a VACUUM needs.
    Store::open_with_free_space(&path, &|_| Some(0)).unwrap();
    {
        let c = raw(&path);
        assert_eq!(user_version(&c), 4, "the migration itself still happens");
        assert_eq!(auto_vacuum(&c), 0, "the VACUUM is deferred");
        assert_eq!(count(&c, "system_samples"), 5);
    }
    // An unknown amount of free space is not a licence to risk a full disk.
    Store::open_with_free_space(&path, &|_| None).unwrap();
    assert_eq!(auto_vacuum(&raw(&path)), 0);
    // Later, with room: it is done on the next opening.
    Store::open_with_free_space(&path, &plenty_of_space()).unwrap();
    assert_eq!(auto_vacuum(&raw(&path)), 2);
}

#[test]
fn concurrent_open_migrates_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    make_v1_db(&path, 2_000);
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let path = path.clone();
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                barrier.wait();
                Store::open_with_free_space(&path, &plenty_of_space()).map(|_| ())
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap().expect("both openings succeed");
    }
    let c = raw(&path);
    assert_eq!(user_version(&c), 4);
    assert_eq!(count(&c, "process_events"), 2_000);
    for table in [
        "system_samples",
        "process_samples",
        "process_events",
        "anomalies",
        "system_minute",
        "system_hour",
        "process_minute",
        "process_hour",
        "meta",
    ] {
        let mut stmt = c
            .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
            .unwrap();
        let cols: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let mut dedup = cols.clone();
        dedup.sort();
        dedup.dedup();
        assert_eq!(cols.len(), dedup.len(), "duplicate column in {table}");
        assert!(!cols.is_empty(), "{table} exists");
    }
}

#[test]
fn open_read_only_migrates_a_v1_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    make_v1_db(&path, 1);
    let ro = Store::open_read_only(&path).unwrap();
    assert_eq!(ro.last_maintenance_ts().unwrap(), None);
    assert_eq!(user_version(&raw(&path)), 4);
    // And the handle is read-only.
    let policy = RetentionPolicy::default();
    let mut ro = ro;
    assert!(ro.purge(NOW, &policy).is_err());
}

#[test]
fn open_read_only_leaves_the_vacuum_to_the_collector() {
    // CR06: the interface must not run the one-off blocking VACUUM on its own thread.
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    make_v1_db(&path, 1);
    assert_ne!(auto_vacuum(&raw(&path)), 2);
    drop(Store::open_read_only(&path).unwrap());
    assert_eq!(user_version(&raw(&path)), 4, "the migration itself is done");
    assert_ne!(
        auto_vacuum(&raw(&path)),
        2,
        "the VACUUM conversion is left to the next write opening"
    );
    // The collector's opening still converts the database.
    drop(Store::open(&path).unwrap());
    assert_eq!(auto_vacuum(&raw(&path)), 2);
}

// -------------------------------------------------------------------- rollup

#[test]
fn rollup_minute_avg_and_max() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let c = raw(&path);
    let minute = NOW - 2.0 * DAY;
    for i in 0..60 {
        insert_system(&c, minute + i as f64, i as f64);
    }
    let policy = RetentionPolicy::default();
    let stats = store.rollup(NOW, &policy).unwrap();
    assert_eq!(count(&c, "system_samples"), 0, "raw rows are consumed");
    assert_eq!(count(&c, "system_minute"), 1);
    let (ts, n, avg, max): (f64, i64, f64, f64) = c
        .query_row(
            "SELECT ts, n, avg_cpu, max_cpu FROM system_minute",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(ts, minute);
    assert_eq!(n, 60);
    assert!((avg - 29.5).abs() < 1e-9, "avg_cpu = {avg}");
    assert_eq!(max, 59.0);
    assert!(stats.system_minute_rows >= 1);
}

/// A migrated prototype database is one big raw backlog: several days of process rows get
/// rolled up in many slices. Every row must be consumed, none lost or counted twice.
#[test]
fn process_rollup_catches_up_a_multi_day_backlog() {
    const NAMES: usize = 20;
    const STEP: f64 = 30.0;
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let c = raw(&path);
    let first = NOW - 5.0 * DAY;
    let instants = (2.0 * DAY / STEP) as usize;
    let tx = c.unchecked_transaction().unwrap();
    for i in 0..instants {
        let ts = first + i as f64 * STEP;
        for k in 0..NAMES {
            insert_proc(&tx, ts, k as i64, &format!("prog{k}"), 10.0, 1_000);
        }
    }
    tx.commit().unwrap();
    assert_eq!(count(&c, "process_samples"), (instants * NAMES) as i64);

    let stats = store.rollup(NOW, &RetentionPolicy::default()).unwrap();
    assert_eq!(
        count(&c, "process_samples"),
        0,
        "the whole backlog is consumed"
    );
    let minutes = (2.0 * DAY / 60.0) as usize;
    assert_eq!(count(&c, "process_minute"), (minutes * NAMES) as i64);
    assert!(stats.process_minute_rows >= minutes * NAMES);
    let total: i64 = c
        .query_row("SELECT SUM(n) FROM process_minute", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        total,
        (instants * NAMES) as i64,
        "every sample counted exactly once"
    );
    let again = store.rollup(NOW, &RetentionPolicy::default()).unwrap();
    assert_eq!(again.process_minute_rows, 0);
}

#[test]
fn rollup_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let c = raw(&path);
    for i in 0..120 {
        insert_system(&c, NOW - 3.0 * DAY + i as f64 * 5.0, (i % 50) as f64);
        insert_proc(&c, NOW - 3.0 * DAY + i as f64 * 5.0, 1, "a", 3.0, 100);
    }
    let policy = RetentionPolicy::default();
    store.rollup(NOW, &policy).unwrap();
    let dump = |c: &Connection| -> Vec<String> {
        let mut out = Vec::new();
        for q in [
            "SELECT ts, n, avg_cpu, max_cpu FROM system_minute ORDER BY ts",
            "SELECT ts, name, n, avg_cpu, instances FROM process_minute ORDER BY ts, name",
        ] {
            let mut stmt = c.prepare(q).unwrap();
            let cols = stmt.column_count();
            let rows = stmt
                .query_map([], |r| {
                    Ok((0..cols)
                        .map(|i| format!("{:?}", r.get_ref(i).unwrap()))
                        .collect::<Vec<_>>()
                        .join("|"))
                })
                .unwrap();
            out.extend(rows.map(Result::unwrap));
        }
        out
    };
    let first = dump(&c);
    assert!(!first.is_empty());
    let again = store.rollup(NOW, &policy).unwrap();
    assert_eq!(dump(&c), first, "a second roll-up changes nothing");
    assert_eq!(again.system_minute_rows, 0);
    assert_eq!(again.process_minute_rows, 0);
}

#[test]
fn rollup_handles_gaps() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let c = raw(&path);
    let t0 = NOW - 5.0 * DAY;
    // One sample, three hours of sleep, one sample.
    insert_system(&c, t0 + 10.0, 90.0);
    insert_system(&c, t0 + 3.0 * HOUR + 10.0, 95.0);
    store.rollup(NOW, &RetentionPolicy::default()).unwrap();
    assert_eq!(count(&c, "system_minute"), 2, "no row invented for the gap");
    let cpus: Vec<f64> = c
        .prepare("SELECT avg_cpu FROM system_minute ORDER BY ts")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(cpus, vec![90.0, 95.0]);
}

#[test]
fn rollup_keeps_recent_raw_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let c = raw(&path);
    insert_system(&c, NOW - HOUR, 10.0); // younger than raw_hours (24 h)
    insert_system(&c, NOW - 2.0 * DAY, 20.0);
    store.rollup(NOW, &RetentionPolicy::default()).unwrap();
    assert_eq!(count(&c, "system_samples"), 1);
    assert_eq!(count(&c, "system_minute"), 1);
}

#[test]
fn process_rollup_is_keyed_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let c = raw(&path);
    let t = NOW - 2.0 * DAY;
    // Three instances of "worker" sampled at the same instants, one "other".
    for tick in 0..4 {
        for pid in 0..3 {
            insert_proc(&c, t + tick as f64 * 5.0, 100 + pid, "worker", 10.0, 1_000);
        }
        insert_proc(&c, t + tick as f64 * 5.0, 900, "other", 1.0, 5);
    }
    store.rollup(NOW, &RetentionPolicy::default()).unwrap();
    assert_eq!(count(&c, "process_samples"), 0);
    assert_eq!(count(&c, "process_minute"), 2);
    let (n, instances, avg_cpu, max_cpu, avg_mem): (i64, i64, f64, f64, f64) = c
        .query_row(
            "SELECT n, instances, avg_cpu, max_cpu, avg_mem FROM process_minute WHERE name = 'worker'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(instances, 3);
    assert_eq!(n, 4, "four sampling instants");
    assert!(
        (avg_cpu - 30.0).abs() < 1e-9,
        "instances are summed: {avg_cpu}"
    );
    assert!((max_cpu - 30.0).abs() < 1e-9);
    assert!((avg_mem - 3_000.0).abs() < 1e-9);
}

#[test]
fn rollup_moves_minutes_to_hours_with_weighted_average() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let c = raw(&path);
    let hour = NOW - 60.0 * DAY;
    // Minute 0: 3 samples averaging 10; minute 1: 1 sample at 50.
    c.execute_batch(&format!(
        "INSERT INTO system_minute VALUES ({m0}, 3, 10.0, 12.0, 100.0, 120, 1000, 0.0, 0, 1.0, 2.0);
         INSERT INTO system_minute VALUES ({m1}, 1, 50.0, 50.0, 200.0, 200, 1000, 0.0, 0, 3.0, 3.0);",
        m0 = hour,
        m1 = hour + 60.0
    ))
    .unwrap();
    let stats = store.rollup(NOW, &RetentionPolicy::default()).unwrap();
    assert_eq!(count(&c, "system_minute"), 0);
    assert_eq!(count(&c, "system_hour"), 1);
    let (ts, n, avg, max): (f64, i64, f64, f64) = c
        .query_row("SELECT ts, n, avg_cpu, max_cpu FROM system_hour", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap();
    assert_eq!(ts, hour);
    assert_eq!(n, 4);
    assert!((avg - 20.0).abs() < 1e-9, "weighted by n: {avg}");
    assert_eq!(max, 50.0);
    assert_eq!(stats.system_hour_rows, 1);
}

#[test]
fn system_and_process_tiers_use_independent_durations() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let c = raw(&path);
    // 10 hours old: past the process raw tier (6 h), within the system one (24 h).
    insert_system(&c, NOW - 10.0 * HOUR, 10.0);
    insert_proc(&c, NOW - 10.0 * HOUR, 1, "a", 1.0, 1);
    store.rollup(NOW, &RetentionPolicy::default()).unwrap();
    assert_eq!(count(&c, "system_samples"), 1);
    assert_eq!(count(&c, "system_minute"), 0);
    assert_eq!(count(&c, "process_samples"), 0);
    assert_eq!(count(&c, "process_minute"), 1);
}

#[test]
fn system_curve_uses_minute_level_after_rollup() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let c = raw(&path);
    let start = NOW - 3.0 * DAY;
    for i in 0..720 {
        // Two hours at one sample every 10 s, CPU alternating 20 / 40.
        insert_system(
            &c,
            start + i as f64 * 10.0,
            if i % 2 == 0 { 20.0 } else { 40.0 },
        );
    }
    store.rollup(NOW, &RetentionPolicy::default()).unwrap();
    assert_eq!(count(&c, "system_samples"), 0, "raw level is gone");
    assert_eq!(count(&c, "system_minute"), 120);
    let curve = store
        .curve(Measure::System, (NOW - 7.0 * DAY, NOW), 168, &[], &[])
        .unwrap();
    assert!(!curve.is_empty(), "the 7-day curve reads the minute level");
    let mean = curve.iter().map(|p| p.values[0]).sum::<f64>() / curve.len() as f64;
    assert!((mean - 30.0).abs() < 1e-6, "mean cpu {mean}");
}

#[test]
fn queries_read_every_level_and_agree() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let c = raw(&path);
    // Old data (will be rolled up) and fresh raw data for the same program.
    for i in 0..60 {
        insert_proc(&c, NOW - 2.0 * DAY + i as f64, 1, "svc", 10.0, 100);
    }
    for i in 0..10 {
        insert_proc(&c, NOW - 100.0 + i as f64, 1, "svc", 30.0, 300);
    }
    store.rollup(NOW, &RetentionPolicy::default()).unwrap();
    assert_eq!(count(&c, "process_samples"), 10);
    assert_eq!(count(&c, "process_minute"), 1);
    let top = store.top_consumers((NOW - 7.0 * DAY, NOW), 10).unwrap();
    assert_eq!(top.len(), 1);
    assert_eq!(top[0].name, "svc");
    assert_eq!(top[0].samples, 70);
    // (60 * 10 + 10 * 30) / 70
    assert!((top[0].avg_cpu - 900.0 / 70.0).abs() < 1e-9);
    assert_eq!(top[0].max_cpu, 30.0);
    assert_eq!(top[0].max_mem, 300);
}

// --------------------------------------------------------------------- purge

#[test]
fn purge_respects_each_type_duration() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let c = raw(&path);
    let policy = RetentionPolicy::default(); // system 365 d / process 90 d / events 30 d / anomalies 90 d
    let ago = |days: f64| NOW - days * DAY;
    for (days, name) in [(200.0, "old-ok"), (400.0, "too-old")] {
        c.execute(
            "INSERT INTO system_hour VALUES (?1, 60, 10.0, 20.0, 100.0, 200, 1000, 0.0, 0, 1.0, 1.0)",
            [ago(days)],
        )
        .unwrap();
        let _ = name;
    }
    for days in [60.0, 120.0] {
        c.execute(
            "INSERT INTO process_hour VALUES (?1, 'p', 60, 1.0, 2.0, 10.0, 20.0, 1.0, 2.0, 1.0, 2.0, 1)",
            [ago(days)],
        )
        .unwrap();
    }
    for days in [20.0, 40.0] {
        c.execute(
            "INSERT INTO process_events (ts, pid, name, kind, lifetime, cmd) VALUES (?1, 1, 'e', 'start', 0.0, '')",
            [ago(days)],
        )
        .unwrap();
    }
    for days in [60.0, 100.0] {
        c.execute(
            "INSERT INTO anomalies VALUES (?1, 1, 'a', 'cpu', 'warning', 'm')",
            [ago(days)],
        )
        .unwrap();
    }
    let removed = store.purge(NOW, &policy).unwrap();
    assert_eq!(removed, 4, "one row of each type is past its duration");
    let min_age = |table: &str| -> f64 {
        let ts: f64 = c
            .query_row(&format!("SELECT MIN(ts) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        (NOW - ts) / DAY
    };
    assert_eq!(count(&c, "system_hour"), 1);
    assert!((min_age("system_hour") - 200.0).abs() < 1e-6);
    assert_eq!(count(&c, "process_hour"), 1);
    assert!((min_age("process_hour") - 60.0).abs() < 1e-6);
    assert_eq!(count(&c, "process_events"), 1);
    assert!((min_age("process_events") - 20.0).abs() < 1e-6);
    assert_eq!(count(&c, "anomalies"), 1);
    assert!((min_age("anomalies") - 60.0).abs() < 1e-6);
}

#[test]
fn purge_deletes_in_batches() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let c = raw(&path);
    let tx = c.unchecked_transaction().unwrap();
    for i in 0..12_345 {
        tx.execute(
            "INSERT INTO process_events (ts, pid, name, kind, lifetime, cmd) VALUES (?1, 1, 'e', 'start', 0.0, '')",
            [NOW - 100.0 * DAY + i as f64],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    assert_eq!(
        store.purge(NOW, &RetentionPolicy::default()).unwrap(),
        12_345
    );
    assert_eq!(count(&c, "process_events"), 0);
}

#[test]
fn purge_does_not_block_writer() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut purger = Store::open(&path).unwrap();
    let mut writer = Store::open(&path).unwrap();
    {
        let c = raw(&path);
        let tx = c.unchecked_transaction().unwrap();
        for i in 0..60_000 {
            tx.execute(
                "INSERT INTO process_events (ts, pid, name, kind, lifetime, cmd) VALUES (?1, 1, 'old', 'start', 0.0, 'cmd')",
                [NOW - 200.0 * DAY + i as f64],
            )
            .unwrap();
        }
        tx.commit().unwrap();
    }
    let done = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&done);
    let purge = std::thread::spawn(move || {
        let r = purger.purge(NOW, &RetentionPolicy::default());
        flag.store(true, Ordering::SeqCst);
        r
    });
    let mut written = 0;
    while !done.load(Ordering::SeqCst) || written < 50 {
        writer
            .record_events(&[event(NOW - 1.0 + written as f64 * 1e-3, "live")])
            .expect("a purge in progress must not make the writer fail with SQLITE_BUSY");
        written += 1;
    }
    assert_eq!(purge.join().unwrap().unwrap(), 60_000);
    assert_eq!(count(&raw(&path), "process_events"), written);
}

// ------------------------------------------------------------- size ceiling

fn bulk_process_rows(path: &Path, rows: usize, first_ts: f64) {
    let c = raw(path);
    let tx = c.unchecked_transaction().unwrap();
    let padding = "x".repeat(60);
    for i in 0..rows {
        tx.execute(
            "INSERT INTO process_samples VALUES (?1, ?2, ?3, 1.0, 1, 0.0, 0.0)",
            rusqlite::params![
                first_ts + i as f64,
                i as i64,
                format!("{padding}{}", i % 50)
            ],
        )
        .unwrap();
    }
    tx.commit().unwrap();
}

#[test]
fn size_cap_drops_oldest_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let first_ts = NOW - HOUR * 10.0;
    bulk_process_rows(&path, 30_000, first_ts);
    let before = store.size_bytes().unwrap();
    let cap = before / 3;
    let removed = store.enforce_size_cap(cap).unwrap();
    assert!(removed > 0);
    assert!(
        store.size_bytes().unwrap() <= cap,
        "{} > {cap}",
        store.size_bytes().unwrap()
    );
    let c = raw(&path);
    let newest: f64 = c
        .query_row("SELECT MAX(ts) FROM process_samples", [], |r| r.get(0))
        .unwrap();
    assert_eq!(newest, first_ts + 29_999.0, "the most recent row survives");
    let oldest: f64 = c
        .query_row("SELECT MIN(ts) FROM process_samples", [], |r| r.get(0))
        .unwrap();
    assert!(oldest > first_ts, "the oldest rows went first");
    // Contiguous tail: what remains is the newest part of the series.
    let remaining = count(&c, "process_samples") as f64;
    assert_eq!(newest - oldest + 1.0, remaining);
}

/// Inserts `rows` rows into a rolled-up process tier (`process_minute` or `process_hour`),
/// timestamps `first_ts + i * step`, with a padded name so that the rows have a realistic size.
fn bulk_process_tier(path: &Path, table: &str, rows: usize, first_ts: f64, step: f64) {
    let c = raw(path);
    c.execute(
        &format!(
            "WITH RECURSIVE s(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM s WHERE i + 1 < ?1)
             INSERT INTO {table}
             SELECT CAST(?2 + i * ?3 AS INTEGER), 'process-name-padding-padding-' || (i % 40),
                    5, 1.0, 2.0, 3.0, 4, 5.0, 6.0, 7.0, 8.0, 1
             FROM s"
        ),
        rusqlite::params![rows as i64, first_ts, step],
    )
    .unwrap();
}

#[test]
fn size_cap_overage_of_twenty_percent_keeps_most_of_the_history() {
    // CR03: the bytes sit in the recent minute tier while the time span is dominated by the
    // hour tier. A 20 % overage must not wipe the history.
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    bulk_process_tier(&path, "process_hour", 20_000, NOW - 365.0 * DAY, 1_576.0);
    bulk_process_tier(&path, "process_minute", 80_000, NOW - 8.0 * DAY, 8.0);
    let c = raw(&path);
    let rows_before = count(&c, "process_hour") + count(&c, "process_minute");
    // Fold the WAL into the file so that `size_bytes` measures the data alone.
    c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
    drop(c);
    let used_before = store.size_bytes().unwrap();
    let cap = used_before / 5 * 4;
    store.enforce_size_cap(cap).unwrap();
    assert!(store.size_bytes().unwrap() <= cap);
    let c = raw(&path);
    let rows_after = count(&c, "process_hour") + count(&c, "process_minute");
    assert!(
        rows_after * 100 >= rows_before * 70,
        "shedding 20 % of the bytes kept only {rows_after} of {rows_before} rows"
    );
}

#[test]
fn size_cap_is_a_noop_under_the_ceiling() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    bulk_process_rows(&path, 100, NOW - 100.0);
    assert_eq!(store.enforce_size_cap(u64::MAX).unwrap(), 0);
    assert_eq!(count(&raw(&path), "process_samples"), 100);
}

#[test]
fn size_bytes_includes_wal() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    for i in 0..50 {
        store
            .record_events(&[event(NOW + i as f64, "some command line")])
            .unwrap();
    }
    let wal = std::fs::metadata(format!("{}-wal", path.display()))
        .map(|m| m.len())
        .unwrap_or(0);
    assert!(wal > 0, "recent writes live in the WAL");
    let c = raw(&path);
    let pages: i64 = c
        .pragma_query_value(None, "page_count", |r| r.get(0))
        .unwrap();
    let page_size: i64 = c
        .pragma_query_value(None, "page_size", |r| r.get(0))
        .unwrap();
    let wal_after = std::fs::metadata(format!("{}-wal", path.display()))
        .map(|m| m.len())
        .unwrap_or(0);
    assert_eq!(
        store.size_bytes().unwrap(),
        (pages * page_size) as u64 + wal_after
    );
    assert!(store.size_bytes().unwrap() > (pages * page_size) as u64);
}

// -------------------------------------------------------------- maintenance

#[test]
fn maintenance_runs_every_step_and_records_its_time() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.last_maintenance_ts().unwrap(), None);
    let c = raw(&path);
    for i in 0..30 {
        insert_system(&c, NOW - 3.0 * DAY + i as f64, 10.0);
    }
    c.execute(
        "INSERT INTO process_events (ts, pid, name, kind, lifetime, cmd) VALUES (?1, 1, 'e', 'start', 0.0, '')",
        [NOW - 60.0 * DAY],
    )
    .unwrap();
    let report = store.maintenance(NOW, &RetentionPolicy::default()).unwrap();
    assert_eq!(report.purged_rows, 1, "only the expired event is purged");
    assert_eq!(report.size_bytes, store.size_bytes().unwrap());
    assert_eq!(count(&c, "system_minute"), 1, "rolled up");
    assert_eq!(store.last_maintenance_ts().unwrap(), Some(NOW));
    // A read-only handle sees it too.
    let ro = Store::open_read_only(&path).unwrap();
    assert_eq!(ro.last_maintenance_ts().unwrap(), Some(NOW));
}

#[test]
fn direct_maintenance_opens_the_database_and_runs() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    {
        let mut store = Store::open(&path).unwrap();
        store
            .record_events(&[event(1.0, "old"), event(2.0, "older")])
            .unwrap();
    }
    let runner = DirectMaintenance {
        db_path: path.clone(),
        policy: RetentionPolicy::default(),
    };
    let report = runner.run_now().unwrap();
    assert_eq!(report.purged_rows, 2);
    runner.reload_settings().unwrap();
    let ro = Store::open_read_only(&path).unwrap();
    assert!(ro.last_maintenance_ts().unwrap().is_some());
}

#[test]
fn store_opens_in_non_ascii_dir() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir
        .path()
        .join("Jérémy")
        .join("données élodie")
        .join("h.sqlite3");
    let mut store = Store::open(&path).unwrap();
    store
        .record_events(&[event(5.0, "tool --port 80")])
        .unwrap();
    assert_eq!(store.recent_events((0.0, f64::MAX), 10).unwrap().len(), 1);
    drop(store);
    assert_eq!(
        Store::open_read_only(&path)
            .unwrap()
            .recent_events((0.0, f64::MAX), 10)
            .unwrap()
            .len(),
        1
    );
}

// ------------------------------------------------------------ secrets (R4)

fn all_text_in_db(path: &Path) -> Vec<String> {
    let c = raw(path);
    let mut out = Vec::new();
    for (table, cols) in [
        ("process_events", "name || '|' || cmd"),
        ("anomalies", "name || '|' || message"),
        ("process_samples", "name"),
    ] {
        let mut stmt = c.prepare(&format!("SELECT {cols} FROM {table}")).unwrap();
        out.extend(
            stmt.query_map([], |r| r.get::<_, String>(0))
                .unwrap()
                .map(Result::unwrap),
        );
    }
    out
}

fn file_contains(path: &Path, needle: &str) -> bool {
    std::fs::read(path)
        .map(|b| b.windows(needle.len()).any(|w| w == needle.as_bytes()))
        .unwrap_or(false)
}

#[test]
fn persisted_cmdline_is_redacted() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    store
        .record_events(&[event(
            1.0,
            "deploy --password hunter2 TOKEN=abc123 --port 80",
        )])
        .unwrap();
    for line in all_text_in_db(&path) {
        assert!(!line.contains("hunter2"), "{line}");
        assert!(!line.contains("abc123"), "{line}");
    }
    assert!(all_text_in_db(&path)[0].contains("--port"));
    // Not even in the files: the secret never reaches SQLite.
    for suffix in ["", "-wal"] {
        let f = PathBuf::from(format!("{}{suffix}", path.display()));
        assert!(!file_contains(&f, "hunter2"), "{f:?}");
        assert!(!file_contains(&f, "abc123"), "{f:?}");
    }
}

#[test]
fn persisted_cmdline_masks_multiword_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let cmds = [
        (r#"sh -c "mysql --password hunter2""#, "hunter2"),
        (
            r#"curl -H "Authorization: Bearer abc123" https://x"#,
            "abc123",
        ),
        ("curl -u alice:s3cretpw https://x", "s3cretpw"),
        ("mysql -pS3cretPw -e 'select 1'", "S3cretPw"),
        (r#"app --dir "C:\foo\" --password pw0rdtail"#, "pw0rdtail"),
        (r#"app --name "open quote sekr1tvalue"#, "sekr1tvalue"),
    ];
    for (i, (cmd, _)) in cmds.iter().enumerate() {
        store.record_events(&[event(1.0 + i as f64, cmd)]).unwrap();
    }
    for (_, secret) in cmds {
        for line in all_text_in_db(&path) {
            assert!(!line.contains(secret), "{secret}: {line}");
        }
        for suffix in ["", "-wal"] {
            let f = PathBuf::from(format!("{}{suffix}", path.display()));
            assert!(!file_contains(&f, secret), "{secret}: {f:?}");
        }
    }
}

#[test]
fn long_cmdline_is_truncated() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let long = format!("tool {}", "é-argument ".repeat(1_000)); // ~12 KiB, multi-byte
    assert!(long.len() > 10 * 1024);
    store.record_events(&[event(1.0, &long)]).unwrap();
    let cmd: String = raw(&path)
        .query_row("SELECT cmd FROM process_events", [], |r| r.get(0))
        .unwrap();
    assert!(cmd.len() <= MAX_PERSISTED_CMDLINE, "{} bytes", cmd.len());
    assert!(cmd.ends_with("[truncated]"));
    assert!(std::str::from_utf8(cmd.as_bytes()).is_ok());
}

#[cfg(unix)]
#[test]
fn db_file_is_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("data");
    let path = sub.join("history.sqlite3");
    let mut store = Store::open(&path).unwrap();
    store.record_events(&[event(1.0, "tool")]).unwrap();
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&sub), 0o700, "created data folder");
    assert_eq!(mode(&path), 0o600);
    let wal = PathBuf::from(format!("{}-wal", path.display()));
    let shm = PathBuf::from(format!("{}-shm", path.display()));
    assert!(wal.exists() && shm.exists(), "the store is still open");
    assert_eq!(mode(&wal), 0o600);
    assert_eq!(mode(&shm), 0o600);
}

#[cfg(unix)]
#[test]
fn existing_db_permissions_are_tightened() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    make_v1_db(&path, 1);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let _store = Store::open_with_free_space(&path, &plenty_of_space()).unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[test]
fn migration_redacts_existing_cmdlines() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    // More than one batch of 5 000 rows, each carrying a clear-text secret.
    make_v1_db(&path, 5_500);
    assert!(
        all_text_in_db(&path).iter().any(|l| l.contains("hunter2")),
        "the fixture contains the secret"
    );
    Store::open_with_free_space(&path, &plenty_of_space()).unwrap();
    let lines = all_text_in_db(&path);
    assert!(lines.len() >= 5_500);
    assert!(lines.iter().all(|l| !l.contains("hunter2")));
    // The rest of the command line is kept.
    assert!(lines.iter().any(|l| l.contains("--port")));
    // Not left behind in the files either (VACUUM rewrote the database, the WAL was folded).
    let c = raw(&path);
    c.pragma_update(None, "wal_checkpoint", "TRUNCATE").ok();
    assert!(!file_contains(&path, "hunter2"));
}

// ------------------------------------------------------------------ proptest

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn rollup_max_ge_avg(
        series in proptest::collection::vec((0u32..7_200, 0.0f64..100.0, 0u8..3), 1..80)
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = db_path(&dir);
        let mut store = Store::open(&path).unwrap();
        let c = raw(&path);
        let t0 = NOW - 90.0 * DAY;
        for (offset, cpu, pid) in &series {
            insert_system(&c, t0 + *offset as f64, *cpu);
            insert_proc(&c, t0 + *offset as f64, *pid as i64, "prog", *cpu, 1_000);
        }
        let policy = RetentionPolicy::default();
        // 90 days later everything has gone through both roll-ups.
        store.rollup(NOW, &policy).unwrap();
        for table in ["system_minute", "system_hour", "process_minute", "process_hour"] {
            let bad: i64 = c
                .query_row(
                    &format!("SELECT COUNT(*) FROM {table} WHERE max_cpu < avg_cpu - 1e-9"),
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            prop_assert_eq!(bad, 0, "{}", table);
        }
        prop_assert_eq!(count(&c, "system_samples"), 0);
        prop_assert!(count(&c, "system_hour") >= 1);
    }
}
