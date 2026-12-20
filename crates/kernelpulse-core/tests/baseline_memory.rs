//! The build of the usual ranges holds memory for the programs, not for the rows it reads: the
//! collector has a budget of 25 MB in all, and the interface builds its own copy.

use std::path::Path;
use std::time::{Duration, Instant};

use kernelpulse_core::history::store::Store;
use kernelpulse_core::insights::{BaselineBuilder, StepOutcome};

const MIB: u64 = 1 << 20;
const START: i64 = 1_700_000_000 - 1_700_000_000 % 3600;
const STEP: Duration = Duration::from_millis(25);

/// One roll-up row: time, program number, instants it stands for, % of one core, bytes.
type Row = (i64, i64, u32, f64, u64);

fn seed(db: &Path, table: &str, rows: impl Iterator<Item = Row>) -> usize {
    let mut conn = rusqlite::Connection::open(db).expect("open");
    let tx = conn.transaction().expect("tx");
    let mut count = 0;
    {
        let mut stmt = tx
            .prepare(&format!(
                "INSERT INTO {table} (ts, name, n, avg_cpu, max_cpu, avg_mem, max_mem, \
                 avg_read_bps, max_read_bps, avg_write_bps, max_write_bps, instances) \
                 VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6, 0, 0, 0, 0, ?7)"
            ))
            .expect("prepare");
        for (ts, program, n, cpu, mem) in rows {
            stmt.execute(rusqlite::params![
                ts,
                format!("program-{program:03}.exe"),
                n,
                cpu,
                mem as f64,
                mem as i64,
                1 + program % 4
            ])
            .expect("insert");
            count += 1;
        }
    }
    tx.commit().expect("commit");
    count
}

/// `days` days of minute rows, `per_minute` programs a minute out of `programs`.
fn minutes(days: i64, per_minute: i64, programs: i64) -> impl Iterator<Item = Row> {
    (0..days * 1_440).flat_map(move |m| {
        (0..per_minute).map(move |k| {
            let p = (m * 7 + k * 19) % programs;
            (
                START + m * 60,
                p,
                2,
                0.05 + ((m * 31 + p * 17) % 1_000) as f64 / 40.0,
                (100 + (m * 7 + p) as u64 % 400) * MIB,
            )
        })
    })
}

/// `days` days of hour rows (older than the minute rows), `per_hour` programs an hour.
fn hours(days: i64, per_hour: i64, programs: i64) -> impl Iterator<Item = Row> {
    (0..days * 24).flat_map(move |h| {
        (0..per_hour).map(move |k| {
            let p = (h * 11 + k * 13) % programs;
            (
                START - (days * 24 - h) * 3_600,
                p,
                120,
                0.05 + ((h * 31 + p * 17) % 1_000) as f64 / 40.0,
                (100 + (h * 7 + p) as u64 % 400) * MIB,
            )
        })
    })
}

/// A build of everything `store` holds, in steps of 25 ms: the most heap the builder reported
/// between two steps, and the time the steps took in all.
fn build(store: &Store) -> (usize, Duration) {
    let mut builder = BaselineBuilder::new();
    let (mut peak, mut busy) = (0, Duration::ZERO);
    loop {
        let start = Instant::now();
        let outcome = builder.step(store, STEP).expect("a step");
        busy += start.elapsed();
        peak = peak.max(builder.heap_bytes());
        if outcome == StepOutcome::Done {
            return (peak, busy);
        }
    }
}

fn store_with(
    minute_rows: impl Iterator<Item = Row>,
    hour_rows: impl Iterator<Item = Row>,
) -> (tempfile::TempDir, Store, usize) {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("history.sqlite3");
    drop(Store::open(&db).expect("store"));
    let rows = seed(&db, "process_minute", minute_rows) + seed(&db, "process_hour", hour_rows);
    let store = Store::open_read_only(&db).expect("read-only store");
    (dir, store, rows)
}

#[test]
fn a_build_over_300_000_rows_holds_less_than_2_mib() {
    // 288 programs, 100 000 hour rows and 200 000 minute rows.
    let (_dir, store, rows) = store_with(
        minutes(5, 28, 288).take(200_000),
        hours(100, 42, 288).take(100_000),
    );
    assert_eq!(rows, 300_000);
    let (peak, _) = build(&store);
    assert!(peak < 2 * MIB as usize, "the build held {peak} bytes");
    assert!(peak > 0, "the builder does not report its memory");
}

#[test]
fn the_memory_follows_the_programs_not_the_rows() {
    let held = |per_minute: i64, programs: i64| {
        let (_dir, store, _) = store_with(minutes(5, per_minute, programs), std::iter::empty());
        build(&store).0
    };
    // Four times the rows of the same programs: about the same memory.
    let (few, many) = (held(2, 100), held(8, 100));
    assert!(many < few * 2, "{few} bytes for 2 a minute, {many} for 8");
    // Ten times the programs: the memory grows with them, in proportion.
    let crowded = held(8, 1_000);
    assert!(
        crowded > many * 3,
        "{many} bytes for 100 programs, {crowded} for 1000"
    );
    assert!(
        crowded < many * 12,
        "{many} bytes for 100 programs, {crowded} for 1000"
    );
}

/// Cost of the build on the biggest history the Standard retention keeps: 14 days of minute
/// rows (16 programs a minute) and 90 days of hour rows (40 programs an hour). Run by hand:
/// `cargo test -p kernelpulse-core --test baseline_memory --release -- --ignored --nocapture`.
#[test]
#[ignore = "a measure, run by hand"]
fn cost_of_a_build_on_the_largest_standard_history() {
    let (_dir, store, rows) = store_with(minutes(14, 16, 300), hours(90, 40, 400));
    println!("rows: {rows}");
    let (peak, busy) = build(&store);
    println!("25 ms steps: {busy:?} busy, the builder held {peak} bytes at most");
}
