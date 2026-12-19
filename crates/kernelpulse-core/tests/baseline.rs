//! The usual range of each program, built from the minute and hour roll-ups: the numbers, the
//! reliability threshold, the resumable steps, the drift of the memory and the hourly refresh.

use std::path::Path;
use std::time::{Duration, Instant};

use kernelpulse_core::history::store::Store;
use kernelpulse_core::history::usage::DailyMax;
use kernelpulse_core::insights::{
    BaselineBuilder, BaselineRefresh, BaselineSet, Deviation, MIN_RELIABLE_MINUTES, SharedBaseline,
    StepOutcome, compare, compute_trend,
};

const MIB: u64 = 1 << 20;
const DAY: i64 = 86_400;
const START: i64 = 1_700_000_000 - 1_700_000_000 % 3600;

/// A roll-up row to write straight into the database.
#[derive(Clone)]
struct Row {
    ts: i64,
    name: String,
    n: u32,
    cpu: f64,
    mem: u64,
    max_mem: u64,
    instances: u32,
}

impl Row {
    fn new(ts: i64, name: &str, cpu: f64, mem_mib: u64) -> Self {
        Self {
            ts,
            name: name.to_string(),
            n: 2,
            cpu,
            mem: mem_mib * MIB,
            max_mem: mem_mib * MIB,
            instances: 1,
        }
    }
}

fn seed(db: &Path, table: &str, rows: &[Row]) {
    let mut conn = rusqlite::Connection::open(db).expect("open");
    let tx = conn.transaction().expect("tx");
    {
        let mut stmt = tx
            .prepare(&format!(
                "INSERT INTO {table} (ts, name, n, avg_cpu, max_cpu, avg_mem, max_mem, \
                 avg_read_bps, max_read_bps, avg_write_bps, max_write_bps, instances) \
                 VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6, 0, 0, 0, 0, ?7)"
            ))
            .expect("prepare");
        for r in rows {
            stmt.execute(rusqlite::params![
                r.ts,
                r.name,
                r.n,
                r.cpu,
                r.mem as f64,
                r.max_mem as i64,
                r.instances
            ])
            .expect("insert");
        }
    }
    tx.commit().expect("commit");
}

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = Store::open(&dir.path().join("history.sqlite3")).expect("store");
    (dir, store)
}

fn db(dir: &tempfile::TempDir) -> std::path::PathBuf {
    dir.path().join("history.sqlite3")
}

/// `count` minutes of one program, one row per minute: the processor goes 0.0, 0.1, 0.2 ... and
/// the memory 100, 101, 102 ... MiB.
fn ramp(name: &str, count: i64) -> Vec<Row> {
    (0..count)
        .map(|i| Row::new(START + i * 60, name, i as f64 / 10.0, 100 + i as u64))
        .collect()
}

#[test]
fn the_range_is_the_median_and_the_95th_percentile_of_the_minutes() {
    let (dir, store) = store();
    seed(&db(&dir), "process_minute", &ramp("tool", 300));
    let set = BaselineSet::build(&store).expect("build");
    let range = set.get("tool").expect("a range");
    assert_eq!(range.minutes, 300);
    assert_eq!(range.days, 1);
    // 300 rows: the 150th is the median, the 285th the 95th percentile.
    assert!((range.cpu_p50 - 14.9).abs() < 0.01, "{range:?}");
    assert!((range.cpu_p95 - 28.4).abs() < 0.01, "{range:?}");
    assert_eq!(range.mem_p50, 249 * MIB);
    assert_eq!(range.mem_p95, 384 * MIB);
    assert_eq!(range.mem_max, 399 * MIB);
    assert_eq!((range.instances_p50, range.instances_p95), (1, 1));
}

#[test]
fn instances_are_the_most_that_ran_together() {
    let (dir, store) = store();
    let rows: Vec<Row> = (0..300)
        .map(|i| Row {
            instances: if i % 10 == 0 { 8 } else { 3 },
            ..Row::new(START + i * 60, "worker", 1.0, 50)
        })
        .collect();
    seed(&db(&dir), "process_minute", &rows);
    let range = *BaselineSet::build(&store).unwrap().get("worker").unwrap();
    assert_eq!((range.instances_p50, range.instances_p95), (3, 8));
}

#[test]
fn a_program_with_little_history_has_a_range_that_says_nothing() {
    let (dir, store) = store();
    seed(
        &db(&dir),
        "process_minute",
        &ramp("young", i64::from(MIN_RELIABLE_MINUTES) - 1),
    );
    let set = BaselineSet::build(&store).unwrap();
    let range = set.get("young").expect("listed, but not trusted");
    assert_eq!(range.minutes, MIN_RELIABLE_MINUTES - 1);
    assert_eq!(compare(range, 500.0, 90_000 * MIB, 9), Deviation::Unknown);
    // One more minute and it is trusted.
    seed(
        &db(&dir),
        "process_minute",
        &[Row::new(START + 10_000, "young", 1.0, 100)],
    );
    let set = BaselineSet::build(&store).unwrap();
    assert_eq!(set.get("young").unwrap().minutes, MIN_RELIABLE_MINUTES);
}

