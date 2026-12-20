//! What the history says about the whole machine over a period, for the machine report: the
//! system mean and peak, the biggest consumers, the alerts and the programs that start most.
//!
//! It is read from the roll-up tiers (the raw tier only holds the last hours) and costs a
//! bounded amount whatever the period: the system is one aggregate query, the programs are read
//! bucket by bucket (a minute or an hour of rows) and, past [`TARGET_BUCKETS`] buckets, only one
//! bucket in `stride` is read, which `PeriodFacts::sampling` says. The cancel flag is looked at
//! between two buckets, so that a long period never keeps a thread busy for long after nobody
//! waits for it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use rusqlite::params;

use super::store::{GroupedAnomaly, Store};

/// Consumers kept in each ranking.
pub const TOP_CONSUMERS: usize = 5;
/// Alert groups kept.
pub const TOP_ALERT_GROUPS: usize = 10;
/// Programs kept in the ranking of the starts.
pub const TOP_STARTS: usize = 5;

/// Buckets (minutes, hours) of programs read at most from a period: a minute of rows is a dozen
/// to a few dozen rows, so this is some tens of thousands of rows.
pub const TARGET_BUCKETS: u64 = 2_500;
/// Start events read at most; the newest ones come first.
const MAX_EVENT_ROWS: i64 = 60_000;
/// Longest stretch read, in days: older instants of a longer period are left out.
const MAX_DAYS: f64 = 800.0;

/// The system over a period, from every tier that covers it.
#[derive(Debug, Clone, PartialEq)]
pub struct SystemPeriod {
    /// First and last instant covered by a measure (Unix seconds); a roll-up row covers its
    /// whole minute or hour.
    pub first: f64,
    pub last: f64,
    /// Samples behind the means.
    pub samples: i64,
    pub avg_cpu: f64,
    pub max_cpu: f64,
    pub avg_mem_used: f64,
    pub max_mem_used: i64,
    pub mem_total: i64,
    pub avg_swap_used: f64,
    pub max_swap_used: i64,
}

/// The use of the machine by one program (all its instances together) over a period.
#[derive(Debug, Clone, PartialEq)]
pub struct ProgramUse {
    pub name: String,
    /// Mean CPU (% of one core) and mean resident memory (bytes) while the program ran.
    pub avg_cpu: f64,
    pub avg_mem: f64,
    pub max_cpu: f64,
    pub max_mem: i64,
    /// Sampling instants the program was seen at (an estimate when the period was sampled).
    pub samples: i64,
    /// Most instances seen at the same time.
    pub instances: i64,
}

/// How much of the program rows was read: one bucket in `stride`, 1 meaning all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sampling {
    /// For the minute tier and the raw tier (stride in minutes).
    pub minute_stride: u64,
    /// For the hour tier (stride in hours).
    pub hour_stride: u64,
}

impl Sampling {
    /// Whether some rows were skipped: means are then estimates and peaks can be missed.
    pub fn is_sampled(&self) -> bool {
        self.minute_stride > 1 || self.hour_stride > 1
    }
}

/// The facts of a period, read in one go.
#[derive(Debug, Clone)]
pub struct PeriodFacts {
    pub system: Option<SystemPeriod>,
    /// Biggest consumers by CPU time, then by mean memory.
    pub top_cpu: Vec<ProgramUse>,
    pub top_mem: Vec<ProgramUse>,
    /// Programs seen in the period.
    pub programs: usize,
    pub sampling: Sampling,
    /// Alert groups by program and kind, the most severe then the most frequent first.
    pub alert_groups: Vec<GroupedAnomaly>,
    /// Groups there are in all, and the alerts they hold.
    pub alert_group_total: usize,
    pub alerts: u64,
    /// Programs started most often, with their number of starts.
    pub most_started: Vec<(String, i64)>,
    /// The starts counted are all those of the period (false: only the newest ones).
    pub starts_complete: bool,
}

impl PeriodFacts {
    /// A period nothing was read for.
    fn empty() -> Self {
        Self {
            system: None,
            top_cpu: Vec::new(),
            top_mem: Vec::new(),
            programs: 0,
            sampling: Sampling {
                minute_stride: 1,
                hour_stride: 1,
            },
            alert_groups: Vec::new(),
            alert_group_total: 0,
            alerts: 0,
            most_started: Vec::new(),
            starts_complete: true,
        }
    }
}

/// The programs started most often, and whether every start of the period was counted.
struct Starts {
    ranked: Vec<(String, i64)>,
    complete: bool,
}

