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

/// Whether an anomaly raised outside the rules is still detected: its process is alive (the
/// same one, not a reused PID), or (no process) it is recent.
fn external_is_current(h: &History, e: &Episode, now: f64) -> bool {
    let a = &e.anomaly;
    if a.pid == 0 {
        return now - e.since < EXTERNAL_PID0_TTL_SECS;
    }
    h.procs.get(&a.pid).is_some_and(|s| {
        s.alive && s.name == a.name && (e.start_time == 0 || s.start_time == e.start_time)
    })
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

/// How long (s) an anomaly that is no longer detected stays listed, flagged as held, before its
/// episode ends. A detection inside this delay continues the same episode: nothing is new.
pub const EPISODE_HOLD_SECS: f64 = 300.0;

/// Most episodes tracked at once. Past it the ones that matter least are forgotten: held before
/// live, oldest first, impersonations last.
const MAX_EPISODES: usize = 4096;

/// How long an external anomaly of no process (pid 0) counts as detected (s).
const EXTERNAL_PID0_TTL_SECS: f64 = 600.0;

/// What an episode is about. Per-process kinds follow the process (PID **and** start time, so a
/// reused PID is another process); kinds that have no stable PID follow the program (name and
/// executable path); an impersonation is never merged into anything.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum EpisodeKey {
    Process {
        pid: Pid,
        start_time: u64,
        kind: AnomalyKind,
    },
    Program {
        name: String,
        exe: Option<String>,
        kind: AnomalyKind,
    },
    /// An episode of its own (R15).
    Unique(u64),
}

/// A run of detections of the same thing, from the first one until `EPISODE_HOLD_SECS` after the
/// last one.
#[derive(Debug)]
struct Episode {
    /// First detection: what the anomaly reports as `since`.
    since: f64,
    last_detected: f64,
    /// Worst severity seen in this episode: only a worse one is new again.
    peak: Severity,
    /// The latest detection (what is listed, also while held).
    anomaly: Anomaly,
    exe: Option<String>,
    start_time: u64,
    /// Raised outside the rules (executable watcher): detected as long as its process lives.
    external: bool,
}

/// One detection of one cycle, before it is matched with an episode.
struct Detection {
    key: EpisodeKey,
    pid: Pid,
    name: String,
    kind: AnomalyKind,
    severity: Severity,
    message: String,
    exe: Option<String>,
    start_time: u64,
    /// Start of the episode if this detection begins one.
    since: f64,
}

/// An executable path as part of a program identity: case-insensitive on Windows only.
fn program_exe(os: Os, exe: Option<&str>) -> Option<String> {
    exe.map(|e| match os {
        Os::Windows => e.to_lowercase(),
        Os::Linux => e.to_string(),
    })
}

/// Whether the ignore rules of `rules` cover this anomaly of the program at `exe`. The path is
/// compared first: no identity is computed unless a rule carries this very path.
fn ignored_by(
    identity: &dyn IdentityLookup,
    os: Os,
    exe: Option<&str>,
    kind: AnomalyKind,
    rules: &[IgnoreRule],
) -> bool {
    let Some(exe) = exe else {
        return false;
    };
    rules
        .iter()
        .filter(|r| r.covers(kind) && r.path_matches(exe, os))
        .any(|r| {
            let path = Path::new(exe);
            let (publisher, sha256) = match &r.binding {
                IgnoreBinding::Publisher(_) => (identity.publisher(path), None),
                IgnoreBinding::Sha256(_) => (None, identity.sha256(path)),
            };
            let ctx = IgnoreContext {
                exe_path: exe,
                publisher: publisher.as_deref(),
                sha256: sha256.as_deref(),
            };
            r.matches(&ctx, kind, os)
        })
}

/// Sort order of the active list: worst first, then oldest.
fn by_importance(a: &Anomaly, b: &Anomaly) -> std::cmp::Ordering {
    b.severity
        .cmp(&a.severity)
        .then(a.since.total_cmp(&b.since))
        .then(a.pid.cmp(&b.pid))
}

/// Stateful analyzer: follows anomaly **episodes** (see [`EPISODE_HOLD_SECS`]) and the history of
/// quick terminations (crash loops).
pub struct Analyzer {
    episodes: HashMap<EpisodeKey, Episode>,
    /// Quick exits by program (name, executable path).
    short_exits: HashMap<(String, Option<String>), VecDeque<f64>>,
    /// Name and executable of every live process at the previous cycle: an exit event only
    /// carries the PID and the name, and the process is gone from the history by then.
    exes: HashMap<Pid, (String, Option<String>)>,
    /// Episodes listed in `active` but not detected this cycle: (pid, kind, since bits).
    held: HashSet<(Pid, AnomalyKind, u64)>,
    next_unique: u64,
    pub active: Vec<Anomaly>,
    identity: Box<dyn IdentityLookup>,
    os: Os,
}