#[test]
fn an_hour_row_counts_for_the_minutes_it_stands_for() {
    let (dir, store) = store();
    // Minute rows hold 2 instants each; an hour row of 120 instants is a whole hour.
    let minutes: Vec<Row> = (0..30)
        .map(|i| Row::new(START + 10 * DAY + i * 60, "tool", 1.0, 100))
        .collect();
    let hours: Vec<Row> = (0..5)
        .map(|h| Row {
            n: 120,
            ..Row::new(START + h * 3600, "tool", 1.0, 100)
        })
        .collect();
    seed(&db(&dir), "process_minute", &minutes);
    seed(&db(&dir), "process_hour", &hours);
    let range = *BaselineSet::build(&store).unwrap().get("tool").unwrap();
    assert_eq!(range.minutes, 30 + 5 * 60);
    assert_eq!(range.days, 11);
}

#[test]
fn an_hour_that_overlaps_the_minutes_is_not_counted_twice() {
    let (dir, store) = store();
    // Two hours of minutes, and the hour row that a roll-up made of the first one meanwhile.
    seed(
        &db(&dir),
        "process_minute",
        &(0..120)
            .map(|i| Row::new(START + i * 60, "tool", 1.0, 100))
            .collect::<Vec<_>>(),
    );
    seed(
        &db(&dir),
        "process_hour",
        &[Row {
            n: 120,
            ..Row::new(START, "tool", 1.0, 100)
        }],
    );
    let range = *BaselineSet::build(&store).unwrap().get("tool").unwrap();
    assert_eq!(range.minutes, 120);
}

#[test]
fn an_empty_history_gives_an_empty_set() {
    let (_dir, store) = store();
    assert!(BaselineSet::build(&store).unwrap().is_empty());
}

fn crowd(db: &Path) {
    let rows: Vec<Row> = (0..12)
        .flat_map(|p| {
            (0..1_500).map(move |i| {
                Row::new(
                    START + i * 60,
                    &format!("prog-{p:02}"),
                    (i % 37) as f64 / 3.0,
                    100 + (i as u64 * 7 + p as u64) % 400,
                )
            })
        })
        .collect();
    seed(db, "process_minute", &rows);
}

#[test]
fn a_build_in_small_steps_gives_the_same_set_as_one_go() {
    let (dir, store) = store();
    crowd(&db(&dir));
    let whole = BaselineSet::build(&store).unwrap();
    assert_eq!(whole.get("prog-03").unwrap().minutes, 1_500);

    let mut builder = BaselineBuilder::new();
    let mut steps = 0;
    while builder.step(&store, Duration::ZERO).unwrap() == StepOutcome::More {
        steps += 1;
        assert!(steps < 10_000, "a step makes no progress");
    }
    assert!(
        steps > 10,
        "a zero budget gives one chunk per step: {steps}"
    );
    assert_eq!(builder.finish(), whole);
}

#[test]
fn a_step_stays_within_its_budget() {
    let (dir, store) = store();
    crowd(&db(&dir));
    let mut builder = BaselineBuilder::new();
    let budget = Duration::from_millis(5);
    let mut longest = Duration::ZERO;
    loop {
        let start = Instant::now();
        let outcome = builder.step(&store, budget).unwrap();
        longest = longest.max(start.elapsed());
        if outcome == StepOutcome::Done {
            break;
        }
    }
    // The budget, plus the read of one chunk, with a wide margin for a loaded machine.
    assert!(longest < budget + Duration::from_millis(100), "{longest:?}");
}

#[test]
fn a_build_that_is_dropped_leaves_the_store_and_nothing_else_changed() {
    let (dir, store) = store();
    crowd(&db(&dir));
    let mut builder = BaselineBuilder::new();
    assert_eq!(
        builder.step(&store, Duration::ZERO).unwrap(),
        StepOutcome::More
    );
    drop(builder);
    // A new build starts over and is complete.
    assert_eq!(
        BaselineSet::build(&store)
            .unwrap()
            .get("prog-00")
            .unwrap()
            .minutes,
        1_500
    );
}

// ---- Drift ----

fn days(maxima: &[u64]) -> Vec<DailyMax> {
    maxima
        .iter()
        .enumerate()
        .map(|(i, mem)| DailyMax {
            day: 19_700 + i as i64,
            mem: mem * MIB,
        })
        .collect()
}