/// The system tiers as one list of rows, summed up.
const SYSTEM_ROWS: &str = "
    WITH u(ts, te, avg_cpu, max_cpu, avg_mem, max_mem, mem_total, avg_swap, max_swap, w) AS (
        SELECT ts, ts, cpu, cpu, mem_used, mem_used, mem_total, swap_used, swap_used, 1
        FROM system_samples WHERE ts >= ?1 AND ts <= ?2
        UNION ALL
        SELECT ts, ts + 60, avg_cpu, max_cpu, avg_mem_used, max_mem_used, mem_total,
               avg_swap_used, max_swap_used, n
        FROM system_minute WHERE ts >= ?1 AND ts <= ?2
        UNION ALL
        SELECT ts, ts + 3600, avg_cpu, max_cpu, avg_mem_used, max_mem_used, mem_total,
               avg_swap_used, max_swap_used, n
        FROM system_hour WHERE ts >= ?1 AND ts <= ?2
    )
    SELECT SUM(w), MIN(ts), MAX(te), SUM(avg_cpu * w), MAX(max_cpu), SUM(avg_mem * w),
           MAX(max_mem), MAX(mem_total), SUM(avg_swap * w), MAX(max_swap)
    FROM u";

/// The part of `range` that is read: the last [`MAX_DAYS`] days of it. `None` for a period that
/// is not one (an end before the start, an instant that is not a number).
fn span(range: (f64, f64)) -> Option<(f64, f64)> {
    let (from, to) = (range.0.max(range.1 - MAX_DAYS * 86_400.0), range.1);
    (from.is_finite() && to.is_finite() && from <= to).then_some((from, to))
}

/// Of the buckets of `width` seconds `range` holds, one in this many is read.
fn stride(range: (f64, f64), width: f64) -> u64 {
    (((range.1 - range.0) / width / TARGET_BUCKETS as f64).ceil() as u64).max(1)
}

/// Start instants of the buckets read: the multiples of `stride` buckets that fall in `range`.
/// They do not depend on the moment the period is asked for, so the same period read twice gives
/// the same rows.
fn bucket_starts(range: (f64, f64), width: i64, stride: u64) -> impl Iterator<Item = i64> {
    let step = width * stride as i64;
    let first = (range.0.ceil() as i64 + step - 1).div_euclid(step) * step;
    (0..)
        .map(move |k| first + k * step)
        .take_while(move |t| *t as f64 <= range.1)
}

/// What is known of one program while the rows are read: sums weighted by the samples.
#[derive(Default)]
struct ProgramSum {
    samples: i64,
    cpu: f64,
    mem: f64,
    max_cpu: f64,
    max_mem: i64,
    instances: i64,
}

impl ProgramSum {
    /// Adds a row that stands for `weight` sampling instants, each with this CPU and memory.
    fn add(&mut self, weight: i64, cpu: f64, mem: f64, max_cpu: f64, max_mem: i64, instances: i64) {
        self.samples += weight;
        self.cpu += cpu * weight as f64;
        self.mem += mem * weight as f64;
        self.max_cpu = self.max_cpu.max(max_cpu);
        self.max_mem = self.max_mem.max(max_mem);
        self.instances = self.instances.max(instances);
    }
}

/// Rank of a stored severity key: critical 2, warning 1, anything else 0.
fn severity_rank(stored: &str) -> u8 {
    match stored {
        "problems.severity.critical" => 2,
        "problems.severity.warning" => 1,
        _ => 0,
    }
}

