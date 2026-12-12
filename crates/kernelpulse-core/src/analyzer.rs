//! Heuristic detection of problematic processes.
//!
//! Each rule is a pure function on a process's series, testable in isolation.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::config::{IgnoreBinding, IgnoreRule, Os, Settings, Thresholds};
use crate::history::{History, ProcSample, ProcSeries};
use crate::identity::{AppIdentity, BackgroundLookup, IdentityLookup, Signature};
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

impl Anomaly {
    /// A program seen for the first time on this machine (T29). Info; Warning when the program
    /// is not signed and no package manager owns it. Never a verdict: the message only suggests
    /// having it scanned when it is unverified.
    pub fn new_application(pid: Pid, name: &str, signature: &Signature, since: f64) -> Self {
        let (severity, message) = match signature {
            Signature::Unsigned => (
                Severity::Warning,
                "first time this program is seen on this computer; it carries no valid \
                 signature and no package manager owns it"
                    .to_string(),
            ),
            _ => (
                Severity::Info,
                "first time this program is seen on this computer".to_string(),
            ),
        };
        Self {
            pid,
            name: name.to_string(),
            kind: AnomalyKind::NewApplication,
            severity,
            message,
            since,
        }
    }

    /// A program called `claimed` (a well-known system name) that runs from the wrong place or
    /// is signed by the wrong publisher (R2). Always critical; proposes a scan, gives no verdict.
    pub fn impersonation(pid: Pid, name: &str, claimed: &str, since: f64) -> Self {
        Self {
            pid,
            name: name.to_string(),
            kind: AnomalyKind::Impersonation,
            severity: AnomalyKind::Impersonation.default_severity(),
            message: format!(
                "carries the name of {claimed} but does not run from its usual location or is \
                 not signed by its usual publisher: scan it with your antivirus"
            ),
            since,
        }
    }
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

/// Whether an anomaly raised outside the rules is still worth showing: its process is alive, or
/// (no process) it is recent.
fn external_is_current(h: &History, a: &Anomaly, now: f64) -> bool {
    if a.pid == 0 {
        return now - a.since < EXTERNAL_PID0_TTL_SECS;
    }
    h.procs
        .get(&a.pid)
        .is_some_and(|s| s.alive && s.name == a.name)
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

/// What is known about the executable of an anomaly when an ignore rule is checked.
#[derive(Debug, Clone, Copy)]
pub struct IgnoreContext<'a> {
    pub exe_path: &'a str,
    /// Verified signer of the executable, `None` when unsigned or unverifiable.
    pub publisher: Option<&'a str>,
    /// SHA-256 of the executable, `None` when unreadable.
    pub sha256: Option<&'a str>,
}

impl IgnoreRule {
    /// A rule for `exe`: bound to the verified publisher when the program is signed, otherwise
    /// to its SHA-256 (computed on demand through `hash`). Covers every kind of anomaly except
    /// impersonation (see [`IgnoreRule::covers`]).
    pub fn for_executable(
        exe: &Path,
        identity: &AppIdentity,
        hash: impl FnOnce() -> Result<String>,
    ) -> Result<IgnoreRule> {
        let binding = match &identity.signature {
            Signature::Verified { signer } => IgnoreBinding::Publisher(signer.clone()),
            _ => IgnoreBinding::Sha256(hash()?),
        };
        Ok(IgnoreRule {
            display_name: identity.display_name.clone(),
            exe_path: exe.display().to_string(),
            binding,
            kind: None,
        })
    }

    /// Whether the rule is about the executable at `exe_path`: same path, compared without
    /// regard to case on Windows only. Cheap: no identity is needed.
    pub fn path_matches(&self, exe_path: &str, os: Os) -> bool {
        match os {
            Os::Windows => self.exe_path.to_lowercase() == exe_path.to_lowercase(),
            Os::Linux => self.exe_path == exe_path,
        }
    }

    /// Whether the rule covers this kind of anomaly. A rule for every kind never covers
    /// [`AnomalyKind::Impersonation`]: hiding the critical "this program carries the name of a
    /// system program" alert has to be a deliberate, explicit choice.
    pub fn covers(&self, kind: AnomalyKind) -> bool {
        match self.kind {
            Some(k) => k == kind,
            None => kind != AnomalyKind::Impersonation,
        }
    }

