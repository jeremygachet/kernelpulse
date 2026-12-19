//! Curves of the history: bounded number of points, every tier read, holes that can be told from
//! wide slices, live tail, and the cost of the queries on 30 days of records.

use std::time::Instant;

use kernelpulse_core::history::buffer::PendingRow;
use kernelpulse_core::history::curve::{CurvePoint, Measure, Sample};
use kernelpulse_core::history::store::Store;
use kernelpulse_core::history::store::persist::ProcessRow;
use kernelpulse_core::model::{ProcEvent, ProcEventKind, SystemStats};
use kernelpulse_core::retention::RetentionPolicy;
use rusqlite::Connection;

/// A multiple of one hour and of one day.
const T0: f64 = 1_700_006_400.0;
const HOUR: f64 = 3_600.0;
const DAY: f64 = 86_400.0;

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("history.sqlite3")).unwrap();
    (dir, store)
}

fn stats(ts: f64, cpu: f32) -> SystemStats {
    SystemStats {
        ts,
        cpu_total: cpu,
        mem_used: 4 << 30,
        mem_total: 16 << 30,
        ..Default::default()
    }
}

/// One system sample every `step` seconds over `from..to`.
fn record(store: &mut Store, from: f64, to: f64, step: f64, cpu: f32) {
    let mut ts = from;
    while ts < to {
        store.record_system(&stats(ts, cpu)).unwrap();
        ts += step;
    }
}

fn system(store: &Store, range: (f64, f64), points: usize) -> Vec<CurvePoint> {
    store
        .curve(Measure::System, range, points, &[], &[])
        .unwrap()
}

#[test]
fn a_hole_in_the_recording_is_visible_in_the_covered_instants() {
    let (_dir, mut store) = store();
    record(&mut store, T0, T0 + 600.0, 10.0, 10.0);
    record(&mut store, T0 + 1_800.0, T0 + 2_400.0, 10.0, 20.0);
    let curve = system(&store, (T0, T0 + 2_400.0), 100);
    let holes: Vec<(f64, f64)> = curve
        .windows(2)
        .map(|w| (w[0].last, w[1].first))
        .filter(|(a, b)| b - a > 30.0)
        .collect();
    assert_eq!(holes, [(T0 + 590.0, T0 + 1_800.0)]);
    // No slice mixes the two sides.
    assert!(
        curve
            .iter()
            .all(|p| p.values[0] == 10.0 || p.values[0] == 20.0)
    );
}

#[test]
fn a_rolled_up_hour_covers_the_whole_hour() {
    let (_dir, mut store) = store();
    let now = T0 + 60.0 * DAY;
    record(&mut store, T0, T0 + HOUR, 60.0, 10.0);
    store.rollup(now, &RetentionPolicy::default()).unwrap();
    // The period starts in the middle of the hour: the hour is still part of it.
    let curve = system(&store, (T0 + 1_800.0, T0 + 2.0 * HOUR), 10);
    assert_eq!(curve.len(), 1, "{curve:?}");
    assert_eq!(curve[0].values[0], 10.0);
    assert_eq!(curve[0].first, T0 + 1_800.0, "nothing before the period");
    assert_eq!(curve[0].last, T0 + HOUR);
}

#[test]
fn the_number_of_points_is_bounded() {
    let (_dir, mut store) = store();
    record(&mut store, T0, T0 + 3.0 * HOUR, 5.0, 10.0);
    for points in [1, 50, 500] {
        let curve = system(&store, (T0, T0 + 3.0 * HOUR), points);
        assert_eq!(curve.len(), points);
        assert!(curve.windows(2).all(|w| w[0].ts < w[1].ts));
    }
}

#[test]
fn live_samples_only_extend_the_curve() {
    let (_dir, mut store) = store();
    record(&mut store, T0, T0 + 100.0, 10.0, 10.0);
    let pending = [PendingRow::System(stats(T0 + 100.0, 20.0))];
    // The memory of the interface overlaps what is stored and what waits.
    let live: Vec<Sample> = (0..140).map(|i| (T0 + f64::from(i), [30.0, 0.0])).collect();
    let range = (T0, T0 + 140.0);
    let curve = store
        .curve(Measure::System, range, 140, &pending, &live)
        .unwrap();
    let cpu_at = |ts: f64| curve.iter().find(|p| p.ts == ts).map(|p| p.values[0]);
    assert_eq!(cpu_at(T0 + 90.0), Some(10.0));
    assert_eq!(cpu_at(T0 + 95.0), None, "the stored part is not mixed");
    assert_eq!(cpu_at(T0 + 100.0), Some(20.0));
    assert_eq!(cpu_at(T0 + 101.0), Some(30.0));
    assert_eq!(curve.last().unwrap().ts, T0 + 139.0);
}

#[test]
fn oldest_instant_comes_from_any_tier() {
    let (_dir, mut store) = store();
    assert_eq!(store.oldest_ts().unwrap(), None);
    let now = T0 + 60.0 * DAY;
    record(&mut store, now - 100.0, now, 10.0, 10.0);
    assert_eq!(store.oldest_ts().unwrap(), Some(now - 100.0));
    record(&mut store, T0 + 5.0, T0 + HOUR, 60.0, 10.0);
    store.rollup(now, &RetentionPolicy::default()).unwrap();
    assert_eq!(store.oldest_ts().unwrap(), Some(T0));
}