impl Store {
    /// The facts of the period `range`, or `None` when `cancel` was raised before the end.
    pub fn period_facts(
        &self,
        range: (f64, f64),
        cancel: &AtomicBool,
    ) -> Result<Option<PeriodFacts>> {
        let Some(span) = span(range) else {
            return Ok(Some(PeriodFacts::empty()));
        };
        let system = self.system_period(span)?;
        let mut sums: HashMap<String, ProgramSum> = HashMap::new();
        let sampling = Sampling {
            minute_stride: stride(span, 60.0),
            hour_stride: stride(span, 3_600.0),
        };
        if !self.add_programs(span, sampling, &mut sums, cancel)? {
            return Ok(None);
        }
        let programs = sums.len();
        let mut by_cpu: Vec<ProgramUse> = sums
            .into_iter()
            .map(|(name, s)| ProgramUse {
                name,
                avg_cpu: s.cpu / s.samples.max(1) as f64,
                avg_mem: s.mem / s.samples.max(1) as f64,
                max_cpu: s.max_cpu,
                max_mem: s.max_mem,
                samples: s.samples,
                instances: s.instances,
            })
            .collect();
        by_cpu.sort_by(|x, y| {
            (y.avg_cpu * y.samples as f64)
                .total_cmp(&(x.avg_cpu * x.samples as f64))
                .then_with(|| x.name.cmp(&y.name))
        });
        let mut top_mem = by_cpu.clone();
        top_mem.sort_by(|x, y| {
            y.avg_mem
                .total_cmp(&x.avg_mem)
                .then_with(|| x.name.cmp(&y.name))
        });
        top_mem.truncate(TOP_CONSUMERS);
        by_cpu.truncate(TOP_CONSUMERS);

        let (mut alert_groups, alerts) = self.alert_groups(span)?;
        let alert_group_total = alert_groups.len();
        alert_groups.sort_by(|x, y| {
            severity_rank(&y.severity)
                .cmp(&severity_rank(&x.severity))
                .then(y.count.cmp(&x.count))
                .then(y.last_ts.total_cmp(&x.last_ts))
                .then_with(|| x.name.cmp(&y.name))
        });
        alert_groups.truncate(TOP_ALERT_GROUPS);
        let Some(starts) = self.most_started(span, TOP_STARTS, cancel)? else {
            return Ok(None);
        };
        Ok(Some(PeriodFacts {
            system,
            top_cpu: by_cpu,
            top_mem,
            programs,
            sampling,
            alert_groups,
            alert_group_total,
            alerts,
            most_started: starts.ranked,
            starts_complete: starts.complete,
        }))
    }

