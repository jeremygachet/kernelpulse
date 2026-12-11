//! Heuristic detection of problematic processes.
//!
//! Each rule is a pure function on a process's series, testable in isolation.

use std::collections::{HashMap, HashSet, VecDeque};

use serde::{Deserialize, Serialize};

use crate::config::{Settings, Thresholds};
use crate::history::{History, ProcSample, ProcSeries};
use crate::lang::Lang;
use crate::model::{Pid, ProcEvent, ProcEventKind, ProcState, fmt_bytes, fmt_rate};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Severity {
    Info,
    Warning,
    Critical,
}

impl Severity {
    /// Catalog key (domain `problems`) of the localized severity name.
    pub fn label_key(self) -> &'static str {
        match self {
            Severity::Info => "problems.severity.info",
            Severity::Warning => "problems.severity.warning",
            Severity::Critical => "problems.severity.critical",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AnomalyKind {
    SustainedCpu,
    MemoryHog,
    MemoryLeak,
    Zombie,
    StuckIo,
    IoStorm,
    CrashLoop,
    ForkBomb,
    /// A well-known system name running from the wrong place or signed by the wrong publisher.
    /// Raised by the identity checks (T29, from T28).
    Impersonation,
    /// An executable seen for the first time on this machine (T29).
    NewApplication,
}

impl AnomalyKind {
    /// Every kind of the lot, in display order. New kinds are added here, nowhere else.
    pub const ALL: &'static [AnomalyKind] = &[
        AnomalyKind::SustainedCpu,
        AnomalyKind::MemoryHog,
        AnomalyKind::MemoryLeak,
        AnomalyKind::Zombie,
        AnomalyKind::StuckIo,
        AnomalyKind::IoStorm,
        AnomalyKind::CrashLoop,
        AnomalyKind::ForkBomb,
        AnomalyKind::Impersonation,
        AnomalyKind::NewApplication,
    ];

    /// Severity a rule of this kind starts from. Detection rules may still raise or lower it
    /// from the measured values; an impersonation is always critical.
    pub fn default_severity(self) -> Severity {
        match self {
            AnomalyKind::Impersonation => Severity::Critical,
            _ => Severity::Warning,
        }
    }

    /// Catalog key (domain `problems`) of the localized anomaly name.
    pub fn label_key(self) -> &'static str {
        match self {
            AnomalyKind::SustainedCpu => "problems.kind.sustained_cpu",
            AnomalyKind::MemoryHog => "problems.kind.memory_hog",
            AnomalyKind::MemoryLeak => "problems.kind.memory_leak",
            AnomalyKind::Zombie => "problems.kind.zombie",
            AnomalyKind::StuckIo => "problems.kind.stuck_io",
            AnomalyKind::IoStorm => "problems.kind.io_storm",
            AnomalyKind::CrashLoop => "problems.kind.crash_loop",
            AnomalyKind::ForkBomb => "problems.kind.fork_bomb",
            AnomalyKind::Impersonation => "problems.kind.impersonation",
            AnomalyKind::NewApplication => "problems.kind.new_application",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Anomaly {
    pub pid: Pid,
    pub name: String,
    pub kind: AnomalyKind,
    pub severity: Severity,
    pub message: String,
    /// First detection time (Unix seconds).
    pub since: f64,
}

/// Duration (s) for which the condition holds without interruption, going back from
/// the most recent sample.
fn trailing_duration(samples: &VecDeque<ProcSample>, cond: impl Fn(&ProcSample) -> bool) -> f64 {
    let Some(last) = samples.back() else {
        return 0.0;
    };
    if !cond(last) {
        return 0.0;
    }
    let mut start = last.ts;
    for s in samples.iter().rev() {
        if cond(s) {
            start = s.ts;
        } else {
            break;
        }
    }
    last.ts - start
}

/// Simple linear regression: returns (slope, coefficient of determination R²).
pub fn linear_regression(points: &[(f64, f64)]) -> Option<(f64, f64)> {
    let n = points.len() as f64;
    if points.len() < 3 {
        return None;
    }
    let mx = points.iter().map(|p| p.0).sum::<f64>() / n;
    let my = points.iter().map(|p| p.1).sum::<f64>() / n;
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (x, y) in points {
        sxy += (x - mx) * (y - my);
        sxx += (x - mx).powi(2);
        syy += (y - my).powi(2);
    }
    if sxx == 0.0 {
        return None;
    }
    let slope = sxy / sxx;
    let r2 = if syy == 0.0 {
        0.0
    } else {
        (sxy * sxy) / (sxx * syy)
    };
    Some((slope, r2))
}

pub fn check_sustained_cpu(s: &ProcSeries, t: &Thresholds) -> Option<(Severity, String)> {
    let d = trailing_duration(&s.samples, |x| x.cpu >= t.cpu_sustained_pct);
    if d < t.cpu_sustained_secs {
        return None;
    }
    let recent: Vec<f32> = s.samples.iter().rev().take(10).map(|x| x.cpu).collect();
    let avg = recent.iter().sum::<f32>() / recent.len().max(1) as f32;
    let sev = if d >= t.cpu_sustained_secs * 4.0 {
        Severity::Critical
    } else {
        Severity::Warning
    };
    Some((
        sev,
        format!("{avg:.0} % CPU for {d:.0} s (busy loop, heavy computation?)"),
    ))
}

pub fn check_memory_hog(
    s: &ProcSeries,
    mem_total: u64,
    t: &Thresholds,
) -> Option<(Severity, String)> {
    let last = s.samples.back()?;
    if mem_total == 0 {
        return None;
    }
    let share = last.mem as f64 / mem_total as f64;
    let sev = if share >= t.mem_share_crit {
        Severity::Critical
    } else if share >= t.mem_share_warn {
        Severity::Warning
    } else {
        return None;
    };
    Some((
        sev,
        format!(
            "{} or {:.0} % of the RAM",
            fmt_bytes(last.mem, Lang::En),
            share * 100.0
        ),
    ))
}

pub fn check_memory_leak(s: &ProcSeries, t: &Thresholds) -> Option<(Severity, String)> {
    let last = s.samples.back()?;
    let window_start = last.ts - t.leak_window_secs;
    let pts: Vec<(f64, f64)> = s
        .samples
        .iter()
        .filter(|x| x.ts >= window_start)
        .map(|x| (x.ts, x.mem as f64))
        .collect();
    // At least ~80 % of the observed window is needed to conclude.
    let span = pts.last()?.0 - pts.first()?.0;
    if span < t.leak_window_secs * 0.8 {
        return None;
    }
    let (slope, r2) = linear_regression(&pts)?;
    let per_min = slope * 60.0;
    let first = pts.first()?.1;
    let growth = pts.last()?.1 - first;
    if per_min < t.leak_min_bytes_per_min || r2 < 0.8 || growth < first * 0.10 {
        return None;
    }
    let sev = if per_min >= t.leak_min_bytes_per_min * 10.0 {
        Severity::Critical
    } else {
        Severity::Warning
    };
    Some((
        sev,
        format!(
            "steady growth of {}/min (+{} over {:.0} min, R² = {r2:.2})",
            fmt_bytes(per_min as u64, Lang::En),
            fmt_bytes(growth as u64, Lang::En),
            span / 60.0
        ),
    ))
}

pub fn check_state(s: &ProcSeries, state: ProcState, t: &Thresholds) -> Option<f64> {
    let d = trailing_duration(&s.samples, |x| x.state == state);
    (d >= t.stuck_secs).then_some(d)
}

pub fn check_io_storm(s: &ProcSeries, t: &Thresholds) -> Option<(Severity, String)> {
    let d = trailing_duration(&s.samples, |x| x.read_bps + x.write_bps >= t.io_bps);
    if d < t.io_sustained_secs {
        return None;
    }
    let last = s.samples.back()?;
    Some((
        Severity::Warning,
        format!(
            "read {} / write {} for {d:.0} s",
            fmt_rate(last.read_bps, Lang::En),
            fmt_rate(last.write_bps, Lang::En)
        ),
    ))
}

pub fn check_fork_bomb(s: &ProcSeries, t: &Thresholds) -> Option<(Severity, String)> {
    let last = s.samples.back()?;
    if last.children < t.max_children {
        return None;
    }
    let earlier = s
        .samples
        .iter()
        .rev()
        .nth(10)
        .map(|x| x.children)
        .unwrap_or(last.children);
    let sev = if last.children > earlier * 2 {
        Severity::Critical
    } else {
        Severity::Warning
    };
    Some((
        sev,
        format!(
            "{} direct child processes (~10 samples ago: {earlier})",
            last.children
        ),
    ))
}

/// Stateful analyzer: keeps the first-detection times and the history of
/// quick terminations (crash loops).
pub struct Analyzer {
    first_seen: HashMap<(Pid, AnomalyKind), f64>,
    short_exits: HashMap<String, VecDeque<f64>>,
    pub active: Vec<Anomaly>,
}

impl Default for Analyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl Analyzer {
    pub fn new() -> Self {
        Self {
            first_seen: HashMap::new(),
            short_exits: HashMap::new(),
            active: Vec::new(),
        }
    }

    /// Analyzes the history and returns the **newly** appeared anomalies.
    pub fn run(
        &mut self,
        h: &History,
        events: &[ProcEvent],
        mem_total: u64,
        cfg: &Settings,
    ) -> Vec<Anomaly> {
        let t = &cfg.thresholds;
        let now = h
            .system
            .back()
            .map(|s| s.ts)
            .unwrap_or_else(crate::model::now_ts);
        let mut found: Vec<(Pid, String, AnomalyKind, Severity, String)> = Vec::new();

        for s in h.procs.values() {
            let mut add = |k: AnomalyKind, r: Option<(Severity, String)>| {
                if let Some((sev, msg)) = r {
                    found.push((s.pid, s.name.clone(), k, sev, msg));
                }
            };
            add(AnomalyKind::SustainedCpu, check_sustained_cpu(s, t));
            add(AnomalyKind::MemoryHog, check_memory_hog(s, mem_total, t));
            add(AnomalyKind::MemoryLeak, check_memory_leak(s, t));
            add(AnomalyKind::IoStorm, check_io_storm(s, t));
            add(AnomalyKind::ForkBomb, check_fork_bomb(s, t));
            add(
                AnomalyKind::Zombie,
                check_state(s, ProcState::Zombie, t).map(|d| {
                    let sev = if d >= t.stuck_secs * 4.0 {
                        Severity::Warning
                    } else {
                        Severity::Info
                    };
                    (
                        sev,
                        format!("finished, not collected by its parent for {d:.0} s"),
                    )
                }),
            );
            add(
                AnomalyKind::StuckIo,
                check_state(s, ProcState::DiskSleep, t).map(|d| {
                    (
                        Severity::Warning,
                        format!(
                            "uninterruptible sleep (D) for {d:.0} s: blocked disk, NFS or driver?"
                        ),
                    )
                }),
            );
        }

        // Crash loops: repeated quick terminations of the same program.
        for e in events
            .iter()
            .filter(|e| e.kind == ProcEventKind::Exited && e.lifetime < 30.0)
        {
            self.short_exits
                .entry(e.name.clone())
                .or_default()
                .push_back(e.ts);
        }
        let cutoff = now - t.crash_loop_window_secs;
        self.short_exits.retain(|_, q| {
            while q.front().is_some_and(|ts| *ts < cutoff) {
                q.pop_front();
            }
            !q.is_empty()
        });
        for (name, q) in &self.short_exits {
            if q.len() >= t.crash_loop_count {
                // The program's current PID, if any (otherwise 0).
                let pid = h
                    .procs
                    .values()
                    .find(|s| &s.name == name)
                    .map(|s| s.pid)
                    .unwrap_or(0);
                found.push((
                    pid,
                    name.clone(),
                    AnomalyKind::CrashLoop,
                    Severity::Warning,
                    format!(
                        "{} terminaisons rapides (< 30 s) en {:.0} s",
                        q.len(),
                        t.crash_loop_window_secs
                    ),
                ));
            }
        }

        // Keep the first-detection time and identify the new anomalies.
        let keys: HashSet<(Pid, AnomalyKind)> = found.iter().map(|f| (f.0, f.2)).collect();
        self.first_seen.retain(|k, _| keys.contains(k));
        let mut fresh = Vec::new();
        let mut active = Vec::with_capacity(found.len());
        for (pid, name, kind, severity, message) in found {
            let is_new = !self.first_seen.contains_key(&(pid, kind));
            let since = *self.first_seen.entry((pid, kind)).or_insert(now);
            let a = Anomaly {
                pid,
                name,
                kind,
                severity,
                message,
                since,
            };
            if is_new {
                fresh.push(a.clone());
            }
            active.push(a);
        }
        active.sort_by(|a, b| {
            b.severity
                .cmp(&a.severity)
                .then(a.since.total_cmp(&b.since))
        });
        self.active = active;
        fresh
    }

    pub fn for_pid(&self, pid: Pid) -> impl Iterator<Item = &Anomaly> {
        self.active.iter().filter(move |a| a.pid == pid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(samples: Vec<ProcSample>) -> ProcSeries {
        ProcSeries {
            pid: 42,
            name: "test".into(),
            start_time: 0,
            first_seen: 0.0,
            last_seen: samples.last().map(|s| s.ts).unwrap_or(0.0),
            samples: samples.into(),
            alive: true,
        }
    }

    fn sample(ts: f64, cpu: f32, mem: u64) -> ProcSample {
        ProcSample {
            ts,
            cpu,
            mem,
            read_bps: 0.0,
            write_bps: 0.0,
            state: ProcState::Running,
            children: 0,
        }
    }

    #[test]
    fn regression_on_a_line() {
        let pts: Vec<_> = (0..10).map(|i| (i as f64, 3.0 * i as f64 + 1.0)).collect();
        let (slope, r2) = linear_regression(&pts).unwrap();
        assert!((slope - 3.0).abs() < 1e-9);
        assert!((r2 - 1.0).abs() < 1e-9);
    }

    #[test]
    fn sustained_cpu_needs_duration() {
        let t = Thresholds::default();
        let short = series((0..10).map(|i| sample(i as f64, 99.0, 0)).collect());
        assert!(check_sustained_cpu(&short, &t).is_none());
        let long = series((0..40).map(|i| sample(i as f64, 99.0, 0)).collect());
        assert_eq!(check_sustained_cpu(&long, &t).unwrap().0, Severity::Warning);
        // A recent drop resets the counter to zero.
        let mut s: Vec<_> = (0..40).map(|i| sample(i as f64, 99.0, 0)).collect();
        s.push(sample(40.0, 5.0, 0));
        assert!(check_sustained_cpu(&series(s), &t).is_none());
    }

    #[test]
    fn detects_linear_memory_growth() {
        let t = Thresholds::default();
        let base = 100 * 1024 * 1024u64;
        // +5 MiB/min for 5 min, one sample per second.
        let leak = series(
            (0..=300)
                .map(|i| sample(i as f64, 1.0, base + i * 5 * 1024 * 1024 / 60))
                .collect(),
        );
        assert!(check_memory_leak(&leak, &t).is_some());
        // Stable memory: nothing.
        let stable = series(
            (0..=300)
                .map(|i| sample(i as f64, 1.0, base + (i % 7) * 1024))
                .collect(),
        );
        assert!(check_memory_leak(&stable, &t).is_none());
        // Insufficient window: nothing.
        let young = series(
            (0..=60)
                .map(|i| sample(i as f64, 1.0, base + i * 1024 * 1024))
                .collect(),
        );
        assert!(check_memory_leak(&young, &t).is_none());
    }

    #[test]
    fn memory_hog_levels() {
        let t = Thresholds::default();
        let s = series(vec![sample(0.0, 0.0, 600)]);
        assert_eq!(
            check_memory_hog(&s, 1000, &t).unwrap().0,
            Severity::Critical
        );
        let s = series(vec![sample(0.0, 0.0, 300)]);
        assert_eq!(check_memory_hog(&s, 1000, &t).unwrap().0, Severity::Warning);
        let s = series(vec![sample(0.0, 0.0, 100)]);
        assert!(check_memory_hog(&s, 1000, &t).is_none());
    }

    #[test]
    fn crash_loop_detection() {
        let cfg = Settings::default();
        let mut a = Analyzer::new();
        let mut h = History::new(600.0);
        h.system.push_back(crate::history::SystemSample {
            ts: 100.0,
            cpu: 0.0,
            mem_used: 0,
        });
        let events: Vec<_> = (0..5)
            .map(|i| ProcEvent {
                ts: 90.0 + i as f64,
                pid: 1000 + i,
                name: "crashy".into(),
                kind: ProcEventKind::Exited,
                lifetime: 2.0,
                cmd: String::new(),
            })
            .collect();
        let fresh = a.run(&h, &events, 1, &cfg);
        assert_eq!(fresh.len(), 1);
        assert_eq!(fresh[0].kind, AnomalyKind::CrashLoop);
        // No duplicate on the next cycle: the anomaly stays active but is no longer "new".
        assert!(a.run(&h, &[], 1, &cfg).is_empty());
        assert_eq!(a.active.len(), 1);
    }
}