#[test]
fn lists_stop_at_the_end_of_the_period() {
    let (_dir, mut store) = store();
    let row = |name: &str| ProcessRow {
        pid: 1,
        name: name.into(),
        cpu: 10.0,
        mem: 1,
        read_bps: 0.0,
        write_bps: 0.0,
    };
    for (ts, name) in [
        (T0, "before"),
        (T0 + 100.0, "inside"),
        (T0 + 200.0, "after"),
    ] {
        store.record_process_rows(ts, &[row(name)]).unwrap();
        store
            .record_events(&[ProcEvent {
                ts,
                pid: 1,
                name: name.into(),
                kind: ProcEventKind::Started,
                lifetime: 0.0,
                cmd: String::new(),
                parent: String::new(),
            }])
            .unwrap();
    }
    let range = (T0 + 50.0, T0 + 150.0);
    let top = store.top_consumers(range, 10).unwrap();
    assert_eq!(top.len(), 1);
    assert_eq!(top[0].name, "inside");
    let events = store.recent_events(range, 10).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].name, "inside");
}

/// 30 days recorded with the standard retention: 24 h of raw system samples every 10 s then
/// minutes; 6 h of raw samples of 40 programs every 30 s, then minutes up to 14 days, then hours.
/// `now` is `T0 + 30 days`.
fn thirty_days(conn: &Connection) {
    conn.execute_batch(&format!(
        "BEGIN;
         WITH RECURSIVE s(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM s WHERE i < 8639)
         INSERT INTO system_samples
             SELECT {now} - 86400 + i * 10, i % 100, (i % 16) << 30, 16 << 30, 0, 0 FROM s;
         WITH RECURSIVE s(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM s WHERE i < 41759)
         INSERT INTO system_minute
             SELECT {start} + i * 60, 6, i % 100, 100, (i % 16) << 30, 16 << 30, 16 << 30,
                    0, 0, 0, 0 FROM s;
         WITH RECURSIVE s(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM s WHERE i < 719),
              p(k) AS (SELECT 0 UNION ALL SELECT k + 1 FROM p WHERE k < 39)
         INSERT INTO process_samples
             SELECT {now} - 21600 + i * 30, 100 + k, 'program-' || k, k, k << 20, 1000, 500
             FROM s, p;
         WITH RECURSIVE s(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM s WHERE i < 19799),
              p(k) AS (SELECT 0 UNION ALL SELECT k + 1 FROM p WHERE k < 39)
         INSERT INTO process_minute
             SELECT {now} - 14 * 86400 + i * 60, 'program-' || k, 2, k, k, k << 20, k << 20,
                    1000, 1000, 500, 500, 1 FROM s, p;
         WITH RECURSIVE s(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM s WHERE i < 383),
              p(k) AS (SELECT 0 UNION ALL SELECT k + 1 FROM p WHERE k < 39)
         INSERT INTO process_hour
             SELECT {start} + i * 3600, 'program-' || k, 120, k, k, k << 20, k << 20,
                    1000, 1000, 500, 500, 1 FROM s, p;
         COMMIT;",
        start = T0 as i64,
        now = (T0 + 30.0 * DAY) as i64,
    ))
    .unwrap();
}

/// The queries of the longest period, on a database of the size 30 days of use gives. The times
/// are printed (`--nocapture`); the bound only catches a query that stopped using its index.
#[test]
fn thirty_days_give_bounded_curves_in_bounded_time() {
    let (dir, store) = store();
    let path = dir.path().join("history.sqlite3");
    thirty_days(&Connection::open(&path).unwrap());
    let now = T0 + 30.0 * DAY;
    println!("database: {} KiB", store.size_bytes().unwrap() / 1024);
    for (label, span) in [
        ("5 min", 300.0),
        ("1 h", HOUR),
        ("1 day", DAY),
        ("14 days", 14.0 * DAY),
        ("30 days", 30.0 * DAY),
    ] {
        let range = (now - span, now);
        for measure in [
            Measure::System,
            Measure::Disk,
            Measure::Program("program-7"),
        ] {
            let started = Instant::now();
            let curve = store.curve(measure, range, 500, &[], &[]).unwrap();
            let took = started.elapsed();
            println!("{label:>8} {measure:?}: {} points, {took:?}", curve.len());
            assert!(!curve.is_empty() && curve.len() <= 500);
            assert!(took.as_secs() < 10, "{label} {measure:?}: {took:?}");
        }
        let started = Instant::now();
        let top = store.top_consumers(range, 60).unwrap();
        println!("{label:>8} top consumers: {:?}", started.elapsed());
        assert_eq!(top.len(), 40);
    }
    let started = Instant::now();
    assert_eq!(store.oldest_ts().unwrap(), Some(T0));
    println!("oldest instant: {:?}", started.elapsed());

    // Nothing was lost on the way: the whole period is covered without a hole.
    let curve = store
        .curve(Measure::System, (T0, now), 500, &[], &[])
        .unwrap();
    assert_eq!(curve.len(), 500);
    assert!(curve.windows(2).all(|w| w[1].first - w[0].last <= 30.0));
}