    /// Adds the programs of the three tiers to `all`, bucket by bucket. False when `cancel` was
    /// raised.
    fn add_programs(
        &self,
        span: (f64, f64),
        sampling: Sampling,
        all: &mut HashMap<String, ProgramSum>,
        cancel: &AtomicBool,
    ) -> Result<bool> {
        // A roll-up row stands for its `n` instants; a bucket that was skipped stands for as many
        // more, so the rows read are weighted by the stride.
        for (table, width, stride) in [
            ("process_minute", 60, sampling.minute_stride),
            ("process_hour", 3_600, sampling.hour_stride),
        ] {
            let mut stmt = self.conn.prepare_cached(&format!(
                "SELECT name, n, avg_cpu, max_cpu, avg_mem, max_mem, instances
                 FROM {table} WHERE ts = ?1"
            ))?;
            for start in bucket_starts(span, width, stride) {
                if cancel.load(Ordering::Relaxed) {
                    return Ok(false);
                }
                let mut rows = stmt.query(params![start])?;
                while let Some(row) = rows.next()? {
                    let n: i64 = row.get(1)?;
                    let name = row.get_ref(0)?.as_str()?;
                    let sum = match all.get_mut(name) {
                        Some(sum) => sum,
                        None => all.entry(name.to_string()).or_default(),
                    };
                    sum.add(
                        n * stride as i64,
                        row.get(2)?,
                        row.get(4)?,
                        row.get(3)?,
                        row.get(5)?,
                        row.get(6)?,
                    );
                }
            }
        }
        // The raw tier, the last hours only: the instants of a minute, instances added first as
        // the roll-ups do. Only the stretch that holds rows is walked.
        let raw: (Option<f64>, Option<f64>) = self.conn.query_row(
            "SELECT MIN(ts), MAX(ts) FROM process_samples WHERE ts >= ?1 AND ts <= ?2",
            params![span.0, span.1],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if let (Some(first), Some(last)) = raw {
            let stride = sampling.minute_stride;
            let mut stmt = self.conn.prepare_cached(
                "SELECT name, SUM(cpu), SUM(mem), COUNT(*) FROM process_samples
                 WHERE ts >= ?1 AND ts < ?2 AND ts >= ?3 AND ts <= ?4 GROUP BY ts, name",
            )?;
            for start in bucket_starts((first - 60.0, last), 60, stride) {
                if cancel.load(Ordering::Relaxed) {
                    return Ok(false);
                }
                let mut rows =
                    stmt.query(params![start as f64, (start + 60) as f64, span.0, span.1])?;
                while let Some(row) = rows.next()? {
                    let name = row.get_ref(0)?.as_str()?;
                    let (cpu, mem): (f64, i64) = (row.get(1)?, row.get(2)?);
                    let sum = match all.get_mut(name) {
                        Some(sum) => sum,
                        None => all.entry(name.to_string()).or_default(),
                    };
                    sum.add(stride as i64, cpu, mem as f64, cpu, mem, row.get(3)?);
                }
            }
        }
        Ok(true)
    }

    /// The system over `range`, from every tier; `None` when nothing was measured.
    fn system_period(&self, range: (f64, f64)) -> Result<Option<SystemPeriod>> {
        Ok(self
            .conn
            .query_row(SYSTEM_ROWS, params![range.0, range.1], |r| {
                let Some(n) = r.get::<_, Option<i64>>(0)?.filter(|n| *n > 0) else {
                    return Ok(None);
                };
                let mean = |sum: f64| sum / n as f64;
                Ok(Some(SystemPeriod {
                    first: r.get(1)?,
                    last: r.get(2)?,
                    samples: n,
                    avg_cpu: mean(r.get(3)?),
                    max_cpu: r.get(4)?,
                    avg_mem_used: mean(r.get(5)?),
                    max_mem_used: r.get(6)?,
                    mem_total: r.get(7)?,
                    avg_swap_used: mean(r.get(8)?),
                    max_swap_used: r.get(9)?,
                }))
            })?)
    }

    /// The alerts of the period by program and kind (worst severity of the group), and how many
    /// alerts there are.
    fn alert_groups(&self, range: (f64, f64)) -> Result<(Vec<GroupedAnomaly>, u64)> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT name, kind, COUNT(*), MIN(ts), MAX(ts), MAX(severity)
             FROM (SELECT name, kind, ts, MAX(CASE severity
                     WHEN 'problems.severity.critical' THEN 2
                     WHEN 'problems.severity.warning' THEN 1 ELSE 0 END) AS severity
                 FROM anomalies WHERE ts >= ?1 AND ts <= ?2 GROUP BY name, kind, ts, pid)
             GROUP BY name, kind",
        )?;
        let groups: Vec<GroupedAnomaly> = stmt
            .query_map(params![range.0, range.1], |r| {
                Ok(GroupedAnomaly {
                    name: r.get(0)?,
                    kind: r.get(1)?,
                    count: r.get::<_, i64>(2)? as u64,
                    first_ts: r.get(3)?,
                    last_ts: r.get(4)?,
                    severity: match r.get::<_, i64>(5)? {
                        2 => "problems.severity.critical",
                        1 => "problems.severity.warning",
                        _ => "problems.severity.info",
                    }
                    .to_string(),
                })
            })?
            .collect::<Result<_, _>>()?;
        let alerts = groups.iter().map(|g| g.count).sum();
        Ok((groups, alerts))
    }

    /// The `limit` programs started most often in the period, with their number of starts, and
    /// whether every start of the period was counted (at most [`MAX_EVENT_ROWS`] are, newest
    /// first). `None` when `cancel` was raised.
    fn most_started(
        &self,
        range: (f64, f64),
        limit: usize,
        cancel: &AtomicBool,
    ) -> Result<Option<Starts>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT name FROM process_events WHERE kind = 'start' AND ts >= ?1 AND ts <= ?2
             ORDER BY ts DESC LIMIT ?3",
        )?;
        let mut rows = stmt.query(params![range.0, range.1, MAX_EVENT_ROWS])?;
        let mut counts: HashMap<String, i64> = HashMap::new();
        let mut read = 0_i64;
        while let Some(row) = rows.next()? {
            read += 1;
            if read % 4_096 == 0 && cancel.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let name = row.get_ref(0)?.as_str()?;
            match counts.get_mut(name) {
                Some(n) => *n += 1,
                None => {
                    counts.insert(name.to_string(), 1);
                }
            }
        }
        let mut ranked: Vec<(String, i64)> = counts.into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        ranked.truncate(limit);
        Ok(Some(Starts {
            ranked,
            complete: read < MAX_EVENT_ROWS,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
    use std::sync::atomic::Ordering;

    const DAY: f64 = 86_400.0;

    fn no_cancel() -> AtomicBool {
        AtomicBool::new(false)
    }

    fn system_minute(
        store: &Store,
        ts: i64,
        n: i64,
        avg_cpu: f64,
        max_cpu: f64,
        avg_mem: f64,
        max_mem: i64,
    ) {
        store
            .conn
            .execute(
                "INSERT INTO system_minute VALUES (?1, ?2, ?3, ?4, ?5, ?6, 16000, 100, 200, 0.5, 0.9)",
                params![ts, n, avg_cpu, max_cpu, avg_mem, max_mem],
            )
            .unwrap();
    }

    fn process_minute(store: &Store, ts: i64, name: &str, cpu: f64, mem: i64, instances: i64) {
        store
            .conn
            .execute(
                "INSERT INTO process_minute VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, 0, 0, 0, 0, ?7)",
                params![ts, name, cpu, cpu * 2.0, mem as f64, mem, instances],
            )
            .unwrap();
    }

    fn anomaly(store: &Store, ts: f64, name: &str, kind: &str, severity: &str) {
        store
            .conn
            .execute(
                "INSERT INTO anomalies VALUES (?1, 1, ?2, ?3, ?4, 'm')",
                params![ts, name, kind, severity],
            )
            .unwrap();
    }

    fn event(store: &Store, ts: f64, name: &str, kind: &str) {
        store
            .conn
            .execute(
                "INSERT INTO process_events VALUES (?1, 1, ?2, ?3, 0, '', '')",
                params![ts, name, kind],
            )
            .unwrap();
    }

    #[test]
    fn an_empty_history_has_no_system_and_no_rows() {
        let store = Store::open_in_memory().unwrap();
        let facts = store
            .period_facts((0.0, DAY), &no_cancel())
            .unwrap()
            .unwrap();
        assert_eq!(facts.system, None);
        assert!(facts.top_cpu.is_empty() && facts.top_mem.is_empty());
        assert!(facts.alert_groups.is_empty() && facts.most_started.is_empty());
        assert_eq!((facts.programs, facts.alerts), (0, 0));
    }

    #[test]
    fn the_system_mean_weighs_every_tier_by_its_samples() {
        let store = Store::open_in_memory().unwrap();
        // 60 samples at 10 % (peak 20) and 120 samples at 40 % (peak 90), memory 1000 and 4000.
        system_minute(&store, 600, 60, 10.0, 20.0, 1000.0, 1500);
        store
            .conn
            .execute(
                "INSERT INTO system_hour VALUES (3600, 120, 40.0, 90.0, 4000.0, 5000, 16000, 0, 0, 0, 0)",
                [],
            )
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO system_samples VALUES (7300, 70.0, 2000, 16000, 0, 1.0)",
                [],
            )
            .unwrap();
        let s = store
            .period_facts((0.0, 8000.0), &no_cancel())
            .unwrap()
            .unwrap()
            .system
            .unwrap();
        assert_eq!(s.samples, 181);
        assert!(
            (s.avg_cpu - (600.0 + 4800.0 + 70.0) / 181.0).abs() < 1e-9,
            "{s:?}"
        );
        assert_eq!(s.max_cpu, 90.0);
        assert!((s.avg_mem_used - (60_000.0 + 480_000.0 + 2000.0) / 181.0).abs() < 1e-9);
        assert_eq!((s.max_mem_used, s.mem_total), (5000, 16000));
        assert_eq!((s.first, s.last), (600.0, 7300.0));
    }

    #[test]
    fn rows_outside_the_period_are_ignored() {
        let store = Store::open_in_memory().unwrap();
        system_minute(&store, 600, 60, 10.0, 20.0, 1000.0, 1500);
        system_minute(&store, 100_000, 60, 99.0, 99.0, 9000.0, 9000);
        let s = store
            .period_facts((0.0, 1000.0), &no_cancel())
            .unwrap()
            .unwrap()
            .system
            .unwrap();
        assert_eq!(s.samples, 60);
        assert_eq!(s.max_cpu, 20.0);
    }

    #[test]
    fn a_period_of_several_days_gives_what_one_query_over_it_would() {
        let store = Store::open_in_memory().unwrap();
        // "busy" runs on days 0 and 2 (30 % then 10 %), "fat" every day.
        for (day, cpu) in [(0, 30.0), (2, 10.0)] {
            for m in 0..10 {
                process_minute(&store, day * 86_400 + m * 60, "busy", cpu, 100, 2);
            }
        }
        for day in 0..3 {
            for m in 0..10 {
                process_minute(&store, day * 86_400 + m * 60, "fat", 1.0, 1_000_000, 1);
            }
        }
        let facts = store
            .period_facts((0.0, 3.0 * DAY), &no_cancel())
            .unwrap()
            .unwrap();
        assert_eq!(facts.programs, 2);
        let busy = &facts.top_cpu[0];
        assert_eq!(busy.name, "busy");
        assert_eq!(busy.samples, 20);
        assert!((busy.avg_cpu - 20.0).abs() < 1e-9);
        assert_eq!(busy.max_cpu, 60.0);
        assert_eq!(busy.instances, 2);
        assert_eq!(facts.top_mem[0].name, "fat");
        assert_eq!(facts.top_mem[0].samples, 30);
    }

    #[test]
    fn the_rankings_keep_five_programs_each_and_differ() {
        let store = Store::open_in_memory().unwrap();
        for i in 0..8 {
            // cpu grows with i, memory falls with i.
            process_minute(
                &store,
                60,
                &format!("p{i}"),
                f64::from(i) + 1.0,
                1000 - i64::from(i) * 10,
                1,
            );
        }
        let facts = store
            .period_facts((0.0, DAY), &no_cancel())
            .unwrap()
            .unwrap();
        assert_eq!(facts.programs, 8);
        let names = |v: &[ProgramUse]| v.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&facts.top_cpu), ["p7", "p6", "p5", "p4", "p3"]);
        assert_eq!(names(&facts.top_mem), ["p0", "p1", "p2", "p3", "p4"]);
    }

    #[test]
    fn alert_groups_come_most_severe_first_then_most_frequent() {
        let store = Store::open_in_memory().unwrap();
        let (warn, crit, info) = (
            "problems.severity.warning",
            "problems.severity.critical",
            "problems.severity.info",
        );
        for t in 0..5 {
            anomaly(
                &store,
                100.0 + f64::from(t),
                "loop",
                "problems.kind.crash_loop",
                warn,
            );
        }
        anomaly(&store, 200.0, "leaky", "problems.kind.memory_leak", warn);
        anomaly(&store, 201.0, "leaky", "problems.kind.memory_leak", warn);
        anomaly(&store, 300.0, "evil", "problems.kind.impersonation", crit);
        anomaly(&store, 301.0, "calm", "problems.kind.zombie", info);
        anomaly(&store, 90_000.0, "later", "problems.kind.zombie", crit);
        let facts = store
            .period_facts((0.0, 1000.0), &no_cancel())
            .unwrap()
            .unwrap();
        let order: Vec<_> = facts.alert_groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(order, ["evil", "loop", "leaky", "calm"]);
        assert_eq!(facts.alert_group_total, 4);
        assert_eq!(facts.alerts, 9);
        assert_eq!(facts.alert_groups[1].count, 5);
    }

    #[test]
    fn an_alert_written_twice_by_the_triage_is_counted_once() {
        let store = Store::open_in_memory().unwrap();
        let kind = "problems.kind.memory_leak";
        // Lowered to Info, then escalated: two rows, one alert.
        anomaly(&store, 100.0, "leaky", kind, "problems.severity.info");
        anomaly(&store, 100.0, "leaky", kind, "problems.severity.warning");
        anomaly(&store, 200.0, "leaky", kind, "problems.severity.info");
        let facts = store
            .period_facts((0.0, 1000.0), &no_cancel())
            .unwrap()
            .unwrap();
        assert_eq!(facts.alert_groups.len(), 1);
        assert_eq!(facts.alert_groups[0].count, 2);
        assert_eq!(facts.alert_groups[0].severity, "problems.severity.warning");
        assert_eq!(facts.alerts, 2);
    }

    #[test]
    fn at_most_ten_alert_groups_are_kept_but_all_are_counted() {
        let store = Store::open_in_memory().unwrap();
        for i in 0..14 {
            anomaly(
                &store,
                10.0,
                &format!("p{i}"),
                "problems.kind.zombie",
                "problems.severity.info",
            );
        }
        let facts = store
            .period_facts((0.0, 100.0), &no_cancel())
            .unwrap()
            .unwrap();
        assert_eq!(facts.alert_groups.len(), TOP_ALERT_GROUPS);
        assert_eq!(facts.alert_group_total, 14);
        assert_eq!(facts.alerts, 14);
    }

    #[test]
    fn the_programs_that_start_most_are_counted_by_starts_only() {
        let store = Store::open_in_memory().unwrap();
        for t in 0..4 {
            event(&store, 10.0 + f64::from(t), "sh", "start");
            event(&store, 10.5 + f64::from(t), "sh", "exit");
        }
        event(&store, 20.0, "once", "start");
        event(&store, 5000.0, "late", "start");
        for t in 0..9 {
            event(&store, 30.0 + f64::from(t), "only-exits", "exit");
        }
        let facts = store
            .period_facts((0.0, 1000.0), &no_cancel())
            .unwrap()
            .unwrap();
        assert_eq!(
            facts.most_started,
            [("sh".to_string(), 4), ("once".to_string(), 1)]
        );
    }

    #[test]
    fn a_raised_flag_stops_the_read() {
        let store = Store::open_in_memory().unwrap();
        process_minute(&store, 60, "a", 1.0, 1, 1);
        let cancel = AtomicBool::new(true);
        assert!(
            store
                .period_facts((0.0, 30.0 * DAY), &cancel)
                .unwrap()
                .is_none()
        );
        cancel.store(false, Ordering::SeqCst);
        assert!(
            store
                .period_facts((0.0, 30.0 * DAY), &cancel)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn a_period_that_makes_no_sense_reads_nothing() {
        let store = Store::open_in_memory().unwrap();
        process_minute(&store, 60, "a", 1.0, 1, 1);
        for range in [(100.0, 10.0), (f64::NAN, 10.0), (0.0, f64::INFINITY)] {
            let facts = store.period_facts(range, &no_cancel()).unwrap().unwrap();
            assert_eq!(facts.programs, 0, "{range:?}");
        }
    }

    fn raw(store: &Store, ts: f64, pid: i64, name: &str, cpu: f64, mem: i64) {
        store
            .conn
            .execute(
                "INSERT INTO process_samples VALUES (?1, ?2, ?3, ?4, ?5, 0, 0)",
                params![ts, pid, name, cpu, mem],
            )
            .unwrap();
    }

    #[test]
    fn the_raw_tier_adds_the_instances_of_an_instant_and_stays_in_the_period() {
        let store = Store::open_in_memory().unwrap();
        // Two instants, two instances each; one instant before the period and one after.
        for ts in [1000.0, 1030.0] {
            raw(&store, ts, 1, "app", 10.0, 100);
            raw(&store, ts, 2, "app", 20.0, 200);
        }
        raw(&store, 990.0, 1, "app", 90.0, 9000);
        raw(&store, 1200.0, 1, "app", 90.0, 9000);
        let facts = store
            .period_facts((995.0, 1100.0), &no_cancel())
            .unwrap()
            .unwrap();
        let app = &facts.top_cpu[0];
        assert_eq!(app.samples, 2);
        assert_eq!((app.avg_cpu, app.avg_mem), (30.0, 300.0));
        assert_eq!((app.max_cpu, app.max_mem, app.instances), (30.0, 300, 2));
    }

    #[test]
    fn a_long_period_reads_one_minute_in_a_few_and_says_so() {
        let store = Store::open_in_memory().unwrap();
        let minutes = 30 * 1440;
        store
            .conn
            .execute_batch(&format!(
                "WITH RECURSIVE m(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM m WHERE i < {minutes})
                 INSERT INTO process_minute
                 SELECT i * 60, 'steady', 2, 10.0, 40.0, 1000.0, 3000, 0, 0, 0, 0, 1 FROM m;"
            ))
            .unwrap();
        let range = (0.0, f64::from(minutes) * 60.0);
        let facts = store.period_facts(range, &no_cancel()).unwrap().unwrap();
        assert!(facts.sampling.is_sampled());
        assert_eq!(facts.sampling.minute_stride, 18, "{:?}", facts.sampling);
        let steady = &facts.top_cpu[0];
        // A constant program is estimated exactly, and its weight is that of the whole period.
        assert_eq!(
            (steady.avg_cpu, steady.avg_mem, steady.max_cpu),
            (10.0, 1000.0, 40.0)
        );
        let all = i64::from(minutes) * 2;
        assert!(
            (steady.samples - all).abs() <= 2 * 18,
            "{} vs {all}",
            steady.samples
        );
        // A day is read whole.
        let day = store
            .period_facts((0.0, DAY), &no_cancel())
            .unwrap()
            .unwrap();
        assert!(!day.sampling.is_sampled());
        assert_eq!(day.top_cpu[0].samples, 1441 * 2);
    }

    #[test]
    fn the_same_period_read_twice_gives_the_same_rows() {
        let store = Store::open_in_memory().unwrap();
        for m in 0..6000 {
            process_minute(&store, m * 60, "a", f64::from(m as i32 % 7), 100, 1);
        }
        let read = || {
            store
                .period_facts((0.0, 6000.0 * 60.0), &no_cancel())
                .unwrap()
                .unwrap()
        };
        assert!(read().sampling.is_sampled());
        assert_eq!(read().top_cpu, read().top_cpu);
    }

    /// Fills the roll-up tiers like the standard retention keeps them: `minute_days` of minute rows
    /// (16 programs among 120 at each minute, as many system rows) and `hour_days` of hour rows
    /// before them, then some alerts and events.
    fn fill_like_a_real_database(store: &Store, now: i64, minute_days: i64, hour_days: i64) {
        let minutes = minute_days * 1440;
        let hours = hour_days * 24;
        let sql = format!(
            "WITH RECURSIVE m(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM m WHERE i < {minutes}),
                  k(j) AS (SELECT 0 UNION ALL SELECT j + 1 FROM k WHERE j < 15)
             INSERT INTO process_minute
             SELECT {now} - i * 60, 'prog' || ((i + j * 7) % 120), 6, (i % 50) + j, 90.0 + j, 1000000 + i * j, 2000000 + i * j,
                    0, 0, 0, 0, 1 + j % 3
             FROM m, k;
             WITH RECURSIVE m(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM m WHERE i < {minutes})
             INSERT INTO system_minute
             SELECT {now} - i * 60, 6, 20.0 + i % 40, 80.0, 8e9, 9000000000, 16000000000, 1e8, 2e8, 0.5, 0.9 FROM m;
             WITH RECURSIVE h(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM h WHERE i < {hours}),
                  k(j) AS (SELECT 0 UNION ALL SELECT j + 1 FROM k WHERE j < 39)
             INSERT INTO process_hour
             SELECT {now} - {minutes} * 60 - 3600 - i * 3600, 'prog' || ((i + j) % 120), 360, 5.0 + j, 60.0 + j, 1e6 + j,
                    2000000, 0, 0, 0, 0, 2
             FROM h, k;
             WITH RECURSIVE h(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM h WHERE i < {hours})
             INSERT INTO system_hour
             SELECT {now} - {minutes} * 60 - 3600 - i * 3600, 360, 25.0, 85.0, 8e9, 9000000000, 16000000000, 1e8, 2e8, 0.5, 0.9 FROM h;
             WITH RECURSIVE a(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM a WHERE i < 2000)
             INSERT INTO anomalies
             SELECT {now} - i * 600, 1, 'prog' || (i % 40), 'problems.kind.crash_loop',
                    CASE i % 3 WHEN 0 THEN 'problems.severity.info' ELSE 'problems.severity.warning' END, 'm'
             FROM a;
             WITH RECURSIVE e(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM e WHERE i < 40000)
             INSERT INTO process_events
             SELECT {now} - i * 60, 1, 'prog' || (i % 120), 'start', 1.0, '', '' FROM e;"
        );
        store.conn.execute_batch(&sql).unwrap();
    }

    /// Cost of a report over 5 days (the size of the real database) and over the longest period
    /// the standard retention keeps in the minute tier plus the hour tier:
    /// `cargo test -p kernelpulse-core --release --lib history::summary::tests::cost -- --ignored --nocapture`.
    #[test]
    #[ignore = "measures, does not check"]
    fn cost_of_a_report_on_a_database_of_the_real_size() {
        for (label, minute_days, hour_days, period_days) in [
            ("5 days of minutes", 5, 0, 5),
            ("1 day", 14, 16, 1),
            ("7 days", 14, 16, 7),
            ("30 days (14 of minutes, 16 of hours)", 14, 16, 30),
        ] {
            let store = Store::open_in_memory().unwrap();
            let now = 1_999_998_000;
            fill_like_a_real_database(&store, now, minute_days, hour_days);
            let rows: i64 = store
                .conn
                .query_row("SELECT COUNT(*) FROM process_minute", [], |r| r.get(0))
                .unwrap();
            let range = (now as f64 - period_days as f64 * DAY, now as f64);
            let mut best = std::time::Duration::MAX;
            for _ in 0..5 {
                let t = std::time::Instant::now();
                let facts = store.period_facts(range, &no_cancel()).unwrap().unwrap();
                best = best.min(t.elapsed());
                assert_eq!(facts.programs, 120);
            }
            println!("{label}: {rows} process_minute rows, best of 5: {best:?}");
            let t = std::time::Instant::now();
            let _ = store.system_period(range).unwrap();
            println!("  of which system {:?}", t.elapsed());
            let t = std::time::Instant::now();
            let _ = store.most_started(range, 5, &no_cancel()).unwrap();
            println!("  of which starts {:?}", t.elapsed());
        }
    }
}