impl Default for Analyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl Analyzer {
    pub fn new() -> Self {
        Self {
            episodes: HashMap::new(),
            short_exits: HashMap::new(),
            exes: HashMap::new(),
            held: HashSet::new(),
            next_unique: 0,
            active: Vec::new(),
            identity: Box::new(BackgroundLookup::new()),
            os: Os::current(),
        }
    }

    /// Answers the publisher / hash questions of the ignore rules with `identity`.
    pub fn with_identity(mut self, identity: Box<dyn IdentityLookup>) -> Self {
        self.identity = identity;
        self
    }

    /// Whether an ignore rule of `rules` covers this anomaly of the program `pid`.
    fn is_ignored(&self, h: &History, pid: Pid, kind: AnomalyKind, rules: &[IgnoreRule]) -> bool {
        let exe = h.procs.get(&pid).and_then(|s| s.exe.as_deref());
        ignored_by(&*self.identity, self.os, exe, kind, rules)
    }

    /// Time of the cycle: the latest system sample.
    fn cycle_time(h: &History) -> f64 {
        h.system
            .back()
            .map(|s| s.ts)
            .unwrap_or_else(crate::model::now_ts)
    }

    /// Analyzes the history and returns the **new** anomalies: the start of an episode, or an
    /// escalation of its severity. An anomaly that is still there, or not detected for less than
    /// [`EPISODE_HOLD_SECS`], is never new.
    pub fn run(
        &mut self,
        h: &History,
        events: &[ProcEvent],
        mem_total: u64,
        cfg: &Settings,
    ) -> Vec<Anomaly> {
        let t = &cfg.thresholds;
        let now = Self::cycle_time(h);
        let mut found: Vec<Detection> = Vec::new();

        for s in h.procs.values() {
            let mut add = |kind: AnomalyKind, r: Option<(Severity, String)>| {
                if let Some((severity, message)) = r {
                    found.push(Detection {
                        key: EpisodeKey::Process {
                            pid: s.pid,
                            start_time: s.start_time,
                            kind,
                        },
                        pid: s.pid,
                        name: s.name.clone(),
                        kind,
                        severity,
                        message,
                        exe: s.exe.clone(),
                        start_time: s.start_time,
                        since: now,
                    });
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

        // Crash loops: repeated quick terminations of the same program (name and executable).
        for e in events
            .iter()
            .filter(|e| e.kind == ProcEventKind::Exited && e.lifetime < 30.0)
        {
            let exe = self
                .exes
                .get(&e.pid)
                .filter(|(name, _)| *name == e.name)
                .and_then(|(_, exe)| program_exe(self.os, exe.as_deref()));
            self.short_exits
                .entry((e.name.clone(), exe))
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
        for ((name, exe), q) in &self.short_exits {
            // Exits whose executable could not be read (zombie, gone during the enumeration)
            // may belong to any program of that name: they count for the ones whose path is
            // known, and for a program of its own only when no path is known at all.
            let unknown = match exe {
                Some(_) => self
                    .short_exits
                    .get(&(name.clone(), None))
                    .map_or(0, VecDeque::len),
                None if self
                    .short_exits
                    .keys()
                    .any(|(n, e)| n == name && e.is_some()) =>
                {
                    continue;
                }
                None => 0,
            };
            let exits = q.len() + unknown;
            if exits < t.crash_loop_count {
                continue;
            }
            // The program's most recent process, if any (otherwise 0).
            let latest = h
                .procs
                .values()
                .filter(|s| {
                    s.name == *name
                        && (exe.is_none() || program_exe(self.os, s.exe.as_deref()) == *exe)
                })
                .max_by_key(|s| (s.start_time, s.pid));
            found.push(Detection {
                key: EpisodeKey::Program {
                    name: name.clone(),
                    exe: exe.clone(),
                    kind: AnomalyKind::CrashLoop,
                },
                pid: latest.map_or(0, |s| s.pid),
                name: name.clone(),
                kind: AnomalyKind::CrashLoop,
                severity: Severity::Warning,
                message: format!(
                    "{} quick exits (< 30 s) in {:.0} s",
                    exits, t.crash_loop_window_secs
                ),
                exe: exe.clone().or_else(|| latest.and_then(|s| s.exe.clone())),
                start_time: latest.map_or(0, |s| s.start_time),
                since: now,
            });
        }

        // Programs the user chose to ignore are neither reported nor logged, nor held.
        if !cfg.ignore.is_empty() {
            let (identity, os) = (&*self.identity, self.os);
            found.retain(|d| !ignored_by(identity, os, d.exe.as_deref(), d.kind, &cfg.ignore));
            self.episodes.retain(|_, e| {
                !ignored_by(identity, os, e.exe.as_deref(), e.anomaly.kind, &cfg.ignore)
            });
        }

        let mut fresh = Vec::new();
        for d in found {
            fresh.extend(self.record(now, d, false));
        }
        // Anomalies of the executable watcher count as detected while their process lives.
        for e in self.episodes.values_mut().filter(|e| e.external) {
            if external_is_current(h, e, now) {
                e.last_detected = now;
            }
        }
        self.remember_exes(h);
        self.settle(h, now);
        fresh
    }

    /// Takes in the anomalies found outside [`Analyzer::run`] (new application, impersonation):
    /// those an ignore rule covers are dropped, the others join the episodes like any other
    /// anomaly (an impersonation never does: each one stays an alert of its own, R15). Returns
    /// the ones that are new (start of an episode or escalation), to be persisted and notified.
    pub fn admit(&mut self, h: &History, cfg: &Settings, found: Vec<Anomaly>) -> Vec<Anomaly> {
        let now = Self::cycle_time(h);
        let mut kept = Vec::new();
        for a in found {
            if !cfg.ignore.is_empty() && self.is_ignored(h, a.pid, a.kind, &cfg.ignore) {
                continue;
            }
            let series = h.procs.get(&a.pid).filter(|s| s.name == a.name);
            let start_time = series.map_or(0, |s| s.start_time);
            let key = if a.kind == AnomalyKind::Impersonation {
                self.next_unique += 1;
                EpisodeKey::Unique(self.next_unique)
            } else if a.pid == 0 {
                // No process, so no path: the name alone cannot tell two binaries apart (R17).
                self.next_unique += 1;
                EpisodeKey::Unique(self.next_unique)
            } else {
                EpisodeKey::Process {
                    pid: a.pid,
                    start_time,
                    kind: a.kind,
                }
            };
            let d = Detection {
                key,
                pid: a.pid,
                name: a.name,
                kind: a.kind,
                severity: a.severity,
                message: a.message,
                exe: series.and_then(|s| s.exe.clone()),
                start_time,
                since: a.since,
            };
            kept.extend(self.record(now, d, true));
        }
        self.settle(h, now);
        kept
    }

    /// Matches a detection with its episode. Returns the anomaly when it is new: the episode
    /// starts, or the severity goes above the worst one of the episode so far.
    fn record(&mut self, now: f64, d: Detection, external: bool) -> Option<Anomaly> {
        let anomaly = |since: f64, d: Detection| Anomaly {
            pid: d.pid,
            name: d.name,
            kind: d.kind,
            severity: d.severity,
            message: d.message,
            since,
        };
        if let Some(e) = self.episodes.get_mut(&d.key) {
            e.last_detected = now;
            let escalated = d.severity > e.peak;
            e.peak = e.peak.max(d.severity);
            e.exe.clone_from(&d.exe);
            e.start_time = d.start_time;
            e.anomaly = anomaly(e.since, d);
            return escalated.then(|| e.anomaly.clone());
        }
        let key = d.key.clone();
        let episode = Episode {
            since: d.since,
            last_detected: now,
            peak: d.severity,
            exe: d.exe.clone(),
            start_time: d.start_time,
            external,
            anomaly: anomaly(d.since, d),
        };
        let fresh = episode.anomaly.clone();
        self.episodes.insert(key, episode);
        Some(fresh)
    }

    /// Forgets what the program table of the previous cycle held for processes that are gone
    /// and learns the new ones.
    fn remember_exes(&mut self, h: &History) {
        self.exes.retain(|pid, _| h.procs.contains_key(pid));
        for s in h.procs.values() {
            let known = self
                .exes
                .get(&s.pid)
                .is_some_and(|(name, exe)| *name == s.name && *exe == s.exe);
            if !known {
                self.exes.insert(s.pid, (s.name.clone(), s.exe.clone()));
            }
        }
    }

    /// Ends the episodes held long enough, keeps the number of episodes bounded and rebuilds
    /// `active` (held anomalies included, flagged for [`Analyzer::is_held`]).
    fn settle(&mut self, h: &History, now: f64) {
        self.episodes.retain(|k, e| {
            // The PID of a gone process, taken again by another one: the old anomaly is no
            // longer about that PID and must not be shown on the newcomer.
            if let EpisodeKey::Process {
                pid, start_time, ..
            } = k
                && *start_time != 0
                && h.procs
                    .get(pid)
                    .is_some_and(|s| s.start_time != *start_time)
            {
                return false;
            }
            // A clock that stepped back must not keep an episode alive for ever.
            e.last_detected = e.last_detected.min(now);
            now - e.last_detected < EPISODE_HOLD_SECS
        });
        if self.episodes.len() > MAX_EPISODES {
            let excess = self.episodes.len() - MAX_EPISODES;
            // Forgotten first: held ones, then the oldest; an impersonation goes last.
            let mut order: Vec<_> = self
                .episodes
                .iter()
                .map(|(k, e)| {
                    let live = e.last_detected >= now;
                    let age = if live { e.since } else { e.last_detected };
                    (
                        k.clone(),
                        e.anomaly.kind == AnomalyKind::Impersonation,
                        live,
                        age,
                    )
                })
                .collect();
            order.sort_by(|a, b| a.1.cmp(&b.1).then(a.2.cmp(&b.2)).then(a.3.total_cmp(&b.3)));
            for (key, ..) in order.into_iter().take(excess) {
                self.episodes.remove(&key);
            }
        }
        self.active = self.episodes.values().map(|e| e.anomaly.clone()).collect();
        self.active.sort_by(by_importance);
        self.held = self
            .episodes
            .values()
            .filter(|e| e.last_detected < now)
            .map(|e| (e.anomaly.pid, e.anomaly.kind, e.since.to_bits()))
            .collect();
    }

    /// Whether `a`, listed in `active`, is held: not detected this cycle, kept for at most
    /// [`EPISODE_HOLD_SECS`] after its last detection.
    pub fn is_held(&self, a: &Anomaly) -> bool {
        self.held.contains(&(a.pid, a.kind, a.since.to_bits()))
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

    // ---- Episodes and hysteresis (N2) ----

    /// Memory budget given to `Rig::step`: 300 is a warning (30 %), 600 is critical (60 %).
    const RIG_MEM_TOTAL: u64 = 1000;
    const WARN_MEM: u64 = 300;
    const CRIT_MEM: u64 = 600;
    const CALM_MEM: u64 = 10;

    /// Drives a history and an analyzer through scripted cycles.
    struct Rig {
        h: History,
        a: Analyzer,
        cfg: Settings,
        ts: f64,
    }

    impl Rig {
        fn new() -> Self {
            Self::with(Analyzer::new(), Settings::default())
        }

        fn with(a: Analyzer, cfg: Settings) -> Self {
            Self {
                h: History::new(600.0),
                a,
                cfg,
                ts: 1_000.0,
            }
        }

        /// One cycle, `dt` seconds after the previous one; returns the new anomalies.
        fn step(&mut self, dt: f64, procs: Vec<ProcInfo>) -> Vec<Anomaly> {
            self.ts += dt;
            let snap = Snapshot {
                system: SystemStats {
                    ts: self.ts,
                    ..Default::default()
                },
                processes: procs,
            };
            let events = self.h.push(&snap);
            self.a.run(&self.h, &events, RIG_MEM_TOTAL, &self.cfg)
        }
    }

    fn ep_proc(pid: Pid, name: &str, exe: &str, start_time: u64, mem: u64) -> ProcInfo {
        ProcInfo {
            pid,
            ppid: Some(1),
            name: name.to_string(),
            exe: Some(exe.to_string()),
            cmd: vec![],
            user: None,
            state: ProcState::Sleeping,
            cpu: 0.0,
            mem,
            vmem: 0,
            threads: None,
            read_bps: 0.0,
            write_bps: 0.0,
            start_time,
            run_time: 0,
            nice: None,
        }
    }

    /// The `i`-th short-lived incarnation of a program that keeps being restarted: a new PID and
    /// a new start time every cycle.
    fn short_lived(name: &str, exe: &str, base_pid: Pid, i: u32) -> ProcInfo {
        ep_proc(base_pid + i, name, exe, 10_000 + u64::from(i), CALM_MEM)
    }

    fn of_kind(anomalies: &[Anomaly], kind: AnomalyKind) -> Vec<&Anomaly> {
        anomalies.iter().filter(|a| a.kind == kind).collect()
    }

    fn encoder_at(mem: u64) -> Vec<ProcInfo> {
        vec![ep_proc(7, "encoder", "/opt/encoder", 1, mem)]
    }

    #[test]
    fn pid_change_does_not_start_a_new_episode() {
        // The observed bug: a program restarted every cycle gets a new PID every cycle, and
        // every PID used to be a new anomaly.
        let mut rig = Rig::new();
        let mut fresh_loops = 0;
        for i in 0..60 {
            let procs = vec![short_lived("sleep", "/usr/bin/sleep", 100, i)];
            fresh_loops += of_kind(&rig.step(5.0, procs), AnomalyKind::CrashLoop).len();
        }
        assert_eq!(
            fresh_loops, 1,
            "one episode, however many PIDs it went through"
        );
        let loops = of_kind(&rig.a.active, AnomalyKind::CrashLoop);
        assert_eq!(loops.len(), 1);
        // The reported PID is the most recent one of the program, not an arbitrary one.
        assert_eq!(loops[0].pid, 100 + 59);
    }

    #[test]
    fn episode_survives_a_gap_shorter_than_hold() {
        let mut rig = Rig::new();
        assert_eq!(rig.step(5.0, encoder_at(WARN_MEM)).len(), 1);
        // Not detected for 200 s (< EPISODE_HOLD_SECS), then detected again.
        for _ in 0..10 {
            assert!(rig.step(20.0, encoder_at(CALM_MEM)).is_empty());
        }
        assert!(
            rig.step(5.0, encoder_at(WARN_MEM)).is_empty(),
            "a re-detection inside the hold is the same episode"
        );
        assert_eq!(rig.a.active.len(), 1);
    }

    #[test]
    fn held_anomaly_stays_in_active_with_hold_status() {
        let mut rig = Rig::new();
        rig.step(5.0, encoder_at(WARN_MEM));
        assert!(!rig.a.is_held(&rig.a.active[0]), "detected now: not held");
        // No longer detected: still listed, flagged as held, never "fresh".
        assert!(rig.step(5.0, encoder_at(CALM_MEM)).is_empty());
        assert_eq!(rig.a.active.len(), 1, "a held anomaly is never lost");
        assert!(rig.a.is_held(&rig.a.active[0]));
        // Even when its process has ended.
        assert!(rig.step(5.0, vec![]).is_empty());
        assert_eq!(rig.a.active.len(), 1);
        assert_eq!(rig.a.active[0].pid, 7);
        assert!(rig.a.is_held(&rig.a.active[0]));
        // Detected again: live again.
        rig.step(5.0, encoder_at(WARN_MEM));
        assert_eq!(rig.a.active.len(), 1);
        assert!(!rig.a.is_held(&rig.a.active[0]));
    }

    #[test]
    fn episode_ends_after_hold_and_can_restart() {
        let mut rig = Rig::new();
        rig.step(5.0, encoder_at(WARN_MEM));
        let first_since = rig.a.active[0].since;
        // 295 s without detection: still held.
        rig.step(5.0, encoder_at(CALM_MEM));
        rig.step(290.0, encoder_at(CALM_MEM));
        assert_eq!(rig.a.active.len(), 1);
        // EPISODE_HOLD_SECS after the last detection the episode is over.
        rig.step(5.0, encoder_at(CALM_MEM));
        assert!(rig.a.active.is_empty(), "{:?}", rig.a.active);
        // A new detection is a new episode: fresh again, with its own start.
        let fresh = rig.step(5.0, encoder_at(WARN_MEM));
        assert_eq!(fresh.len(), 1);
        assert!(fresh[0].since > first_since);
    }

    #[test]
    fn severity_escalation_is_fresh_again() {
        let mut rig = Rig::new();
        assert_eq!(rig.step(5.0, encoder_at(WARN_MEM)).len(), 1);
        assert!(rig.step(5.0, encoder_at(WARN_MEM)).is_empty());
        let fresh = rig.step(5.0, encoder_at(CRIT_MEM));
        assert_eq!(fresh.len(), 1);
        assert_eq!(fresh[0].severity, Severity::Critical);
        // Falling back and rising again inside the episode is not a new escalation.
        assert!(rig.step(5.0, encoder_at(WARN_MEM)).is_empty());
        assert!(rig.step(5.0, encoder_at(CRIT_MEM)).is_empty());
    }

    #[test]
    fn two_programs_two_episodes() {
        let mut rig = Rig::new();
        let mut fresh_loops = Vec::new();
        for i in 0..30 {
            let procs = vec![
                short_lived("alpha", "/opt/alpha/alpha", 100, i),
                short_lived("beta", "/opt/beta/beta", 500, i),
            ];
            let fresh = rig.step(5.0, procs);
            fresh_loops.extend(of_kind(&fresh, AnomalyKind::CrashLoop).into_iter().cloned());
        }
        let mut names: Vec<_> = fresh_loops.iter().map(|a| a.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["alpha", "beta"]);
        assert_eq!(of_kind(&rig.a.active, AnomalyKind::CrashLoop).len(), 2);
    }

    #[test]
    fn two_instances_of_one_program_stay_two_anomalies_for_per_process_kinds() {
        let mut rig = Rig::new();
        let procs = |mem| {
            vec![
                ep_proc(10, "ffmpeg", "/usr/bin/ffmpeg", 1, mem),
                ep_proc(11, "ffmpeg", "/usr/bin/ffmpeg", 2, mem),
            ]
        };
        let fresh = rig.step(5.0, procs(WARN_MEM));
        assert_eq!(fresh.len(), 2);
        assert!(rig.step(5.0, procs(WARN_MEM)).is_empty());
        assert_eq!(rig.a.active.len(), 2);
        // The detail sheet and the Problems view keep acting on the right PID.
        assert_eq!(rig.a.for_pid(10).count(), 1);
        assert_eq!(rig.a.for_pid(11).count(), 1);
        // Hysteresis applies per process: only instance 10 calms down.
        let calm_one = vec![
            ep_proc(10, "ffmpeg", "/usr/bin/ffmpeg", 1, CALM_MEM),
            ep_proc(11, "ffmpeg", "/usr/bin/ffmpeg", 2, WARN_MEM),
        ];
        assert!(rig.step(5.0, calm_one).is_empty());
        assert_eq!(rig.a.active.len(), 2);
        let held: Vec<Pid> = rig
            .a
            .active
            .iter()
            .filter(|a| rig.a.is_held(a))
            .map(|a| a.pid)
            .collect();
        assert_eq!(held, vec![10]);
    }

    #[test]
    fn reused_pid_with_another_start_time_is_another_episode() {
        let mut rig = Rig::new();
        assert_eq!(rig.step(5.0, encoder_at(WARN_MEM)).len(), 1);
        // The PID is reused by a new process which also hogs the memory.
        let reused = vec![ep_proc(7, "encoder", "/opt/encoder", 2, WARN_MEM)];
        let fresh = rig.step(5.0, reused);
        assert_eq!(fresh.len(), 1);
        assert_eq!(
            rig.a.active.len(),
            1,
            "the old process is gone for good: its held anomaly must not stay on the reused PID"
        );
        assert_eq!(rig.a.for_pid(7).count(), 1);
        assert!(!rig.a.is_held(&rig.a.active[0]));
    }

    #[test]
    fn held_anomaly_of_an_exited_process_survives_while_its_pid_is_free() {
        let mut rig = Rig::new();
        rig.step(5.0, encoder_at(WARN_MEM));
        rig.step(5.0, vec![]);
        assert_eq!(rig.a.for_pid(7).count(), 1, "not reused: still listed");
        // Another process takes the PID without any anomaly: the dead one's is dropped.
        rig.step(5.0, vec![ep_proc(7, "other", "/opt/other", 9, CALM_MEM)]);
        assert_eq!(rig.a.for_pid(7).count(), 0);
        assert!(rig.a.active.is_empty());
    }

    #[test]
    fn crash_loop_reports_the_latest_pid_while_since_is_the_episode_start() {
        // Pins the contract the Problems view relies on: the PID follows the program, `since`
        // stays the start of the episode, so a live process of the loop started after `since`.
        let mut rig = Rig::new();
        for i in 0..40 {
            rig.step(5.0, vec![short_lived("sleep", "/usr/bin/sleep", 100, i)]);
        }
        let loops = of_kind(&rig.a.active, AnomalyKind::CrashLoop);
        assert_eq!(loops.len(), 1);
        assert_eq!(loops[0].pid, 100 + 39);
        assert!(loops[0].since < rig.ts - 100.0);
    }

    #[test]
    fn crash_loop_counts_exits_whose_exe_could_not_be_read() {
        // Eight quick exits in 45 s, the executable readable every other time: one program.
        let mut rig = Rig::new();
        let mut fresh_loops = 0;
        for i in 0..9 {
            let mut p = short_lived("sleep", "/usr/bin/sleep", 100, i);
            if i % 2 == 1 {
                p.exe = None;
            }
            fresh_loops += of_kind(&rig.step(5.0, vec![p]), AnomalyKind::CrashLoop).len();
        }
        assert_eq!(fresh_loops, 1);
        assert_eq!(of_kind(&rig.a.active, AnomalyKind::CrashLoop).len(), 1);
    }

    #[test]
    fn crash_loop_with_no_readable_exe_at_all_is_one_episode() {
        let mut rig = Rig::new();
        let mut fresh_loops = 0;
        for i in 0..20 {
            let mut p = short_lived("sleep", "/usr/bin/sleep", 100, i);
            p.exe = None;
            fresh_loops += of_kind(&rig.step(5.0, vec![p]), AnomalyKind::CrashLoop).len();
        }
        assert_eq!(fresh_loops, 1);
        assert_eq!(of_kind(&rig.a.active, AnomalyKind::CrashLoop).len(), 1);
    }

    #[test]
    fn pid0_external_anomalies_of_two_binaries_are_two_episodes() {
        // Two different binaries called alike, both modified while not running: the watcher
        // only knows the file name, so they must not be told apart by it (R17).
        let mut rig = Rig::new();
        rig.step(5.0, vec![]);
        let modified = |msg: &str, since: f64| Anomaly {
            pid: 0,
            name: "tool".to_string(),
            kind: AnomalyKind::NewApplication,
            severity: Severity::Warning,
            message: msg.to_string(),
            since,
        };
        let first = rig
            .a
            .admit(&rig.h, &rig.cfg, vec![modified("/opt/a/tool", rig.ts)]);
        assert_eq!(first.len(), 1);
        rig.step(5.0, vec![]);
        let second = rig
            .a
            .admit(&rig.h, &rig.cfg, vec![modified("/opt/b/tool", rig.ts)]);
        assert_eq!(second.len(), 1, "the second binary is not the first one");
        assert_eq!(rig.a.active.len(), 2);
    }

    #[test]
    fn same_name_different_exe_are_different_episodes() {
        let mut rig = Rig::new();
        let mut fresh_loops = 0;
        for i in 0..30 {
            let procs = vec![
                short_lived("worker", "/opt/a/worker", 100, i),
                short_lived("worker", "/opt/b/worker", 500, i),
            ];
            fresh_loops += of_kind(&rig.step(5.0, procs), AnomalyKind::CrashLoop).len();
        }
        assert_eq!(fresh_loops, 2);
        let loops = of_kind(&rig.a.active, AnomalyKind::CrashLoop);
        assert_eq!(loops.len(), 2);
        // Each episode reports a PID of its own program.
        let mut pids: Vec<Pid> = loops.iter().map(|a| a.pid).collect();
        pids.sort_unstable();
        assert_eq!(pids, vec![100 + 29, 500 + 29]);
    }

    #[test]
    fn since_is_the_episode_start() {
        let mut rig = Rig::new();
        let mut first_since = None;
        for i in 0..40 {
            let procs = vec![short_lived("sleep", "/usr/bin/sleep", 100, i)];
            let fresh = rig.step(5.0, procs);
            if let Some(a) = of_kind(&fresh, AnomalyKind::CrashLoop).first() {
                first_since = Some(a.since);
            }
        }
        let start = first_since.expect("the crash loop was reported");
        let loops = of_kind(&rig.a.active, AnomalyKind::CrashLoop);
        assert_eq!(loops[0].since, start);
        // Same for a per-process kind, through an escalation and a calm spell.
        let mut rig = Rig::new();
        rig.step(5.0, encoder_at(WARN_MEM));
        let start = rig.a.active[0].since;
        rig.step(5.0, encoder_at(CRIT_MEM));
        rig.step(5.0, encoder_at(CALM_MEM));
        rig.step(5.0, encoder_at(WARN_MEM));
        assert_eq!(rig.a.active[0].since, start);
    }

    #[test]
    fn ignored_program_creates_no_episode() {
        let ignore = || {
            settings_with(vec![rule(
                ENCODER,
                IgnoreBinding::Publisher("Acme Corp".into()),
                None,
            )])
        };
        let procs = vec![ep_proc(7, "encoder", ENCODER, 1, WARN_MEM)];

        let (a, _) = analyzer_with(Some("Acme Corp"), None);
        let mut rig = Rig::with(a, ignore());
        assert!(rig.step(5.0, procs.clone()).is_empty());
        assert!(rig.a.active.is_empty());
        assert!(
            rig.a.episodes.is_empty(),
            "nothing is tracked for an ignored program"
        );

        // Ignoring a program that already has an episode ends it at once: it is not held.
        let (a, _) = analyzer_with(Some("Acme Corp"), None);
        let mut rig = Rig::with(a, Settings::default());
        assert_eq!(rig.step(5.0, procs.clone()).len(), 1);
        rig.cfg = ignore();
        assert!(rig.step(5.0, procs).is_empty());
        assert!(rig.a.active.is_empty(), "{:?}", rig.a.active);
        assert!(rig.a.episodes.is_empty());
    }

    #[test]
    fn episodes_are_bounded_at_4096() {
        let mut rig = Rig::new();
        let hogs = |n: u32| -> Vec<ProcInfo> {
            (0..n)
                .map(|i| ep_proc(100 + i, "hog", "/opt/hog", 1 + u64::from(i), WARN_MEM))
                .collect()
        };
        rig.step(5.0, hogs(5_000));
        assert!(rig.a.episodes.len() <= 4096, "{}", rig.a.episodes.len());
        rig.step(5.0, hogs(5_000));
        assert!(rig.a.episodes.len() <= 4096, "{}", rig.a.episodes.len());
        assert!(rig.a.active.len() <= 4096);
        // Held episodes are forgotten before live ones.
        rig.step(5.0, hogs(10));
        assert!(rig.a.episodes.len() <= 4096);
        // (The 4 990 processes that ended also make a crash loop of "hog": not counted here.)
        let live = rig
            .a
            .active
            .iter()
            .filter(|a| a.kind == AnomalyKind::MemoryHog && !rig.a.is_held(a))
            .count();
        assert_eq!(live, 10);
    }

    #[test]
    fn external_anomalies_follow_the_same_rule() {
        let mut rig = Rig::new();
        let procs = vec![ep_proc(7, "tool", "/opt/tool", 1, CALM_MEM)];
        rig.step(5.0, procs.clone());
        let new_app = |signature: Signature, since: f64| {
            Anomaly::new_application(7, "tool", &signature, since)
        };
        // First time: kept; the same episode a cycle later: not kept, not duplicated.
        let kept = rig
            .a
            .admit(&rig.h, &rig.cfg, vec![new_app(Signature::Unknown, rig.ts)]);
        assert_eq!(kept.len(), 1);
        rig.step(5.0, procs.clone());
        let again = vec![new_app(Signature::Unknown, rig.ts)];
        assert!(rig.a.admit(&rig.h, &rig.cfg, again).is_empty());
        assert_eq!(rig.a.active.len(), 1);
        assert_eq!(
            rig.a.active[0].since, kept[0].since,
            "since is the episode start"
        );
        // Escalation (Info -> Warning) is fresh again.
        let worse = vec![new_app(Signature::Unsigned, rig.ts)];
        let kept = rig.a.admit(&rig.h, &rig.cfg, worse);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].severity, Severity::Warning);
        assert_eq!(rig.a.active.len(), 1);
        // The process ends: the anomaly is held, not lost, then forgotten after the hold.
        rig.step(5.0, vec![]);
        assert_eq!(rig.a.active.len(), 1);
        assert!(rig.a.is_held(&rig.a.active[0]));
        rig.step(300.0, vec![]);
        assert!(rig.a.active.is_empty());
        assert!(rig.a.episodes.is_empty());
    }

    #[test]
    fn impersonation_is_never_absorbed_by_an_episode() {
        let mut rig = Rig::new();
        let procs = vec![ep_proc(7, "svchost.exe", "/tmp/svchost.exe", 1, CALM_MEM)];
        rig.step(5.0, procs.clone());
        for round in 0..3 {
            let found = vec![Anomaly::impersonation(
                7,
                "svchost.exe",
                "svchost.exe",
                rig.ts,
            )];
            let kept = rig.a.admit(&rig.h, &rig.cfg, found);
            assert_eq!(kept.len(), 1, "round {round}: every detection stays fresh");
            rig.step(5.0, procs.clone());
        }
        let imp = of_kind(&rig.a.active, AnomalyKind::Impersonation);
        assert_eq!(imp.len(), 3, "each one stays visible: {:?}", rig.a.active);
        // Two in one call, same process: both kept.
        let two = vec![
            Anomaly::impersonation(7, "svchost.exe", "svchost.exe", rig.ts),
            Anomaly::impersonation(7, "svchost.exe", "svchost.exe", rig.ts),
        ];
        assert_eq!(rig.a.admit(&rig.h, &rig.cfg, two).len(), 2);
    }
}
