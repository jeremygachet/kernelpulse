//! The usual range of each program, built from the minute and hour roll-ups: the numbers, the
//! reliability threshold, the resumable steps, the drift of the memory and the hourly refresh.

use std::path::Path;
use std::time::{Duration, Instant};

use kernelpulse_core::history::store::Store;
use kernelpulse_core::history::usage::DailyMax;
use kernelpulse_core::insights::{
    BaselineBuilder, BaselineSet, BaselineWork, Deviation, MIN_RELIABLE_MINUTES, SharedBaseline,
    StepOutcome, baseline_schedule, baseline_work_factory, compare, compute_trend,
};
use kernelpulse_core::ipc::server::JobsAccess;
use kernelpulse_core::jobs::{
    Conditions, JobAction, JobHost, JobKind, JobState, JobWork, StepOutcome as JobStep, Trigger,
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

/// What the histograms of the build may be off by, relative to the exact value: half a bin.
const BIN_ERROR: f64 = 0.03;

/// Asserts that `actual` is the exact `expected`, give or take the width of a bin.
fn near(what: &str, actual: f64, expected: f64) {
    let error = (actual - expected).abs() / expected.abs().max(f64::MIN_POSITIVE);
    assert!(
        error <= BIN_ERROR,
        "{what}: {actual} against the exact {expected} ({:.2} % off)",
        error * 100.0
    );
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
    near("cpu p50", f64::from(range.cpu_p50), 14.9);
    near("cpu p95", f64::from(range.cpu_p95), 28.4);
    near("mem p50", range.mem_p50 as f64, (249 * MIB) as f64);
    near("mem p95", range.mem_p95 as f64, (384 * MIB) as f64);
    // The largest value is read from the rows, not from the bins.
    assert_eq!(range.mem_max, 399 * MIB);
    assert_eq!((range.instances_p50, range.instances_p95), (1, 1));
}

#[test]
fn a_steady_program_has_exact_numbers() {
    let (dir, store) = store();
    let rows: Vec<Row> = (0..300)
        .map(|i| Row::new(START + i * 60, "steady", 3.3, 123))
        .collect();
    seed(&db(&dir), "process_minute", &rows);
    let range = *BaselineSet::build(&store).unwrap().get("steady").unwrap();
    // One value only: the bin is read back as that value, not as its centre.
    assert_eq!(range.cpu_p50, 3.3);
    assert_eq!(range.cpu_p95, 3.3);
    assert_eq!((range.mem_p50, range.mem_p95), (123 * MIB, 123 * MIB));
}

#[test]
fn an_idle_program_has_a_range_of_zero() {
    let (dir, store) = store();
    let rows: Vec<Row> = (0..300)
        .map(|i| Row::new(START + i * 60, "idle", 0.0, 8))
        .collect();
    seed(&db(&dir), "process_minute", &rows);
    let range = *BaselineSet::build(&store).unwrap().get("idle").unwrap();
    assert_eq!((range.cpu_p50, range.cpu_p95), (0.0, 0.0));
}

/// A deterministic source of numbers in [0, 1): the same series on every run.
fn unit_series(seed: u64) -> impl Iterator<Item = f64> {
    let mut x = seed;
    std::iter::repeat_with(move || {
        x = x
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (x >> 11) as f64 / (1u64 << 53) as f64
    })
}

/// The first value, in order, below which the weights add up to the share `q` of the total.
fn exact_quantile<T: Copy + PartialOrd>(values: &mut [(T, u32)], q: f64) -> T {
    values.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let total: u64 = values.iter().map(|v| u64::from(v.1)).sum();
    let target = ((q * total as f64).ceil() as u64).max(1);
    let mut seen = 0;
    values
        .iter()
        .find(|v| {
            seen += u64::from(v.1);
            seen >= target
        })
        .unwrap()
        .0
}

#[test]
fn the_quantiles_stay_within_a_bin_of_the_exact_ones() {
    let (dir, store) = store();
    // Skewed series, minutes and hours: what the histogram has to read back.
    let mut dice = unit_series(7);
    let mut minute_rows = Vec::new();
    let mut hour_rows = Vec::new();
    for i in 0..4_000 {
        let (a, b, c) = (
            dice.next().unwrap(),
            dice.next().unwrap(),
            dice.next().unwrap(),
        );
        minute_rows.push(Row {
            mem: (20.0 * MIB as f64 + 3_000.0 * MIB as f64 * b * b) as u64,
            instances: 1 + (c * 6.0) as u32,
            ..Row::new(
                START + 10 * DAY + i * 60,
                "skewed",
                0.05 + 40.0 * a * a * a,
                0,
            )
        });
    }
    for h in 0..60 {
        let (a, b) = (dice.next().unwrap(), dice.next().unwrap());
        hour_rows.push(Row {
            n: 120,
            mem: (50.0 * MIB as f64 + 800.0 * MIB as f64 * b) as u64,
            ..Row::new(START + h * 3600, "skewed", 0.1 + 6.0 * a, 0)
        });
    }
    seed(&db(&dir), "process_minute", &minute_rows);
    seed(&db(&dir), "process_hour", &hour_rows);
    let range = *BaselineSet::build(&store).unwrap().get("skewed").unwrap();

    // An hour row of 120 instants stands for 60 minutes of 2 instants.
    let weighted = |rows: &[Row], weight: u32| -> Vec<(Row, u32)> {
        rows.iter().map(|r| (r.clone(), weight)).collect()
    };
    let mut all = weighted(&minute_rows, 1);
    all.extend(weighted(&hour_rows, 60));
    let mut cpu: Vec<(f32, u32)> = all.iter().map(|(r, w)| (r.cpu as f32, *w)).collect();
    let mut mem: Vec<(u64, u32)> = all.iter().map(|(r, w)| (r.mem, *w)).collect();
    let mut instances: Vec<(u32, u32)> = all.iter().map(|(r, w)| (r.instances, *w)).collect();
    assert_eq!(range.minutes, 4_000 + 60 * 60);
    near(
        "cpu p50",
        f64::from(range.cpu_p50),
        f64::from(exact_quantile(&mut cpu, 0.5)),
    );
    near(
        "cpu p95",
        f64::from(range.cpu_p95),
        f64::from(exact_quantile(&mut cpu, 0.95)),
    );
    near(
        "mem p50",
        range.mem_p50 as f64,
        exact_quantile(&mut mem, 0.5) as f64,
    );
    near(
        "mem p95",
        range.mem_p95 as f64,
        exact_quantile(&mut mem, 0.95) as f64,
    );
    // Counts of instances are whole numbers: read back exactly.
    assert_eq!(range.instances_p50, exact_quantile(&mut instances, 0.5));
    assert_eq!(range.instances_p95, exact_quantile(&mut instances, 0.95));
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

/// Steps of `work` with no time at all per step, until it is done: how many it took.
fn run_work(work: &mut BaselineWork) -> anyhow::Result<u32> {
    for steps in 1..10_000 {
        if work.step(Duration::ZERO)? == JobStep::Done {
            return Ok(steps);
        }
    }
    panic!("the work never ended");
}

#[test]
fn the_work_builds_a_step_at_a_time_and_swaps_the_set_only_when_done() {
    let (dir, store) = store();
    crowd(&db(&dir));
    let target = SharedBaseline::default();
    let old = std::sync::Arc::new(BaselineSet::from_ranges([(
        "old".to_string(),
        *seeded_range(),
    )]));
    target.set(old.clone());
    let mut work = BaselineWork::new(store, target.clone());
    // Each step reads one chunk at least; the set in use stays the old one until the last.
    assert!(matches!(
        work.step(Duration::ZERO).unwrap(),
        JobStep::More { .. }
    ));
    assert!(std::sync::Arc::ptr_eq(&target.get(), &old));
    let steps = run_work(&mut work).unwrap();
    assert!(steps > 1, "the build was spread over steps");
    let set = target.get();
    assert_eq!(set.get("prog-00").unwrap().minutes, 1_500);
    assert!(
        set.get("old").is_none(),
        "the finished set replaces the old one"
    );
}

#[test]
fn a_step_never_works_longer_than_the_budget_of_a_build_step() {
    let (dir, store) = store();
    crowd(&db(&dir));
    let mut work = BaselineWork::new(store, SharedBaseline::default());
    // The collector hands out 50 ms; a build step takes 25 ms of them at most.
    let started = Instant::now();
    work.step(Duration::from_secs(60)).unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    assert!(
        work.step(Duration::from_secs(60)).is_ok(),
        "a step goes on from where the last one stopped"
    );
}

#[test]
fn the_checkpoint_is_a_short_text_and_a_resumed_work_starts_again() {
    let (dir, _store) = store();
    crowd(&db(&dir));
    let target = SharedBaseline::default();
    let factory = baseline_work_factory(db(&dir), target.clone());
    let mut work = factory("").unwrap();
    work.step(Duration::ZERO).unwrap();
    let checkpoint = work.checkpoint();
    assert!(
        !checkpoint.is_empty() && checkpoint.len() < 40,
        "{checkpoint}"
    );
    // After a restart the builder is rebuilt from scratch whatever the checkpoint says, and it
    // finishes with the same numbers.
    let mut again = factory(&checkpoint).unwrap();
    while again.step(Duration::ZERO).unwrap() != JobStep::Done {}
    assert_eq!(target.get().get("prog-00").unwrap().minutes, 1_500);
}

#[test]
fn a_work_on_a_history_that_cannot_be_opened_fails_to_start() {
    let dir = tempfile::tempdir().unwrap();
    let factory = baseline_work_factory(dir.path().join("none.sqlite3"), SharedBaseline::default());
    assert!(factory("").is_err());
}

#[test]
fn a_build_that_fails_leaves_the_previous_set_in_place() {
    let (dir, store) = store();
    crowd(&db(&dir));
    let target = SharedBaseline::default();
    let old = std::sync::Arc::new(BaselineSet::from_ranges([(
        "old".to_string(),
        *seeded_range(),
    )]));
    target.set(old.clone());
    let mut work = BaselineWork::new(store, target.clone());
    // The history table goes away under the build: the step fails, the set is not touched.
    rusqlite::Connection::open(db(&dir))
        .unwrap()
        .execute("DROP TABLE process_minute", [])
        .unwrap();
    assert!(run_work(&mut work).is_err());
    assert!(std::sync::Arc::ptr_eq(&target.get(), &old));
}

// ---- The hourly task made by the host ----

fn live(host: &JobHost) -> usize {
    host.list()
        .iter()
        .filter(|j| j.kind == JobKind::BaselineRefresh && j.state != JobState::Done)
        .count()
}

#[test]
fn the_host_creates_the_refresh_a_minute_after_the_start_then_once_an_hour() {
    let host = JobHost::new();
    let mut every = baseline_schedule();
    for secs in 0..59 {
        assert_eq!(every.tick(&host, NOW + f64::from(secs), true), None);
    }
    assert!(host.list().is_empty(), "nothing in the first minute");
    let id = every.tick(&host, NOW + 60.0, true).expect("the first task");
    let list = host.list();
    assert_eq!(list[0].id, id);
    assert_eq!(list[0].kind, JobKind::BaselineRefresh);
    assert_eq!(list[0].trigger, Trigger::Now);
    assert_eq!(list[0].conditions, Conditions::default());
    // Finished, and nothing new within the hour that followed its creation.
    host.control(id, JobAction::Cancel).unwrap();
    for secs in (61..3_660).step_by(7) {
        assert_eq!(every.tick(&host, NOW + f64::from(secs), true), None);
    }
    assert!(
        every.tick(&host, NOW + 3_660.0, true).is_some(),
        "an hour on"
    );
}

#[test]
fn a_refresh_that_is_still_there_is_not_made_twice() {
    let host = JobHost::new();
    let mut every = baseline_schedule();
    assert_eq!(every.tick(&host, NOW, true), None);
    let first = every.tick(&host, NOW + 60.0, true).unwrap();
    // The user suspended it: it is not over, so the hour passes without a second one.
    host.control(first, JobAction::Suspend).unwrap();
    assert_eq!(every.tick(&host, NOW + 3_700.0, true), None);
    assert_eq!(live(&host), 1);
    host.control(first, JobAction::Cancel).unwrap();
    assert!(every.tick(&host, NOW + 7_400.0, true).is_some());
}

#[test]
fn nothing_is_made_while_the_analysis_is_off_and_it_starts_as_at_launch_when_on() {
    let host = JobHost::new();
    let mut every = baseline_schedule();
    for secs in (0..20_000).step_by(100) {
        assert_eq!(every.tick(&host, NOW + f64::from(secs), false), None);
    }
    assert!(host.list().is_empty());
    assert_eq!(every.tick(&host, NOW + 30_000.0, true), None);
    assert!(every.tick(&host, NOW + 30_060.0, true).is_some());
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