#[test]
fn a_trend_needs_three_days() {
    assert_eq!(compute_trend(&[]), None);
    assert_eq!(compute_trend(&days(&[100, 110])), None);
    assert!(compute_trend(&days(&[100, 110, 120])).is_some());
}

#[test]
fn a_steady_growth_is_a_slope_per_day() {
    let trend = compute_trend(&days(&[100, 150, 200, 250, 300])).unwrap();
    assert!((trend.mem_bytes_per_day - (50 * MIB) as f64).abs() < 1.0);
    assert_eq!(trend.days, 5);
    assert!(trend.r2 > 0.99);
    assert!(!trend.is_stable());
}

#[test]
fn only_the_last_two_weeks_count() {
    // Twenty days: a fall, then a flat fortnight. The fall is older than 14 days.
    let mut maxima: Vec<u64> = (0..6).map(|i| 900 - i * 100).collect();
    maxima.extend([300; 14]);
    let trend = compute_trend(&days(&maxima)).unwrap();
    assert_eq!(trend.days, 14);
    assert!(trend.mem_bytes_per_day.abs() < 1.0);
    assert!(trend.is_stable());
}

#[test]
fn a_slope_inside_the_noise_is_stable() {
    // Growing by a few hundred kilobytes a day is the noise of a program in use.
    let trend = compute_trend(&[
        DailyMax {
            day: 1,
            mem: 500 * MIB,
        },
        DailyMax {
            day: 2,
            mem: 500 * MIB + 300_000,
        },
        DailyMax {
            day: 3,
            mem: 500 * MIB + 600_000,
        },
    ])
    .unwrap();
    assert!(trend.is_stable());
}

#[test]
fn days_that_a_line_does_not_follow_are_stable_whatever_the_slope() {
    let trend = compute_trend(&days(&[100, 900, 120, 880, 100, 900, 150])).unwrap();
    assert!(trend.r2 < 0.5, "{trend:?}");
    assert!(trend.is_stable());
}

#[test]
fn the_daily_maxima_come_from_both_roll_ups() {
    let (dir, store) = store();
    let mut minutes = vec![
        Row::new(START + 10 * DAY, "tool", 1.0, 300),
        Row::new(START + 10 * DAY + 60, "tool", 1.0, 350),
        Row::new(START + 11 * DAY, "tool", 1.0, 200),
        Row::new(START + 11 * DAY, "other", 1.0, 9_000),
    ];
    minutes[0].max_mem = 310 * MIB;
    seed(&db(&dir), "process_minute", &minutes);
    seed(
        &db(&dir),
        "process_hour",
        &[Row::new(START + 8 * DAY, "tool", 1.0, 250)],
    );
    let maxima = store
        .daily_memory_maxima("tool", (START - DAY) as f64)
        .unwrap();
    let mems: Vec<u64> = maxima.iter().map(|d| d.mem / MIB).collect();
    assert_eq!(mems, [250, 350, 200]);
    assert!(maxima.windows(2).all(|w| w[0].day < w[1].day));
    // Since a later time, the older days are gone.
    let later = store
        .daily_memory_maxima("tool", (START + 10 * DAY) as f64)
        .unwrap();
    assert_eq!(later.len(), 2);
}

// ---- The shared handle and the hourly refresh ----

#[test]
fn the_shared_set_is_replaced_whole() {
    let shared = SharedBaseline::default();
    let first = shared.get();
    assert!(first.is_empty());
    let other = shared.clone();
    other.set(std::sync::Arc::new(BaselineSet::from_ranges([(
        "tool".to_string(),
        *seeded_range(),
    )])));
    // The set the first reader holds is untouched, the next reader sees the new one.
    assert!(first.is_empty());
    assert!(shared.get().get("tool").is_some());
}

fn seeded_range() -> &'static kernelpulse_core::insights::UsualRange {
    static RANGE: kernelpulse_core::insights::UsualRange = kernelpulse_core::insights::UsualRange {
        minutes: 1_000,
        days: 3,
        cpu_p50: 1.0,
        cpu_p95: 2.0,
        mem_p50: 1,
        mem_p95: 2,
        mem_max: 3,
        instances_p50: 1,
        instances_p95: 1,
    };
    &RANGE
}

const NOW: f64 = 1_800_000_000.0;
const STEP: Duration = Duration::from_millis(25);

/// Ticks until a set comes out, one second apart; returns it with the time it came out.
fn run_to_the_end(
    refresh: &mut BaselineRefresh,
    store: &Store,
    mut now: f64,
    enabled: bool,
) -> (Option<BaselineSet>, f64) {
    for _ in 0..10_000 {
        if let Some(set) = refresh.tick(store, now, enabled, Duration::ZERO) {
            return (Some(set), now);
        }
        now += 1.0;
        if now > NOW + 100_000.0 {
            break;
        }
    }
    (None, now)
}

