//! What the history says about the whole machine over a period, for the machine report: the
//! system mean and peak, the biggest consumers, the alerts and the programs that start most.
//!
//! Everything is read from the roll-up tiers (the raw tier only holds the last hours), in slices
//! of one day: a slice is a few thousand rows, and the cancel flag is looked at between two
//! slices, so a long period never keeps a thread busy for long after nobody waits for it.

use std::sync::atomic::AtomicBool;

use anyhow::Result;

use super::store::{GroupedAnomaly, Store, TopConsumer};

/// Consumers kept in each ranking.
pub const TOP_CONSUMERS: usize = 5;
/// Alert groups kept.
pub const TOP_ALERT_GROUPS: usize = 10;
/// Programs kept in the ranking of the starts.
pub const TOP_STARTS: usize = 5;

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

/// The facts of a period, read in one go.
#[derive(Debug, Clone)]
pub struct PeriodFacts {
    pub system: Option<SystemPeriod>,
    /// Biggest consumers by CPU time, then by mean memory.
    pub top_cpu: Vec<TopConsumer>,
    pub top_mem: Vec<TopConsumer>,
    /// Programs seen in the period.
    pub programs: usize,
    /// Alert groups by program and kind, the most severe then the most frequent first.
    pub alert_groups: Vec<GroupedAnomaly>,
    /// Groups there are in all, and the alerts they hold.
    pub alert_group_total: usize,
    pub alerts: u64,
    /// Programs started most often, with their number of starts.
    pub most_started: Vec<(String, i64)>,
}


impl Store {
    /// The facts of the period `range`; `None` when `cancel` was raised before the end.
    pub fn period_facts(&self, range: (f64, f64), cancel: &AtomicBool) -> Result<Option<PeriodFacts>> {
        let _ = (range, cancel);
        Ok(None)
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

    fn system_minute(store: &Store, ts: i64, n: i64, avg_cpu: f64, max_cpu: f64, avg_mem: f64, max_mem: i64) {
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
        let facts = store.period_facts((0.0, DAY), &no_cancel()).unwrap().unwrap();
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
        assert!((s.avg_cpu - (600.0 + 4800.0 + 70.0) / 181.0).abs() < 1e-9, "{s:?}");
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
        assert_eq!(busy.distinct_pids, 2);
        assert_eq!(facts.top_mem[0].name, "fat");
        assert_eq!(facts.top_mem[0].samples, 30);
    }

    #[test]
    fn the_rankings_keep_five_programs_each_and_differ() {
        let store = Store::open_in_memory().unwrap();
        for i in 0..8 {
            // cpu grows with i, memory falls with i.
            process_minute(&store, 60, &format!("p{i}"), f64::from(i) + 1.0, 1000 - i64::from(i) * 10, 1);
        }
        let facts = store.period_facts((0.0, DAY), &no_cancel()).unwrap().unwrap();
        assert_eq!(facts.programs, 8);
        let names = |v: &[TopConsumer]| v.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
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
            anomaly(&store, 100.0 + f64::from(t), "loop", "problems.kind.crash_loop", warn);
        }
        anomaly(&store, 200.0, "leaky", "problems.kind.memory_leak", warn);
        anomaly(&store, 201.0, "leaky", "problems.kind.memory_leak", warn);
        anomaly(&store, 300.0, "evil", "problems.kind.impersonation", crit);
        anomaly(&store, 301.0, "calm", "problems.kind.zombie", info);
        anomaly(&store, 90_000.0, "later", "problems.kind.zombie", crit);
        let facts = store.period_facts((0.0, 1000.0), &no_cancel()).unwrap().unwrap();
        let order: Vec<_> = facts.alert_groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(order, ["evil", "loop", "leaky", "calm"]);
        assert_eq!(facts.alert_group_total, 4);
        assert_eq!(facts.alerts, 9);
        assert_eq!(facts.alert_groups[1].count, 5);
    }

    #[test]
    fn at_most_ten_alert_groups_are_kept_but_all_are_counted() {
        let store = Store::open_in_memory().unwrap();
        for i in 0..14 {
            anomaly(&store, 10.0, &format!("p{i}"), "problems.kind.zombie", "problems.severity.info");
        }
        let facts = store.period_facts((0.0, 100.0), &no_cancel()).unwrap().unwrap();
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
        let facts = store.period_facts((0.0, 1000.0), &no_cancel()).unwrap().unwrap();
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
        assert!(store.period_facts((0.0, 30.0 * DAY), &cancel).unwrap().is_none());
        cancel.store(false, Ordering::SeqCst);
        assert!(store.period_facts((0.0, 30.0 * DAY), &cancel).unwrap().is_some());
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
}