    /// Whether the anomaly of `kind` on this program is ignored: same path **and** the bound
    /// publisher or hash. A name alone never matches.
    pub fn matches(&self, ctx: &IgnoreContext, kind: AnomalyKind, os: Os) -> bool {
        if !self.covers(kind) || !self.path_matches(ctx.exe_path, os) {
            return false;
        }
        match &self.binding {
            IgnoreBinding::Publisher(wanted) => ctx.publisher == Some(wanted.as_str()),
            IgnoreBinding::Sha256(wanted) => ctx
                .sha256
                .is_some_and(|actual| actual.eq_ignore_ascii_case(wanted)),
        }
    }
}

/// Stateful analyzer: keeps the first-detection times and the history of
/// quick terminations (crash loops).
pub struct Analyzer {
    first_seen: HashMap<(Pid, AnomalyKind), f64>,
    short_exits: HashMap<String, VecDeque<f64>>,
    pub active: Vec<Anomaly>,
    /// Anomalies raised by the executable watcher (T29): kept while their process lives.
    external: Vec<Anomaly>,
    identity: Box<dyn IdentityLookup>,
    os: Os,
}

/// How long an external anomaly of no process (pid 0) stays in the active list (s).
const EXTERNAL_PID0_TTL_SECS: f64 = 600.0;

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
            external: Vec::new(),
            identity: Box::new(BackgroundLookup::new()),
            os: Os::current(),
        }
    }

    /// Answers the publisher / hash questions of the ignore rules with `identity`.
    pub fn with_identity(mut self, identity: Box<dyn IdentityLookup>) -> Self {
        self.identity = identity;
        self
    }

    /// Whether an ignore rule of `rules` covers this anomaly of the program `pid`. The path is
    /// compared first: no identity is computed unless a rule carries this very path.
    fn is_ignored(&self, h: &History, pid: Pid, kind: AnomalyKind, rules: &[IgnoreRule]) -> bool {
        let Some(exe) = h.procs.get(&pid).and_then(|s| s.exe.as_deref()) else {
            return false;
        };
        rules
            .iter()
            .filter(|r| r.covers(kind) && r.path_matches(exe, self.os))
            .any(|r| {
                let path = Path::new(exe);
                let (publisher, sha256) = match &r.binding {
                    IgnoreBinding::Publisher(_) => (self.identity.publisher(path), None),
                    IgnoreBinding::Sha256(_) => (None, self.identity.sha256(path)),
                };
                let ctx = IgnoreContext {
                    exe_path: exe,
                    publisher: publisher.as_deref(),
                    sha256: sha256.as_deref(),
                };
                r.matches(&ctx, kind, self.os)
            })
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
                        "{} quick exits (< 30 s) in {:.0} s",
                        q.len(),
                        t.crash_loop_window_secs
                    ),
                ));
            }
        }

        // Programs the user chose to ignore are neither reported nor logged.
        if !cfg.ignore.is_empty() {
            found.retain(|f| !self.is_ignored(h, f.0, f.2, &cfg.ignore));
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
        // Anomalies of the executable watcher stay while their process lives.
        self.external.retain(|a| external_is_current(h, a, now));
        active.extend(self.external.iter().cloned());
        active.sort_by(|a, b| {
            b.severity
                .cmp(&a.severity)
                .then(a.since.total_cmp(&b.since))
        });
        self.active = active;
        fresh
    }

    /// Takes in the anomalies found outside [`Analyzer::run`] (new application, impersonation):
    /// those an ignore rule covers are dropped, the others join the active list until their
    /// process ends. Returns the ones kept, to be persisted and notified like fresh anomalies.
    pub fn admit(&mut self, h: &History, cfg: &Settings, found: Vec<Anomaly>) -> Vec<Anomaly> {
        let mut kept = Vec::new();
        for a in found {
            if !cfg.ignore.is_empty() && self.is_ignored(h, a.pid, a.kind, &cfg.ignore) {
                continue;
            }
            self.external.push(a.clone());
            self.active.push(a.clone());
            kept.push(a);
        }
        self.active.sort_by(|a, b| {
            b.severity
                .cmp(&a.severity)
                .then(a.since.total_cmp(&b.since))
        });
        kept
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
            exe: None,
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

    #[test]
    fn crash_loop_message_is_english() {
        // CR59: analyzer messages are English like the rest of the code.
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
        assert!(fresh[0].message.is_ascii(), "{}", fresh[0].message);
        assert!(
            fresh[0].message.contains("quick exits"),
            "{}",
            fresh[0].message
        );
    }

    // ---- Ignore rules (T19) ----

    use crate::config::{IgnoreBinding, IgnoreRule, Os};
    use crate::identity::{AppIdentity, IdentityLookup, Signature};
    use crate::model::{ProcInfo, Snapshot, SystemStats};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const ENCODER: &str = "/opt/build/encoder";

    /// Scripted identity of every executable; counts the questions it is asked.
    struct FakeLookup {
        publisher: Option<String>,
        hash: Option<String>,
        calls: Arc<AtomicUsize>,
    }

    impl FakeLookup {
        fn new(publisher: Option<&str>, hash: Option<&str>) -> (Self, Arc<AtomicUsize>) {
            let calls = Arc::new(AtomicUsize::new(0));
            let lookup = Self {
                publisher: publisher.map(str::to_string),
                hash: hash.map(str::to_string),
                calls: calls.clone(),
            };
            (lookup, calls)
        }
    }

    impl IdentityLookup for FakeLookup {
        fn publisher(&self, _exe: &Path) -> Option<String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.publisher.clone()
        }
        fn sha256(&self, _exe: &Path) -> Option<String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.hash.clone()
        }
    }

    fn proc_info(exe: &str, mem: u64) -> ProcInfo {
        ProcInfo {
            pid: 7,
            ppid: Some(1),
            name: Path::new(exe)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            exe: Some(exe.to_string()),
            cmd: vec![],
            user: None,
            state: ProcState::Running,
            cpu: 99.0,
            mem,
            vmem: 0,
            threads: None,
            read_bps: 0.0,
            write_bps: 0.0,
            start_time: 1,
            run_time: 0,
            nice: None,
        }
    }

    /// A program that has been burning the CPU for 40 s (and holding `mem` bytes of memory).
    fn busy_history(exe: &str, mem: u64) -> History {
        let mut h = History::new(600.0);
        for i in 0..40 {
            let snap = Snapshot {
                system: SystemStats {
                    ts: i as f64,
                    ..Default::default()
                },
                processes: vec![proc_info(exe, mem)],
            };
            h.push(&snap);
        }
        h
    }

    fn rule(path: &str, binding: IgnoreBinding, kind: Option<AnomalyKind>) -> IgnoreRule {
        IgnoreRule {
            display_name: "encoder".into(),
            exe_path: path.into(),
            binding,
            kind,
        }
    }

    fn settings_with(rules: Vec<IgnoreRule>) -> Settings {
        Settings {
            ignore: rules,
            ..Settings::default()
        }
    }

    fn analyzer_with(publisher: Option<&str>, hash: Option<&str>) -> (Analyzer, Arc<AtomicUsize>) {
        let (lookup, calls) = FakeLookup::new(publisher, hash);
        (Analyzer::new().with_identity(Box::new(lookup)), calls)
    }

    fn kinds(a: &Analyzer) -> Vec<AnomalyKind> {
        a.active.iter().map(|x| x.kind).collect()
    }

    #[test]
    fn ignored_program_never_reported() {
        for binding in [
            IgnoreBinding::Publisher("Acme Corp".into()),
            IgnoreBinding::Sha256("ab".repeat(32)),
        ] {
            let h = busy_history(ENCODER, 10);
            let cfg = settings_with(vec![rule(ENCODER, binding, None)]);
            let (mut a, _) = analyzer_with(Some("Acme Corp"), Some(&"ab".repeat(32)));
            assert!(a.run(&h, &[], 1 << 40, &cfg).is_empty());
            assert!(a.active.is_empty());
        }
        // Without the rule the same program is reported.
        let h = busy_history(ENCODER, 10);
        let (mut a, _) = analyzer_with(Some("Acme Corp"), None);
        assert_eq!(a.run(&h, &[], 1 << 40, &Settings::default()).len(), 1);
    }

    #[test]
    fn ignore_one_kind_keeps_others() {
        // Burning the CPU and holding 60 % of the memory: two anomalies.
        let h = busy_history(ENCODER, 600);
        let ignore_cpu = rule(
            ENCODER,
            IgnoreBinding::Publisher("Acme Corp".into()),
            Some(AnomalyKind::SustainedCpu),
        );
        let cfg = settings_with(vec![ignore_cpu]);
        let (mut a, _) = analyzer_with(Some("Acme Corp"), None);
        let fresh = a.run(&h, &[], 1000, &cfg);
        assert_eq!(kinds(&a), vec![AnomalyKind::MemoryHog]);
        assert_eq!(fresh.len(), 1);
    }

    fn matches(rule: &IgnoreRule, exe: &str, os: Os) -> bool {
        let ctx = IgnoreContext {
            exe_path: exe,
            publisher: Some("Acme Corp"),
            sha256: None,
        };
        rule.matches(&ctx, AnomalyKind::SustainedCpu, os)
    }

    #[test]
    fn ignore_matching_is_case_insensitive_on_windows_only() {
        let r = rule(
            r"C:\Tools\Encoder.exe",
            IgnoreBinding::Publisher("Acme Corp".into()),
            None,
        );
        assert!(matches(&r, r"C:\Tools\Encoder.exe", Os::Windows));
        assert!(matches(&r, r"c:\tools\encoder.EXE", Os::Windows));
        assert!(!matches(&r, r"c:\tools\encoder.EXE", Os::Linux));
        assert!(matches(&r, r"C:\Tools\Encoder.exe", Os::Linux));
    }

    #[test]
    fn name_alone_never_matches() {
        let r = rule(ENCODER, IgnoreBinding::Publisher("Acme Corp".into()), None);
        let ctx = IgnoreContext {
            exe_path: "encoder",
            publisher: Some("Acme Corp"),
            sha256: None,
        };
        assert!(!r.matches(&ctx, AnomalyKind::SustainedCpu, Os::Linux));
    }

    #[test]
    fn renamed_binary_does_not_inherit_ignore() {
        let cfg = settings_with(vec![rule(
            ENCODER,
            IgnoreBinding::Publisher("Acme Corp".into()),
            None,
        )]);
        for other in ["/tmp/encoder", "/opt/build/encoder2"] {
            let h = busy_history(other, 10);
            let (mut a, _) = analyzer_with(Some("Acme Corp"), Some("ff"));
            assert_eq!(
                a.run(&h, &[], 1 << 40, &cfg).len(),
                1,
                "{other} must be reported"
            );
        }
    }

    #[test]
    fn ignore_survives_update_of_signed_app() {
        let cfg = settings_with(vec![rule(
            "/opt/firefox/firefox",
            IgnoreBinding::Publisher("Mozilla Corporation".into()),
            None,
        )]);
        let h = busy_history("/opt/firefox/firefox", 10);
        // New content (new hash), same verified publisher.
        let (mut a, _) = analyzer_with(Some("Mozilla Corporation"), Some("new-hash"));
        assert!(a.run(&h, &[], 1 << 40, &cfg).is_empty());
    }

    #[test]
    fn publisher_rule_rejects_changed_publisher() {
        let cfg = settings_with(vec![rule(
            ENCODER,
            IgnoreBinding::Publisher("Acme Corp".into()),
            None,
        )]);
        for publisher in [Some("Evil Corp"), None] {
            let h = busy_history(ENCODER, 10);
            let (mut a, _) = analyzer_with(publisher, Some("ff"));
            assert_eq!(a.run(&h, &[], 1 << 40, &cfg).len(), 1, "{publisher:?}");
        }
    }

    #[test]
    fn modified_binary_at_same_path_is_not_ignored() {
        let cfg = settings_with(vec![rule(
            ENCODER,
            IgnoreBinding::Sha256("aa".repeat(32)),
            None,
        )]);
        let h = busy_history(ENCODER, 10);
        let (mut a, _) = analyzer_with(None, Some(&"bb".repeat(32)));
        assert_eq!(a.run(&h, &[], 1 << 40, &cfg).len(), 1);
        // Unreadable file: the rule does not match either.
        let h = busy_history(ENCODER, 10);
        let (mut a, _) = analyzer_with(None, None);
        assert_eq!(a.run(&h, &[], 1 << 40, &cfg).len(), 1);
    }

    #[test]
    fn ignore_check_prefilters_by_path() {
        let cfg = settings_with(vec![rule(
            ENCODER,
            IgnoreBinding::Publisher("Acme Corp".into()),
            None,
        )]);
        let h = busy_history("/usr/bin/other", 10);
        let (mut a, calls) = analyzer_with(Some("Acme Corp"), Some("ff"));
        assert_eq!(a.run(&h, &[], 1 << 40, &cfg).len(), 1);
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "no identity for another path"
        );
        // Same path: the identity is consulted.
        let h = busy_history(ENCODER, 10);
        let (mut a, calls) = analyzer_with(Some("Acme Corp"), Some("ff"));
        a.run(&h, &[], 1 << 40, &cfg);
        assert!(calls.load(Ordering::SeqCst) > 0);
    }

    #[test]
    fn default_analyzer_never_hashes_in_the_calling_thread() {
        // CR13: the default identity lookup answers "not ready" at once and computes in the
        // background, so a big executable cannot freeze the thread that holds the shared lock.
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("encoder");
        std::fs::write(&exe, b"abc").unwrap();
        let exe = exe.to_string_lossy().into_owned();
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let cfg = settings_with(vec![rule(&exe, IgnoreBinding::Sha256(abc.into()), None)]);
        let h = busy_history(&exe, 10);
        let mut a = Analyzer::new();
        assert_eq!(
            a.run(&h, &[], 1 << 40, &cfg).len(),
            1,
            "the hash is not ready on the first analysis: the rule is treated as unmatched"
        );
        // Once the background hash is ready, the rule applies.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            a.run(&h, &[], 1 << 40, &cfg);
            if a.active.is_empty() {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "rule never applied");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn identity(signature: Signature) -> AppIdentity {
        AppIdentity {
            display_name: "Encoder".into(),
            publisher: None,
            signature,
            description: None,
            icon_key: None,
            package: None,
            impersonation: None,
        }
    }

    #[test]
    fn all_kinds_rule_does_not_cover_impersonation() {
        // "Ignore every anomaly of this program" must never hide the critical alert that a
        // program carries the name of a system program (R2).
        let binding = IgnoreBinding::Publisher("Acme Corp".into());
        let all = rule(ENCODER, binding.clone(), None);
        assert!(all.covers(AnomalyKind::SustainedCpu));
        assert!(all.covers(AnomalyKind::NewApplication));
        assert!(!all.covers(AnomalyKind::Impersonation));
        let ctx = IgnoreContext {
            exe_path: ENCODER,
            publisher: Some("Acme Corp"),
            sha256: None,
        };
        assert!(!all.matches(&ctx, AnomalyKind::Impersonation, Os::Linux));
        // Naming the kind explicitly is still possible.
        let named = rule(ENCODER, binding, Some(AnomalyKind::Impersonation));
        assert!(named.covers(AnomalyKind::Impersonation));
        assert!(named.matches(&ctx, AnomalyKind::Impersonation, Os::Linux));

        // Through the analyzer: the impersonation alert is kept, the new-application one is not.
        let h = busy_history(ENCODER, 10);
        let cfg = settings_with(vec![all]);
        let (mut a, _) = analyzer_with(Some("Acme Corp"), None);
        let kept = a.admit(
            &h,
            &cfg,
            vec![
                Anomaly::impersonation(7, "encoder", "svchost.exe", 1.0),
                Anomaly::new_application(7, "encoder", &Signature::Unsigned, 1.0),
            ],
        );
        assert_eq!(
            kept.iter().map(|x| x.kind).collect::<Vec<_>>(),
            vec![AnomalyKind::Impersonation]
        );
    }

    #[test]
    fn for_executable_binds_to_publisher_when_signed_else_to_hash() {
        let exe = PathBuf::from(ENCODER);
        let signed = identity(Signature::Verified {
            signer: "Acme Corp".into(),
        });
        let r = IgnoreRule::for_executable(&exe, &signed, || panic!("no hash for a signed app"))
            .unwrap();
        assert_eq!(r.binding, IgnoreBinding::Publisher("Acme Corp".into()));
        assert_eq!(r.exe_path, ENCODER);
        assert_eq!(r.kind, None);
        for sig in [Signature::Unsigned, Signature::Unknown] {
            let r =
                IgnoreRule::for_executable(&exe, &identity(sig), || Ok("cd".repeat(32))).unwrap();
            assert_eq!(r.binding, IgnoreBinding::Sha256("cd".repeat(32)));
        }
        let err = IgnoreRule::for_executable(&exe, &identity(Signature::Unsigned), || {
            anyhow::bail!("unreadable")
        });
        assert!(err.is_err());
    }
}