#[test]
fn the_refresh_waits_for_the_startup_burst_then_builds_a_step_at_a_time() {
    let (dir, store) = store();
    crowd(&db(&dir));
    let mut refresh = BaselineRefresh::new();
    for secs in 0..59 {
        assert!(
            refresh
                .tick(&store, NOW + f64::from(secs), true, STEP)
                .is_none(),
            "nothing runs in the first minute"
        );
    }
    // With no time at all per step, the build takes many cycles and only the last one answers.
    let (set, at) = run_to_the_end(&mut refresh, &store, NOW + 60.0, true);
    let set = set.expect("a finished set");
    assert!(at > NOW + 70.0, "the build was spread over cycles: {at}");
    assert_eq!(set.get("prog-00").unwrap().minutes, 1_500);
}

#[test]
fn the_refresh_starts_a_build_once_an_hour_at_most() {
    let (dir, store) = store();
    crowd(&db(&dir));
    let mut refresh = BaselineRefresh::new();
    assert!(refresh.tick(&store, NOW, true, STEP).is_none());
    let (first, at) = run_to_the_end(&mut refresh, &store, NOW + 60.0, true);
    assert!(first.is_some());
    // Within the hour that followed the start of the first build nothing is built again.
    for secs in 0..3_000 {
        assert!(
            refresh
                .tick(&store, at + f64::from(secs), true, Duration::from_secs(1))
                .is_none()
        );
    }
    let (second, _) = run_to_the_end(&mut refresh, &store, NOW + 60.0 + 3_600.0, true);
    assert!(second.is_some(), "a build an hour after the first started");
}

#[test]
fn nothing_runs_while_the_analysis_is_off() {
    let (dir, store) = store();
    crowd(&db(&dir));
    let mut refresh = BaselineRefresh::new();
    for secs in (0..20_000).step_by(100) {
        assert!(
            refresh
                .tick(&store, NOW + f64::from(secs), false, Duration::from_secs(1))
                .is_none()
        );
    }
    // Switched on, it starts as at launch: after the first minute.
    assert!(refresh.tick(&store, NOW + 30_000.0, true, STEP).is_none());
    let (set, _) = run_to_the_end(&mut refresh, &store, NOW + 30_060.0, true);
    assert!(set.is_some());
}

#[test]
fn a_build_that_fails_leaves_the_previous_set_to_the_caller() {
    let (dir, store) = store();
    crowd(&db(&dir));
    let mut refresh = BaselineRefresh::new();
    assert!(refresh.tick(&store, NOW, true, STEP).is_none());
    // The history table goes away under the build: the step fails, no set comes out.
    rusqlite::Connection::open(db(&dir))
        .unwrap()
        .execute("DROP TABLE process_minute", [])
        .unwrap();
    let (set, _) = run_to_the_end(&mut refresh, &store, NOW + 60.0, true);
    assert!(set.is_none());
}

// ---- Cost ----

/// Cost of a build on a database of the size of five days of the real one: 288 programs, about
/// 115 000 minute rows. Run by hand: `cargo test -p kernelpulse-core --test baseline --release
/// -- --ignored --nocapture cost_of_a_full_build`.
#[test]
#[ignore = "a measure, run by hand"]
fn cost_of_a_full_build() {
    let (dir, store) = store();
    let rows: Vec<Row> = (0..7_200_i64)
        .flat_map(|m| {
            (0..288_i64)
                .filter(move |p| (m + p) % 18 == 0)
                .map(move |p| {
                    Row::new(
                        START + m * 60,
                        &format!("program-{p:03}.exe"),
                        0.1 + ((m * 31 + p * 17) % 100) as f64 / 10.0,
                        100 + ((m * 7 + p) % 400) as u64,
                    )
                })
        })
        .collect();
    seed(&db(&dir), "process_minute", &rows);
    println!("rows: {}", rows.len());

    let start = Instant::now();
    let whole = BaselineSet::build(&store).unwrap();
    println!("one go: {:?} for {} programs", start.elapsed(), 288);
    assert!(whole.get("program-000.exe").is_some());

    let mut builder = BaselineBuilder::new();
    let (mut longest, mut steps, mut total) = (Duration::ZERO, 0, Duration::ZERO);
    loop {
        let start = Instant::now();
        let outcome = builder.step(&store, STEP).unwrap();
        let took = start.elapsed();
        longest = longest.max(took);
        total += took;
        steps += 1;
        if outcome == StepOutcome::Done {
            break;
        }
    }
    println!("25 ms steps: {steps} steps, {total:?} in all, longest {longest:?}");

    let start = Instant::now();
    let maxima = store.daily_memory_maxima("program-007.exe", 0.0).unwrap();
    println!(
        "daily maxima of one program: {:?} ({} days)",
        start.elapsed(),
        maxima.len()
    );
}
