//! Heuristic detection of problematic processes.
//!
//! Each rule is a pure function on a process's series, testable in isolation.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, OnceLock};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::config::{IgnoreBinding, IgnoreRule, Os, Settings, Thresholds};
use crate::history::{History, ProcSample, ProcSeries};
use crate::identity::{AppIdentity, BackgroundLookup, IdentityLookup, Signature};
use crate::insights::BaselineSet;
use crate::insights::triage;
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
    /// Whether the triage lowered this alert to information because its program is within its
    /// usual range (see [`triage::is_lowered`]: the pair kind and severity is the reason).
    pub fn is_lowered_by_triage(&self) -> bool {
        triage::is_lowered(self.kind, self.severity)
    }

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
    /// The new applications of one folder (compared as [`parent_dir`] does).
    Group { dir: String },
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
    /// The programs it stands for, when it is a burst of new applications.
    group: Option<Group>,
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

// ---------------------------------------------------------------------------------------------
// Crash loops: who restarts the program, and where it lives
// ---------------------------------------------------------------------------------------------

/// Most processes whose identity (executable, parent) the analyzer remembers between two cycles.
/// The cache only holds live processes, so this is a safety net against a process flood.
const MAX_PROC_CACHE: usize = 32_768;

/// A process that ends within this delay (s) of its start made a quick exit.
const QUICK_EXIT_SECS: f64 = 30.0;

/// What the analyzer remembers of a process at the previous cycle: an exit event carries only
/// the PID and the name, and the process is gone from the history by then.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ProcMeta {
    name: String,
    exe: Option<String>,
    ppid: Option<Pid>,
    /// Name of the parent when it was last seen.
    parent_name: Option<String>,
}

/// Quick exits of one program started by one kind of parent.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ExitKey {
    name: String,
    exe: Option<String>,
    /// Role of the parent, not its PID: a loop restarted by a fresh wrapper every attempt
    /// (`sh -c ...`) has a new parent PID each time and must still add up. `None` when the
    /// executable is unknown too: those exits may belong to any parent and are shared by the
    /// programs of that name.
    parent: Option<ParentKind>,
}

#[derive(Debug, Default)]
struct QuickExits {
    times: VecDeque<f64>,
}

/// Role of the process that starts a program, as far as crash loops are concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ParentKind {
    /// A command shell or a build tool: it runs the same command again and again on purpose.
    CommandRepeater,
    /// The service manager (PID 1, `systemd`, Windows services...): it restarts what crashes.
    ServiceManager,
    /// Anything else (a browser starting its helpers...).
    Ordinary,
    /// The parent is not known.
    Unknown,
}

/// Command shells and build tools (lower case, without `.exe`).
const COMMAND_REPEATERS: &[&str] = &[
    "sh",
    "bash",
    "dash",
    "zsh",
    "fish",
    "ash",
    "ksh",
    "csh",
    "tcsh",
    "nu",
    "pwsh",
    "powershell",
    "cmd",
    "make",
    "gmake",
    "nmake",
    "cmake",
    "ninja",
    "cargo",
    "msbuild",
    "gradle",
    "mvn",
    "bazel",
    "meson",
    "just",
];

/// Service managers (lower case, without `.exe`); PID 1 is one whatever its name.
const SERVICE_MANAGERS: &[&str] = &[
    "systemd",
    "init",
    "launchd",
    "upstart",
    "runit",
    "s6-svscan",
    "supervisord",
    "services",
    "svchost",
    "wininit",
];

fn parent_kind(pid: Option<Pid>, name: Option<&str>) -> ParentKind {
    if pid == Some(1) {
        return ParentKind::ServiceManager;
    }
    let Some(name) = name else {
        return ParentKind::Unknown;
    };
    let name = name.to_lowercase();
    let name = name.trim_start_matches('-');
    let name = name.strip_suffix(".exe").unwrap_or(name);
    if COMMAND_REPEATERS.contains(&name) {
        ParentKind::CommandRepeater
    } else if SERVICE_MANAGERS.contains(&name) {
        ParentKind::ServiceManager
    } else {
        ParentKind::Ordinary
    }
}

/// Folder names that mark a place anybody can write to or that is cleaned up (lower case).
const WRITABLE_FOLDERS: &[&str] = &[
    "tmp",
    "temp",
    "downloads",
    "téléchargements",
    "telechargements",
    ".cache",
    "appdata",
    "programdata",
    "$recycle.bin",
    ".trash",
];

/// Whether an executable lives in a temporary, download or otherwise user-writable folder, or
/// somewhere that cannot be told (a relative path): such a program is never excused (R17).
fn is_temporary_or_user_writable(os: Os, exe: &str) -> bool {
    let p = exe.to_lowercase().replace('\\', "/");
    let absolute = match os {
        Os::Linux => p.starts_with('/'),
        Os::Windows => p.starts_with("//") || p.as_bytes().get(1) == Some(&b':'),
    };
    if !absolute {
        return true;
    }
    let parts: Vec<&str> = p.split('/').filter(|c| !c.is_empty()).collect();
    let Some((_, dirs)) = parts.split_last() else {
        return true;
    };
    p.starts_with("/dev/shm/")
        || p.starts_with("/run/user/")
        || dirs.iter().any(|c| WRITABLE_FOLDERS.contains(c))
        || dirs.windows(2).any(|w| w == ["users", "public"])
}

/// Severity of a crash loop of the program at `exe` (`None` when unreadable) started by the
/// process `parent_pid` named `parent_name`.
///
/// A program that a command shell or a build tool starts again and again is a repeated command,
/// not a daemon that dies: Info (listed, never notified), but only when its executable is outside
/// the temporary and user-writable folders and can be read. Everything else (a service manager
/// restarting a daemon, an ordinary application starting its helpers, an unknown parent) keeps
/// Warning.
pub fn crash_loop_severity(
    os: Os,
    exe: Option<&str>,
    parent_pid: Option<Pid>,
    parent_name: Option<&str>,
) -> Severity {
    severity_for_parent(os, exe, parent_kind(parent_pid, parent_name))
}

fn severity_for_parent(os: Os, exe: Option<&str>, parent: ParentKind) -> Severity {
    match exe {
        Some(exe)
            if parent == ParentKind::CommandRepeater && !is_temporary_or_user_writable(os, exe) =>
        {
            Severity::Info
        }
        _ => Severity::Warning,
    }
}

/// The built-in list of short-lived system tools (`data/short_lived_tools.json`).
#[derive(Debug, Deserialize)]
struct ShortLivedFile {
    tools: Vec<ShortLivedTool>,
}

#[derive(Debug, Deserialize)]
struct ShortLivedTool {
    /// Names the entry in the file; the paths are what is compared (the tests read it).
    #[cfg_attr(not(test), allow(dead_code))]
    name: String,
    #[serde(default)]
    linux: Vec<String>,
    #[serde(default)]
    windows: Vec<String>,
}

fn short_lived_file() -> ShortLivedFile {
    serde_json::from_str(include_str!("../data/short_lived_tools.json"))
        .expect("data/short_lived_tools.json is valid (checked by the analyzer tests)")
}

/// A Windows path as it is compared: no case, one kind of separator.
fn windows_key(path: &str) -> String {
    path.to_lowercase().replace('/', "\\")
}

/// Whether the executable at `exe` is one of the short-lived system tools (`sleep`, `pgrep`...),
/// which are started again and again by scripts and never are a crash loop. The comparison is on
/// the **path**: a binary called `sleep` anywhere else is not excused (R17).
pub fn is_short_lived_tool(os: Os, exe: &str) -> bool {
    static PATHS: OnceLock<(HashSet<String>, HashSet<String>)> = OnceLock::new();
    let (linux, windows) = PATHS.get_or_init(|| {
        let file = short_lived_file();
        let linux = file.tools.iter().flat_map(|t| t.linux.clone()).collect();
        let windows = file
            .tools
            .iter()
            .flat_map(|t| &t.windows)
            .map(|p| windows_key(p))
            .collect();
        (linux, windows)
    });
    match os {
        Os::Linux => linux.contains(exe),
        Os::Windows => windows.contains(&windows_key(exe)),
    }
}

// ---------------------------------------------------------------------------------------------
// Bursts of new applications
// ---------------------------------------------------------------------------------------------

/// Programs of one folder that first appear within this delay of each other (s) are one episode.
const NEW_APP_GROUP_SECS: f64 = 600.0;

/// Paths a group lists in its message, the unsigned ones first. Unsigned programs are never cut
/// by this limit.
const GROUP_LISTED: usize = 20;

/// Members whose path a group keeps (the others are only counted).
const MAX_GROUP_MEMBERS: usize = 64;

#[derive(Debug, Clone)]
struct Member {
    /// Identity: the executable path as compared (lower case on Windows).
    id: String,
    path: String,
    severity: Severity,
    /// What the alert shows while this member is the one it stands for.
    pid: Pid,
    name: String,
    start_time: u64,
    message: String,
}

/// The new applications of one folder, seen within [`NEW_APP_GROUP_SECS`] of each other.
#[derive(Debug)]
struct Group {
    /// Folder, as displayed.
    dir: String,
    members: Vec<Member>,
    /// Programs seen, including those whose path is no longer kept.
    total: usize,
    worst: Severity,
    last_member: f64,
}

impl Group {
    fn new(dir: String, first: Member, now: f64) -> Self {
        let worst = first.severity;
        Self {
            dir,
            members: vec![first],
            total: 1,
            worst,
            last_member: now,
        }
    }

    /// Returns whether the member is remembered (a signed one may only be counted).
    fn add(&mut self, member: Member, now: f64) -> bool {
        self.last_member = now;
        self.worst = self.worst.max(member.severity);
        // The same program again (its content changed) is not a new program, but it is the
        // latest one: members stay in the order they were last seen.
        if let Some(at) = self.members.iter().position(|m| m.id == member.id) {
            self.members.remove(at);
        } else {
            self.total += 1;
            if self.members.len() >= MAX_GROUP_MEMBERS {
                // The newcomer takes the place of the oldest signed program. With none, an
                // unsigned newcomer takes the oldest slot; a signed one is only counted: an
                // unsigned program is never pushed out by a signed one.
                match self
                    .members
                    .iter()
                    .position(|m| m.severity < Severity::Warning)
                {
                    Some(at) => {
                        self.members.remove(at);
                    }
                    None if member.severity >= Severity::Warning => {
                        self.members.remove(0);
                    }
                    None => return false,
                }
            }
        }
        self.members.push(member);
        true
    }

    /// Takes out the members `ignored` covers. Returns whether the group goes on: while programs
    /// are still counted, it does. After a removal `e` shows what remains: the latest member's
    /// process, the worst severity (also the new peak, so that a more serious program is new
    /// again) and a message counting only them. Nothing changes when no member is removed.
    fn forget(&mut self, e: &mut Episode, mut ignored: impl FnMut(&str) -> bool) -> bool {
        let before = self.members.len();
        self.members.retain(|m| !ignored(&m.path));
        let removed = before - self.members.len();
        if removed == 0 {
            return true;
        }
        self.total = self.total.saturating_sub(removed);
        if let Some(last) = self.members.last() {
            self.worst = self
                .members
                .iter()
                .map(|m| m.severity)
                .max()
                .unwrap_or(last.severity);
            e.peak = self.worst;
            e.exe = Some(last.path.clone());
            e.start_time = last.start_time;
            e.anomaly.pid = last.pid;
            e.anomaly.name = last.name.clone();
        } else {
            // Only counted programs are left: the alert stands for none that is known, so it
            // carries the identity of none (least of all an ignored one). Their severity may be
            // a warning, so the group stays rather than hide an unsigned program.
            e.exe = None;
            e.start_time = 0;
            e.anomaly.pid = 0;
            e.anomaly.name.clone_from(&self.dir);
        }
        e.anomaly.severity = self.worst;
        e.anomaly.message = match self.members.last() {
            Some(last) if self.total <= 1 => last.message.clone(),
            _ => self.message(),
        };
        self.total > 0
    }

    /// The anomaly message: a header, then one path per line, the unsigned programs first, and
    /// the number of those that are not listed.
    fn message(&self) -> String {
        let clean = |s: &str| -> String {
            s.chars()
                .map(|c| if c.is_control() { '?' } else { c })
                .collect()
        };
        let (unsigned, signed): (Vec<&Member>, Vec<&Member>) = self
            .members
            .iter()
            .partition(|m| m.severity >= Severity::Warning);
        let room = GROUP_LISTED.saturating_sub(unsigned.len());
        let listed: Vec<&Member> = unsigned
            .into_iter()
            .chain(signed.into_iter().take(room))
            .collect();
        let mut msg = format!("{} new programs in {}", self.total, clean(&self.dir));
        for m in &listed {
            msg.push('\n');
            msg.push_str(&clean(&m.path));
        }
        let rest = self.total.saturating_sub(listed.len());
        if rest > 0 {
            msg.push_str(&format!("\n(and {rest} more)"));
        }
        msg
    }
}

/// Whether an alert message is the one of a group of new programs ("12 new programs in …").
fn is_group_message(message: &str) -> bool {
    let first = message.lines().next().unwrap_or_default();
    first
        .split_once(" new programs in ")
        .is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// The folder of an executable: as displayed, and as compared (lower case on Windows, slashes
/// unified). `None` when the path has no folder.
fn parent_dir(os: Os, exe: &str) -> Option<(String, String)> {
    let cut = match os {
        Os::Linux => exe.rfind('/')?,
        Os::Windows => exe.rfind(['/', '\\'])?,
    };
    if cut == 0 {
        return None;
    }
    let dir = &exe[..cut];
    let key = match os {
        Os::Windows => windows_key(dir),
        Os::Linux => dir.to_string(),
    };
    Some((dir.to_string(), key))
}

// ---------------------------------------------------------------------------------------------
// Programs of several processes
// ---------------------------------------------------------------------------------------------

/// The live programs that run as two or more processes, by (name, executable path as compared).
/// A process whose executable is unknown belongs to no program: it is judged alone (R17).
fn pooled_programs(h: &History, os: Os) -> HashMap<(String, String), Vec<&ProcSeries>> {
    let mut pools: HashMap<(String, String), Vec<&ProcSeries>> = HashMap::new();
    for s in h.procs.values() {
        if let Some(exe) = program_exe(os, s.exe.as_deref()) {
            pools.entry((s.name.clone(), exe)).or_default().push(s);
        }
    }
    pools.retain(|_, members| members.len() >= 2);
    pools
}

/// The processes of a program as one series whose memory is their sum, over the time every one of
/// them has been sampled (a worker that starts is a real growth, but the older samples, taken
/// without it, must not make it look like a ramp). `None` when there is not a single such
/// sample. The series carries the oldest process's identity.
fn pool_series(members: &[&ProcSeries], t: &Thresholds) -> Option<ProcSeries> {
    let leader = members.iter().min_by_key(|s| (s.start_time, s.pid))?;
    let newest = members
        .iter()
        .filter_map(|s| s.samples.back().map(|x| x.ts))
        .fold(f64::MIN, f64::max);
    // Timestamps are positive, so their bit patterns sort like the numbers.
    let mut by_time: BTreeMap<u64, (f64, u64, usize)> = BTreeMap::new();
    for s in members {
        for x in s
            .samples
            .iter()
            .filter(|x| x.ts >= newest - t.leak_window_secs - 1.0)
        {
            let slot = by_time.entry(x.ts.to_bits()).or_insert((x.ts, 0, 0));
            slot.1 += x.mem;
            slot.2 += 1;
        }
    }
    let samples: VecDeque<ProcSample> = by_time
        .into_values()
        .filter(|(_, _, count)| *count == members.len())
        .map(|(ts, mem, _)| ProcSample {
            ts,
            cpu: 0.0,
            mem,
            read_bps: 0.0,
            write_bps: 0.0,
            state: ProcState::Running,
            children: 0,
        })
        .collect();
    let first = samples.front()?.ts;
    Some(ProcSeries {
        pid: leader.pid,
        name: leader.name.clone(),
        exe: leader.exe.clone(),
        ppid: leader.ppid,
        parent: leader.parent.clone(),
        start_time: leader.start_time,
        first_seen: first,
        last_seen: samples.back()?.ts,
        samples,
        alive: true,
    })
}

/// Stateful analyzer: follows anomaly **episodes** (see [`EPISODE_HOLD_SECS`]) and the history of
/// quick terminations (crash loops).
pub struct Analyzer {
    episodes: HashMap<EpisodeKey, Episode>,
    /// Quick exits by program (name, executable path) and parent.
    short_exits: HashMap<ExitKey, QuickExits>,
    /// What the live processes were at the previous cycle (see [`ProcMeta`]); bounded by
    /// [`MAX_PROC_CACHE`].
    proc_cache: HashMap<Pid, ProcMeta>,
    /// Episodes listed in `active` but not detected this cycle: (pid, kind, since bits).
    held: HashSet<(Pid, AnomalyKind, u64)>,
    next_unique: u64,
    pub active: Vec<Anomaly>,
    identity: Box<dyn IdentityLookup>,
    os: Os,
    /// What is usual for each program; empty until the local analysis has computed it.
    usual: Arc<BaselineSet>,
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
            proc_cache: HashMap::new(),
            held: HashSet::new(),
            next_unique: 0,
            active: Vec::new(),
            identity: Box::new(BackgroundLookup::new()),
            os: Os::current(),
            usual: Arc::new(BaselineSet::default()),
        }
    }

    /// Answers the publisher / hash questions of the ignore rules with `identity`.
    pub fn with_identity(mut self, identity: Box<dyn IdentityLookup>) -> Self {
        self.identity = identity;
        self
    }

    /// Gives the analyzer the usual ranges of the programs. The collector and the interface each
    /// have an analyzer and hand both the same set.
    pub fn with_usual(mut self, usual: Arc<BaselineSet>) -> Self {
        self.usual = usual;
        self
    }

    /// The usual ranges the analyzer was given.
    pub fn usual(&self) -> &Arc<BaselineSet> {
        &self.usual
    }

    /// Replaces the usual ranges (a new set was built).
    pub fn set_usual(&mut self, usual: Arc<BaselineSet>) {
        self.usual = usual;
    }

    /// Lowers to information the warnings of a leak or a sustained processor use whose program
    /// stays within its usual range (see [`triage::within_usual`]). The program is judged as a
    /// whole: the memory and the processor of all its live instances now. The message is kept,
    /// and the alert stays listed: only its severity changes.
    fn lower_within_usual(&self, h: &History, found: &mut [Detection]) {
        let judged = |d: &Detection| triage::can_lower(d.kind, d.severity);
        let names: HashSet<String> = found
            .iter()
            .filter(|d| judged(d) && self.usual.get(&d.name).is_some())
            .map(|d| d.name.clone())
            .collect();
        if names.is_empty() {
            return;
        }
        let mut now: HashMap<&str, (f32, u64)> = HashMap::new();
        for s in h.procs.values().filter(|s| s.alive) {
            let Some(last) = s.samples.back() else {
                continue;
            };
            let Some(name) = names.get(s.name.as_str()) else {
                continue;
            };
            let recent: Vec<f32> = s.samples.iter().rev().take(10).map(|x| x.cpu).collect();
            let cpu = recent.iter().sum::<f32>() / recent.len().max(1) as f32;
            let total = now.entry(name).or_default();
            total.0 += cpu;
            total.1 += last.mem;
        }
        for d in found.iter_mut().filter(|d| judged(d)) {
            if let (Some(range), Some(&(cpu, mem))) =
                (self.usual.get(&d.name), now.get(d.name.as_str()))
                && triage::within_usual(d.kind, range, cpu, mem)
            {
                d.severity = Severity::Info;
            }
        }
    }

    /// Whether an ignore rule of `rules` covers this anomaly of the program `pid`.
    fn is_ignored(&self, h: &History, pid: Pid, kind: AnomalyKind, rules: &[IgnoreRule]) -> bool {
        let exe = h.procs.get(&pid).and_then(|s| s.exe.as_deref());
        ignored_by(&*self.identity, self.os, exe, kind, rules)
    }

    /// Drops the episodes `ignored` covers, and from a group only the covered members.
    fn prune(
        episodes: &mut HashMap<EpisodeKey, Episode>,
        mut ignored: impl FnMut(Option<&str>, AnomalyKind) -> bool,
    ) {
        episodes.retain(|_, e| {
            let Some(mut g) = e.group.take() else {
                return !ignored(e.exe.as_deref(), e.anomaly.kind);
            };
            let kind = e.anomaly.kind;
            let left = g.forget(e, |path| ignored(Some(path), kind));
            e.group = Some(g);
            left
        });
    }

    /// Hides at once what a new ignore rule covers, without waiting for the next cycle (which
    /// drops it for good). The rule is matched on the path alone, the path of an alert being
    /// that of its process in `h`. The alerts of `active` are filtered in place, never rebuilt
    /// from the episodes: with a collector there are none. A grouped alert, whose members are
    /// not known here, stays as it is unless an episode of this analyzer recomputed it; a
    /// lone program is dropped.
    pub fn hide_program(&mut self, h: &History, rule: &IgnoreRule) {
        let os = self.os;
        // The groups as the alerts show them, to find them again once recomputed.
        let groups: Vec<(EpisodeKey, Pid, AnomalyKind, f64)> = self
            .episodes
            .iter()
            .filter(|(_, e)| e.group.is_some())
            .map(|(k, e)| (k.clone(), e.anomaly.pid, e.anomaly.kind, e.since))
            .collect();
        Self::prune(&mut self.episodes, |exe, kind| {
            exe.is_some_and(|p| rule.path_matches(p, os)) && rule.covers(kind)
        });
        let episodes = &self.episodes;
        self.active.retain_mut(|a| {
            let group = groups
                .iter()
                .find(|(_, pid, kind, since)| *pid == a.pid && *kind == a.kind && *since == a.since)
                .and_then(|(key, ..)| episodes.get(key));
            if let Some(e) = group {
                *a = e.anomaly.clone();
                return true;
            }
            let exe = h.procs.get(&a.pid).and_then(|s| s.exe.as_deref());
            let covered = exe.is_some_and(|p| rule.path_matches(p, os)) && rule.covers(a.kind);
            !covered || is_group_message(&a.message)
        });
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

        // A program of several processes (a database and its workers) leaks as a whole: its
        // memory is judged once, summed, and not process by process.
        let pools = pooled_programs(h, self.os);
        let pooled: HashSet<Pid> = pools.values().flatten().map(|s| s.pid).collect();
        for ((name, exe), members) in &pools {
            let Some(total) = pool_series(members, t) else {
                continue;
            };
            if let Some((severity, message)) = check_memory_leak(&total, t) {
                found.push(Detection {
                    key: EpisodeKey::Program {
                        name: name.clone(),
                        exe: Some(exe.clone()),
                        kind: AnomalyKind::MemoryLeak,
                    },
                    pid: total.pid,
                    name: name.clone(),
                    kind: AnomalyKind::MemoryLeak,
                    severity,
                    message: format!("{message}, {} processes together", members.len()),
                    exe: total.exe.clone(),
                    start_time: total.start_time,
                    since: now,
                });
            }
        }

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
            if !pooled.contains(&s.pid) {
                add(AnomalyKind::MemoryLeak, check_memory_leak(s, t));
            }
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

        // Crash loops: repeated quick terminations of the same program (executable path) started
        // by the same parent.
        for e in events
            .iter()
            .filter(|e| e.kind == ProcEventKind::Exited && e.lifetime < QUICK_EXIT_SECS)
        {
            let meta = self.proc_cache.get(&e.pid).filter(|m| m.name == e.name);
            let exe = meta.and_then(|m| program_exe(self.os, m.exe.as_deref()));
            // Without a readable executable the parent does not tell the program apart either.
            let parent = match (&exe, meta) {
                (Some(_), Some(m)) => Some(parent_kind(m.ppid, m.parent_name.as_deref())),
                (Some(_), None) => Some(ParentKind::Unknown),
                _ => None,
            };
            let quick = self
                .short_exits
                .entry(ExitKey {
                    name: e.name.clone(),
                    exe,
                    parent,
                })
                .or_default();
            quick.times.push_back(e.ts);
        }
        let cutoff = now - t.crash_loop_window_secs;
        self.short_exits.retain(|_, q| {
            while q.times.front().is_some_and(|ts| *ts < cutoff) {
                q.times.pop_front();
            }
            !q.times.is_empty()
        });
        // The worst reading of each program: (severity, number of exits).
        let mut loops: HashMap<(String, Option<String>), (Severity, usize)> = HashMap::new();
        for (key, q) in &self.short_exits {
            // Exits whose executable could not be read (zombie, gone during the enumeration)
            // may belong to any program of that name: they count for the ones whose path is
            // known, and for a program of its own only when no path is known at all.
            let unknown = match &key.exe {
                Some(_) => self
                    .short_exits
                    .get(&ExitKey {
                        name: key.name.clone(),
                        exe: None,
                        parent: None,
                    })
                    .map_or(0, |u| u.times.len()),
                None if self
                    .short_exits
                    .keys()
                    .any(|k| k.name == key.name && k.exe.is_some()) =>
                {
                    continue;
                }
                None => 0,
            };
            let exits = q.times.len() + unknown;
            if exits < t.crash_loop_count {
                continue;
            }
            // A system tool that scripts start all the time is never a crash loop (by path).
            if key
                .exe
                .as_deref()
                .is_some_and(|exe| is_short_lived_tool(self.os, exe))
            {
                continue;
            }
            let severity = severity_for_parent(
                self.os,
                key.exe.as_deref(),
                key.parent.unwrap_or(ParentKind::Unknown),
            );
            let worst = loops
                .entry((key.name.clone(), key.exe.clone()))
                .or_insert((severity, exits));
            *worst = (*worst).max((severity, exits));
        }
        for ((name, exe), (severity, exits)) in loops {
            // The program's most recent process, if any (otherwise 0).
            let latest = h
                .procs
                .values()
                .filter(|s| {
                    s.name == name
                        && (exe.is_none() || program_exe(self.os, s.exe.as_deref()) == exe)
                })
                .max_by_key(|s| (s.start_time, s.pid));
            let origin = if severity == Severity::Info {
                ", started again and again by a shell or a build tool"
            } else {
                ""
            };
            found.push(Detection {
                key: EpisodeKey::Program {
                    name: name.clone(),
                    exe: exe.clone(),
                    kind: AnomalyKind::CrashLoop,
                },
                pid: latest.map_or(0, |s| s.pid),
                name,
                kind: AnomalyKind::CrashLoop,
                severity,
                message: format!(
                    "{exits} quick exits (< {QUICK_EXIT_SECS:.0} s) in {:.0} s{origin}",
                    t.crash_loop_window_secs
                ),
                exe: exe.or_else(|| latest.and_then(|s| s.exe.clone())),
                start_time: latest.map_or(0, |s| s.start_time),
                since: now,
            });
        }

        // Programs the user chose to ignore are neither reported nor logged, nor held.
        if !cfg.ignore.is_empty() {
            let (identity, os) = (&*self.identity, self.os);
            found.retain(|d| !ignored_by(identity, os, d.exe.as_deref(), d.kind, &cfg.ignore));
            Self::prune(&mut self.episodes, |exe, kind| {
                ignored_by(identity, os, exe, kind, &cfg.ignore)
            });
        }

        if cfg.insights.enabled && cfg.insights.triage {
            self.lower_within_usual(h, &mut found);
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
        self.remember_procs(h);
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
            // The new applications of one folder are one episode (never an impersonation).
            if a.kind == AnomalyKind::NewApplication
                && a.pid != 0
                && let Some(exe) = series.and_then(|s| s.exe.as_deref())
                && let Some((dir, dir_key)) = parent_dir(self.os, exe)
            {
                let member = Member {
                    id: program_exe(self.os, Some(exe)).unwrap_or_default(),
                    path: exe.to_string(),
                    severity: a.severity,
                    pid: a.pid,
                    name: a.name.clone(),
                    start_time,
                    message: a.message.clone(),
                };
                kept.extend(self.record_group(now, a, start_time, (dir, dir_key), member));
                continue;
            }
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

    /// Adds a new application to the episode of its folder: the first one starts it, the next
    /// ones seen within [`NEW_APP_GROUP_SECS`] join it, and it is new again only when the worst
    /// severity of the group rises. A group whose last program is older than that is left as it
    /// is (still listed, still alive while its program lives) and a new one starts.
    fn record_group(
        &mut self,
        now: f64,
        a: Anomaly,
        start_time: u64,
        (dir, dir_key): (String, String),
        member: Member,
    ) -> Option<Anomaly> {
        let key = EpisodeKey::Group { dir: dir_key };
        let stale = self
            .episodes
            .get(&key)
            .and_then(|e| e.group.as_ref())
            .is_some_and(|g| now - g.last_member >= NEW_APP_GROUP_SECS);
        if stale && let Some(old) = self.episodes.remove(&key) {
            self.next_unique += 1;
            self.episodes
                .insert(EpisodeKey::Unique(self.next_unique), old);
        }
        let exe = Some(member.path.clone());
        if let Some(e) = self.episodes.get_mut(&key)
            && let Some(g) = e.group.as_mut()
        {
            let shown = g.add(member, now);
            e.last_detected = now;
            let escalated = g.worst > e.peak;
            e.peak = e.peak.max(g.worst);
            // A program that is only counted does not become the one the alert stands for.
            let (pid, name) = if shown {
                e.exe = exe;
                e.start_time = start_time;
                (a.pid, a.name)
            } else {
                (e.anomaly.pid, std::mem::take(&mut e.anomaly.name))
            };
            let message = if g.total > 1 { g.message() } else { a.message };
            e.anomaly = Anomaly {
                pid,
                name,
                kind: a.kind,
                severity: g.worst,
                message,
                since: e.since,
            };
            return escalated.then(|| e.anomaly.clone());
        }
        let episode = Episode {
            since: a.since,
            last_detected: now,
            peak: a.severity,
            exe,
            start_time,
            external: true,
            group: Some(Group::new(dir, member, now)),
            anomaly: a,
        };
        let fresh = episode.anomaly.clone();
        self.episodes.insert(key, episode);
        Some(fresh)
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
            group: None,
            anomaly: anomaly(d.since, d),
        };
        let fresh = episode.anomaly.clone();
        self.episodes.insert(key, episode);
        Some(fresh)
    }

    /// Forgets what the previous cycle knew of processes that are gone and learns the new ones
    /// (executable, parent), within [`MAX_PROC_CACHE`].
    fn remember_procs(&mut self, h: &History) {
        self.proc_cache.retain(|pid, _| h.procs.contains_key(pid));
        for s in h.procs.values() {
            let previous = self.proc_cache.get(&s.pid);
            // The parent may be gone by now: its name is then the one last seen.
            let parent_name = s
                .ppid
                .and_then(|pp| h.procs.get(&pp))
                .map(|p| p.name.clone())
                .or_else(|| {
                    previous
                        .filter(|m| m.ppid == s.ppid)
                        .and_then(|m| m.parent_name.clone())
                });
            let meta = ProcMeta {
                name: s.name.clone(),
                exe: s.exe.clone(),
                ppid: s.ppid,
                parent_name,
            };
            if previous.is_some_and(|m| *m == meta) {
                continue;
            }
            if previous.is_none() && self.proc_cache.len() >= MAX_PROC_CACHE {
                continue;
            }
            self.proc_cache.insert(s.pid, meta);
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
            // A burst of new applications stays open for as long as a program can still join it.
            let hold = if e.group.is_some() {
                NEW_APP_GROUP_SECS.max(EPISODE_HOLD_SECS)
            } else {
                EPISODE_HOLD_SECS
            };
            now - e.last_detected < hold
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
        // Pid 0 is no process: an alert that stands for no known program carries it.
        self.active.iter().filter(move |a| pid != 0 && a.pid == pid)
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
            ppid: None,
            parent: String::new(),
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
            gpu: None,
        });
        let events: Vec<_> = (0..5)
            .map(|i| ProcEvent {
                ts: 90.0 + i as f64,
                pid: 1000 + i,
                name: "crashy".into(),
                kind: ProcEventKind::Exited,
                lifetime: 2.0,
                cmd: String::new(),
                parent: String::new(),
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
            gpu: None,
        });
        let events: Vec<_> = (0..5)
            .map(|i| ProcEvent {
                ts: 90.0 + i as f64,
                pid: 1000 + i,
                name: "crashy".into(),
                kind: ProcEventKind::Exited,
                lifetime: 2.0,
                cmd: String::new(),
                parent: String::new(),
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
                extras: Default::default(),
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
                extras: Default::default(),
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
            let procs = vec![short_lived("flaky", "/opt/flaky/bin/flaky", 100, i)];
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
            rig.step(
                5.0,
                vec![short_lived("flaky", "/opt/flaky/bin/flaky", 100, i)],
            );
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
            let mut p = short_lived("flaky", "/opt/flaky/bin/flaky", 100, i);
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
            let mut p = short_lived("flaky", "/opt/flaky/bin/flaky", 100, i);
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
            let procs = vec![short_lived("flaky", "/opt/flaky/bin/flaky", 100, i)];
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
        rig.step(NEW_APP_GROUP_SECS, vec![]);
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

    // ---- Rule precision (N3) ----

    const SHELL_PID: Pid = 500;

    fn shell() -> ProcInfo {
        ep_proc(SHELL_PID, "bash", "/usr/bin/bash", 1, CALM_MEM)
    }

    fn systemd() -> ProcInfo {
        let mut p = ep_proc(1, "systemd", "/usr/lib/systemd/systemd", 1, CALM_MEM);
        p.ppid = Some(0);
        p
    }

    fn child_of(parent: &ProcInfo, pid: Pid, name: &str, exe: &str, start_time: u64) -> ProcInfo {
        let mut p = ep_proc(pid, name, exe, start_time, CALM_MEM);
        p.ppid = Some(parent.pid);
        p
    }

    /// A command that `parent` starts again every cycle (a new PID each time) for `cycles`
    /// cycles. Returns the crash loops that were new.
    fn command_loop(
        rig: &mut Rig,
        parent: &ProcInfo,
        name: &str,
        exe: &str,
        cycles: u32,
    ) -> Vec<Anomaly> {
        let mut fresh = Vec::new();
        for i in 0..cycles {
            let procs = vec![
                parent.clone(),
                child_of(parent, 1000 + i, name, exe, 10_000 + u64::from(i)),
            ];
            let new = rig.step(5.0, procs);
            fresh.extend(of_kind(&new, AnomalyKind::CrashLoop).into_iter().cloned());
        }
        fresh
    }

    #[test]
    fn shell_loop_of_short_lived_tool_is_not_a_crash_loop() {
        for (name, exe) in [
            ("sleep", "/usr/bin/sleep"),
            ("pgrep", "/usr/bin/pgrep"),
            ("true", "/bin/true"),
        ] {
            let mut rig = Rig::new();
            let fresh = command_loop(&mut rig, &shell(), name, exe, 40);
            assert!(fresh.is_empty(), "{name}: {fresh:?}");
            assert!(
                of_kind(&rig.a.active, AnomalyKind::CrashLoop).is_empty(),
                "{name}: {:?}",
                rig.a.active
            );
        }
        // Whoever starts them: a known short-lived tool is never a crash loop.
        let mut rig = Rig::new();
        let fresh = command_loop(&mut rig, &systemd(), "sleep", "/usr/bin/sleep", 40);
        assert!(fresh.is_empty(), "{fresh:?}");
    }

    #[test]
    fn crash_loop_under_shell_parent_is_info_not_warning() {
        let mut rig = Rig::new();
        let fresh = command_loop(&mut rig, &shell(), "mytool", "/opt/mytool/bin/mytool", 40);
        assert_eq!(fresh.len(), 1, "{fresh:?}");
        assert_eq!(fresh[0].severity, Severity::Info);
        let loops = of_kind(&rig.a.active, AnomalyKind::CrashLoop);
        assert_eq!(loops.len(), 1, "still visible");
        assert_eq!(loops[0].severity, Severity::Info);
        // A build tool is a command repeater too.
        let cargo = ep_proc(600, "cargo", "/usr/bin/cargo", 1, CALM_MEM);
        let mut rig = Rig::new();
        let fresh = command_loop(&mut rig, &cargo, "rustc", "/opt/rust/bin/rustc", 40);
        assert_eq!(fresh.len(), 1, "{fresh:?}");
        assert_eq!(fresh[0].severity, Severity::Info);
    }

    #[test]
    fn crash_loop_of_tmp_binary_under_shell_stays_warning() {
        for exe in [
            "/tmp/build/mytool",
            "/var/tmp/mytool",
            "/dev/shm/mytool",
            "/home/user/Downloads/mytool",
            // A name in the list of known tools does not excuse another binary (R17).
            "/tmp/sleep",
        ] {
            let name = exe.rsplit('/').next().unwrap();
            let mut rig = Rig::new();
            let fresh = command_loop(&mut rig, &shell(), name, exe, 40);
            assert_eq!(fresh.len(), 1, "{exe}: {fresh:?}");
            assert_eq!(fresh[0].severity, Severity::Warning, "{exe}");
        }
        // Same on Windows: temporary and download folders, any case.
        for exe in [
            r"C:\Users\me\AppData\Local\Temp\a.exe",
            r"c:\users\me\downloads\a.exe",
        ] {
            assert_eq!(
                crash_loop_severity(Os::Windows, Some(exe), Some(700), Some("cmd.exe")),
                Severity::Warning,
                "{exe}"
            );
        }
        assert_eq!(
            crash_loop_severity(
                Os::Windows,
                Some(r"C:\Program Files\App\a.exe"),
                Some(700),
                Some("cmd.exe")
            ),
            Severity::Info
        );
        // An executable that cannot be read cannot be shown to be outside those folders.
        assert_eq!(
            crash_loop_severity(Os::Linux, None, Some(500), Some("bash")),
            Severity::Warning
        );
    }

    #[test]
    fn service_manager_restart_loop_is_a_crash_loop() {
        let mut rig = Rig::new();
        let fresh = command_loop(&mut rig, &systemd(), "mydaemon", "/opt/my/bin/mydaemon", 40);
        assert_eq!(fresh.len(), 1, "{fresh:?}");
        assert_eq!(fresh[0].severity, Severity::Warning);
        // PID 1 is the service manager whatever its name; so are the Windows ones.
        assert_eq!(
            crash_loop_severity(Os::Linux, Some("/opt/a"), Some(1), Some("bash")),
            Severity::Warning
        );
        for name in ["services.exe", "svchost.exe", "launchd"] {
            assert_eq!(
                crash_loop_severity(Os::Windows, Some(r"C:\Apps\a.exe"), Some(700), Some(name)),
                Severity::Warning,
                "{name}"
            );
        }
    }

    #[test]
    fn unknown_parent_stays_warning() {
        // No parent at all, and a parent that is not in the history.
        for ppid in [None, Some(9_999)] {
            let mut rig = Rig::new();
            let mut fresh = 0;
            for i in 0..40 {
                let mut p = short_lived("mydaemon", "/opt/my/bin/mydaemon", 100, i);
                p.ppid = ppid;
                fresh += of_kind(&rig.step(5.0, vec![p]), AnomalyKind::CrashLoop).len();
            }
            assert_eq!(fresh, 1, "{ppid:?}");
            let loops = of_kind(&rig.a.active, AnomalyKind::CrashLoop);
            assert_eq!(loops.len(), 1);
            assert_eq!(loops[0].severity, Severity::Warning, "{ppid:?}");
        }
    }

    #[test]
    fn browser_helper_parent_stays_warning() {
        let browser = ep_proc(900, "firefox", "/usr/lib/firefox/firefox", 1, CALM_MEM);
        let mut rig = Rig::new();
        let fresh = command_loop(
            &mut rig,
            &browser,
            "Web Content",
            "/usr/lib/firefox/firefox",
            40,
        );
        assert_eq!(fresh.len(), 1, "{fresh:?}");
        assert_eq!(fresh[0].severity, Severity::Warning);
    }

    #[test]
    fn true_crash_loop_detected_once_within_window() {
        // A daemon that a service manager restarts every 7 s, sampled every second.
        let mut rig = Rig::new();
        let start = rig.ts;
        let mut fresh = Vec::new();
        let mut first_seen_at = None;
        for i in 0..150u32 {
            let k = i / 7;
            let procs = vec![
                systemd(),
                child_of(
                    &systemd(),
                    2_000 + k,
                    "mydaemon",
                    "/opt/my/bin/mydaemon",
                    20_000 + u64::from(k),
                ),
            ];
            let new = rig.step(1.0, procs);
            for a in of_kind(&new, AnomalyKind::CrashLoop) {
                first_seen_at.get_or_insert(rig.ts - start);
                fresh.push(a.clone());
            }
        }
        assert_eq!(fresh.len(), 1, "{fresh:?}");
        assert_eq!(fresh[0].severity, Severity::Warning);
        let at = first_seen_at.unwrap();
        assert!(at <= 120.0, "reported after {at:.0} s");
    }

    /// A command restarted by a **fresh wrapper each attempt** (`sh -c ...`): every attempt has
    /// its own parent PID, which must not hide the loop.
    fn wrapped_loop(
        rig: &mut Rig,
        wrapper: (&str, &str),
        name: &str,
        exe: &str,
        cycles: u32,
    ) -> Vec<Anomaly> {
        let mut fresh = Vec::new();
        for i in 0..cycles {
            let mut wrap = ep_proc(
                3_000 + i,
                wrapper.0,
                wrapper.1,
                30_000 + u64::from(i),
                CALM_MEM,
            );
            wrap.ppid = Some(SHELL_PID);
            let procs = vec![
                shell(),
                wrap.clone(),
                child_of(&wrap, 1_000 + i, name, exe, 10_000 + u64::from(i)),
            ];
            let new = rig.step(5.0, procs);
            // The wrappers are quick exits too: only the command itself is looked at here.
            fresh.extend(
                of_kind(&new, AnomalyKind::CrashLoop)
                    .into_iter()
                    .filter(|a| a.name == name)
                    .cloned(),
            );
        }
        fresh
    }

    #[test]
    fn crash_loop_is_detected_when_every_attempt_has_a_fresh_parent() {
        // A program outside the temporary folders under a new `sh -c` each time: Info, but seen.
        let mut rig = Rig::new();
        let fresh = wrapped_loop(
            &mut rig,
            ("sh", "/usr/bin/sh"),
            "mytool",
            "/opt/mytool/bin/mytool",
            40,
        );
        assert_eq!(fresh.len(), 1, "{fresh:?}");
        assert_eq!(fresh[0].severity, Severity::Info);
        let seen = of_kind(&rig.a.active, AnomalyKind::CrashLoop);
        assert_eq!(seen.iter().filter(|a| a.name == "mytool").count(), 1);
        // A temporary binary under the same wrappers keeps the Warning (the former behaviour).
        let mut rig = Rig::new();
        let fresh = wrapped_loop(&mut rig, ("sh", "/usr/bin/sh"), "mytool", "/tmp/mytool", 40);
        assert_eq!(fresh.len(), 1, "{fresh:?}");
        assert_eq!(fresh[0].severity, Severity::Warning);
        // A wrapper that is not a shell (an ordinary application) is Warning too.
        let mut rig = Rig::new();
        let fresh = wrapped_loop(
            &mut rig,
            ("launcher", "/opt/launcher/launcher"),
            "mytool",
            "/opt/mytool/bin/mytool",
            40,
        );
        assert_eq!(fresh.len(), 1, "{fresh:?}");
        assert_eq!(fresh[0].severity, Severity::Warning);
    }

    #[test]
    fn parent_cache_is_bounded_and_refreshed() {
        let mut rig = Rig::new();
        let procs = |n: u32| -> Vec<ProcInfo> {
            std::iter::once(shell())
                .chain(
                    (0..n).map(|i| child_of(&shell(), 1_000 + i, "w", "/opt/w", 10 + u64::from(i))),
                )
                .collect()
        };
        rig.step(5.0, procs(200));
        assert_eq!(rig.a.proc_cache.len(), 201);
        // The processes that ended leave the cache.
        rig.step(5.0, procs(3));
        assert_eq!(rig.a.proc_cache.len(), 4);
        let meta = &rig.a.proc_cache[&1_000];
        assert_eq!(meta.exe.as_deref(), Some("/opt/w"));
        assert_eq!(meta.ppid, Some(SHELL_PID));
        assert_eq!(meta.parent_name.as_deref(), Some("bash"));
        // A process that changes parent (reparented to the service manager) is refreshed.
        let mut moved = child_of(&shell(), 1_000, "w", "/opt/w", 10);
        moved.ppid = Some(1);
        rig.step(5.0, vec![shell(), systemd(), moved]);
        let meta = &rig.a.proc_cache[&1_000];
        assert_eq!(meta.ppid, Some(1));
        assert_eq!(meta.parent_name.as_deref(), Some("systemd"));
        // However many processes there are, the cache keeps a bound.
        let flood = MAX_PROC_CACHE as u32 + 100;
        rig.step(5.0, procs(flood));
        assert!(
            rig.a.proc_cache.len() <= MAX_PROC_CACHE,
            "{}",
            rig.a.proc_cache.len()
        );
    }

    #[test]
    fn allowlist_binds_to_path_not_name() {
        // The tool at its system path is excused, a binary of the same name elsewhere is not.
        assert!(is_short_lived_tool(Os::Linux, "/usr/bin/sleep"));
        assert!(is_short_lived_tool(Os::Linux, "/bin/pgrep"));
        assert!(!is_short_lived_tool(Os::Linux, "/tmp/sleep"));
        assert!(!is_short_lived_tool(Os::Linux, "/home/user/bin/sleep"));
        assert!(!is_short_lived_tool(Os::Linux, "/usr/bin/sleep2"));
        assert!(!is_short_lived_tool(Os::Linux, "sleep"));
        // Linux paths are case-sensitive; Windows ones are not.
        assert!(!is_short_lived_tool(Os::Linux, "/usr/bin/SLEEP"));
        assert!(is_short_lived_tool(
            Os::Windows,
            r"c:\WINDOWS\system32\TIMEOUT.EXE"
        ));
        assert!(!is_short_lived_tool(
            Os::Windows,
            r"C:\Users\me\timeout.exe"
        ));
        // A Linux path is not a Windows one, and conversely.
        assert!(!is_short_lived_tool(Os::Windows, "/usr/bin/sleep"));
        assert!(!is_short_lived_tool(
            Os::Linux,
            r"C:\Windows\System32\timeout.exe"
        ));
        // In the analyzer: the binary called `sleep` in /tmp is a crash loop, the real one is not.
        let mut rig = Rig::new();
        let fresh = command_loop(&mut rig, &systemd(), "sleep", "/tmp/sleep", 40);
        assert_eq!(fresh.len(), 1, "{fresh:?}");
        let mut rig = Rig::new();
        let mut count = 0;
        for i in 0..40u32 {
            let start = 10_000 + u64::from(i);
            let procs = vec![
                systemd(),
                child_of(&systemd(), 100 + i, "sleep", "/tmp/sleep", start),
                child_of(&systemd(), 500 + i, "sleep", "/usr/bin/sleep", start),
            ];
            count += of_kind(&rig.step(5.0, procs), AnomalyKind::CrashLoop).len();
        }
        assert_eq!(count, 1);
        let loops = of_kind(&rig.a.active, AnomalyKind::CrashLoop);
        assert_eq!(loops.len(), 1);
        assert!(loops[0].pid < 500, "the /tmp one: {:?}", loops[0]);
    }

    #[test]
    fn short_lived_list_has_absolute_paths_only() {
        let file = short_lived_file();
        assert!(file.tools.len() >= 20, "{} tools", file.tools.len());
        let names: Vec<&str> = file.tools.iter().map(|t| t.name.as_str()).collect();
        for expected in ["sleep", "pgrep", "true"] {
            assert!(names.contains(&expected), "{expected} is not in the list");
        }
        for tool in &file.tools {
            assert!(!tool.name.is_empty());
            assert!(
                !tool.linux.is_empty() || !tool.windows.is_empty(),
                "{} has no path",
                tool.name
            );
            for p in &tool.linux {
                assert!(p.starts_with('/'), "{p} is not absolute");
                assert!(!p.contains("..") && !p.contains("//"), "{p}");
                assert_eq!(p.rsplit('/').next(), Some(tool.name.as_str()), "{p}");
            }
            for p in &tool.windows {
                let b = p.as_bytes();
                assert!(
                    b.len() > 3 && b[0].is_ascii_alphabetic() && &b[1..3] == b":\\",
                    "{p} is not absolute"
                );
                assert!(!p.contains("..") && !p.contains("\\\\"), "{p}");
                assert_eq!(
                    p.rsplit('\\').next().map(str::to_lowercase),
                    Some(format!("{}.exe", tool.name)),
                    "{p}"
                );
            }
        }
    }

    #[test]
    fn short_lived_list_has_no_duplicates() {
        let file = short_lived_file();
        let mut seen = HashSet::new();
        for tool in &file.tools {
            for p in &tool.linux {
                assert!(seen.insert(format!("linux {p}")), "duplicate {p}");
            }
            for p in &tool.windows {
                assert!(
                    seen.insert(format!("windows {}", p.to_lowercase())),
                    "duplicate {p}"
                );
            }
        }
        let names: HashSet<&str> = file.tools.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names.len(), file.tools.len(), "a tool is listed twice");
    }

    /// `workers` processes of one program under a service manager; the memory of worker `w` at
    /// cycle `i` is `mem(w, i)`.
    fn pool_cycle(workers: u32, i: u32, mem: impl Fn(u32, u32) -> u64) -> Vec<ProcInfo> {
        let mut procs = vec![systemd()];
        for w in 0..workers {
            let exe = "/opt/pg/bin/pgworker";
            let mut p = child_of(&systemd(), 300 + w, "pgworker", exe, 5 + u64::from(w));
            p.mem = mem(w, i);
            procs.push(p);
        }
        procs
    }

    #[test]
    fn fluctuating_worker_pool_is_not_reported_repeatedly() {
        // Six workers whose memory ramps up for six minutes and falls back, phases spread so
        // that the pool as a whole stays flat: no process, and not the program, is a leak.
        const MIB: u64 = 1 << 20;
        const PERIOD: u32 = 72;
        let mem = |w: u32, i: u32| {
            let phase = (i + w * PERIOD / 6) % PERIOD;
            (100 + 300 * u64::from(phase) / u64::from(PERIOD)) * MIB
        };
        let mut rig = Rig::new();
        let mut leaks = Vec::new();
        for i in 0..3 * PERIOD {
            let new = rig.step(5.0, pool_cycle(6, i, mem));
            leaks.extend(of_kind(&new, AnomalyKind::MemoryLeak).into_iter().cloned());
        }
        assert!(leaks.is_empty(), "{leaks:?}");
        assert!(of_kind(&rig.a.active, AnomalyKind::MemoryLeak).is_empty());
    }

    #[test]
    fn aggregate_leak_of_a_pool_is_reported_once() {
        // The same four workers all grow steadily: one leak, of the program.
        const MIB: u64 = 1 << 20;
        let growing = |_: u32, i: u32| (200 + u64::from(i) * 10 / 12) * MIB;
        let mut rig = Rig::new();
        let mut leaks = Vec::new();
        for i in 0..120u32 {
            let new = rig.step(5.0, pool_cycle(4, i, growing));
            leaks.extend(of_kind(&new, AnomalyKind::MemoryLeak).into_iter().cloned());
        }
        assert_eq!(leaks.len(), 1, "{leaks:?}");
        assert_eq!(leaks[0].name, "pgworker");
        assert_eq!(of_kind(&rig.a.active, AnomalyKind::MemoryLeak).len(), 1);
        // A single process keeps its own leak.
        let mut rig = Rig::new();
        let mut count = 0;
        for i in 0..120u32 {
            let new = rig.step(5.0, pool_cycle(1, i, growing));
            count += of_kind(&new, AnomalyKind::MemoryLeak).len();
        }
        assert_eq!(count, 1);
    }

    // -- Triage of the alerts against the usual range --

    const MIB: u64 = 1 << 20;

    /// The usual range of "pgworker" and "busy": `minutes` of history, processor up to
    /// `cpu_p95` % and memory up to `mem_p95_mib` MiB.
    fn usual_for(minutes: u32, cpu_p95: f32, mem_p95_mib: u64) -> Arc<BaselineSet> {
        let range = crate::insights::UsualRange {
            minutes,
            days: 5,
            cpu_p50: cpu_p95 / 4.0,
            cpu_p95,
            mem_p50: mem_p95_mib * MIB / 2,
            mem_p95: mem_p95_mib * MIB,
            mem_max: mem_p95_mib * MIB * 2,
            instances_p50: 1,
            instances_p95: 1,
        };
        Arc::new(BaselineSet::from_ranges([
            ("pgworker".to_string(), range),
            ("busy".to_string(), range),
        ]))
    }

    fn triage_rig(usual: Arc<BaselineSet>, cfg: Settings) -> Rig {
        Rig::with(Analyzer::new().with_usual(usual), cfg)
    }

    /// A steady leak of 10 MiB a minute from 200 MiB (a warning), one cycle every 5 s; returns
    /// the leak alerts raised, in order.
    fn leak_run(rig: &mut Rig, cycles: u32) -> Vec<Anomaly> {
        let growing = |_: u32, i: u32| (200 + u64::from(i) * 10 / 12) * MIB;
        let mut raised = Vec::new();
        for i in 0..cycles {
            let new = rig.step(5.0, pool_cycle(1, i, growing));
            raised.extend(of_kind(&new, AnomalyKind::MemoryLeak).into_iter().cloned());
        }
        raised
    }

    /// A program at 95 % of a core for `cycles` cycles of 5 s.
    fn busy_run(rig: &mut Rig, cycles: u32) -> Vec<Anomaly> {
        let mut raised = Vec::new();
        for _ in 0..cycles {
            let mut p = ep_proc(500, "busy", "/opt/busy/busy", 5, CALM_MEM);
            p.cpu = 95.0;
            let new = rig.step(5.0, vec![p]);
            raised.extend(
                of_kind(&new, AnomalyKind::SustainedCpu)
                    .into_iter()
                    .cloned(),
            );
        }
        raised
    }

    #[test]
    fn a_leak_within_the_usual_memory_is_lowered_to_information_with_its_message() {
        let mut rig = triage_rig(usual_for(5_000, 4.0, 1_000), Settings::default());
        let raised = leak_run(&mut rig, 120);
        assert_eq!(raised.len(), 1, "{raised:?}");
        assert_eq!(raised[0].severity, Severity::Info);
        assert!(raised[0].is_lowered_by_triage());
        assert!(raised[0].message.starts_with("steady growth"), "{raised:?}");
        // Still listed, still the same alert.
        let active = of_kind(&rig.a.active, AnomalyKind::MemoryLeak);
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].severity, Severity::Info);
    }

    #[test]
    fn a_leak_above_the_usual_memory_stays_a_warning() {
        let mut rig = triage_rig(usual_for(5_000, 4.0, 100), Settings::default());
        let raised = leak_run(&mut rig, 120);
        assert_eq!(raised.len(), 1, "{raised:?}");
        assert_eq!(raised[0].severity, Severity::Warning);
        assert!(!raised[0].is_lowered_by_triage());
    }

    #[test]
    fn a_program_with_too_little_history_is_never_lowered() {
        use crate::insights::MIN_RELIABLE_MINUTES;
        let few = MIN_RELIABLE_MINUTES - 1;
        let mut rig = triage_rig(usual_for(few, 4.0, 1_000), Settings::default());
        assert_eq!(leak_run(&mut rig, 120)[0].severity, Severity::Warning);
        // The threshold itself is enough history.
        let mut rig = triage_rig(
            usual_for(MIN_RELIABLE_MINUTES, 4.0, 1_000),
            Settings::default(),
        );
        assert_eq!(leak_run(&mut rig, 120)[0].severity, Severity::Info);
    }

    #[test]
    fn a_program_without_a_range_is_never_lowered() {
        let mut rig = triage_rig(Arc::new(BaselineSet::default()), Settings::default());
        assert_eq!(leak_run(&mut rig, 120)[0].severity, Severity::Warning);
    }

    #[test]
    fn a_critical_leak_is_never_lowered() {
        // 30 MiB a minute: ten times the floor of a leak is critical.
        let mut rig = triage_rig(usual_for(5_000, 4.0, 100_000), Settings::default());
        let fast = |_: u32, i: u32| (200 + u64::from(i) * 5 / 2) * MIB;
        let mut raised = Vec::new();
        for i in 0..120 {
            let new = rig.step(5.0, pool_cycle(1, i, fast));
            raised.extend(of_kind(&new, AnomalyKind::MemoryLeak).into_iter().cloned());
        }
        assert!(!raised.is_empty());
        assert!(
            raised.iter().all(|a| a.severity == Severity::Critical),
            "{raised:?}"
        );
    }

    #[test]
    fn the_triage_stops_with_its_setting_and_with_the_analysis() {
        for (enabled, triage) in [(true, false), (false, true), (false, false)] {
            let mut cfg = Settings::default();
            cfg.insights.enabled = enabled;
            cfg.insights.triage = triage;
            let mut rig = triage_rig(usual_for(5_000, 4.0, 1_000), cfg);
            let raised = leak_run(&mut rig, 120);
            assert_eq!(
                raised[0].severity,
                Severity::Warning,
                "enabled {enabled}, triage {triage}"
            );
        }
    }

    #[test]
    fn a_leak_that_leaves_the_usual_range_is_raised_again_as_a_warning() {
        // The leak starts within the usual 260 MiB and goes past it.
        let mut rig = triage_rig(usual_for(5_000, 4.0, 260), Settings::default());
        let raised = leak_run(&mut rig, 120);
        let severities: Vec<Severity> = raised.iter().map(|a| a.severity).collect();
        assert_eq!(
            severities,
            [Severity::Info, Severity::Warning],
            "{raised:?}"
        );
    }

    #[test]
    fn a_sustained_processor_use_within_the_usual_range_is_lowered() {
        let mut rig = triage_rig(usual_for(5_000, 100.0, 1_000), Settings::default());
        let raised = busy_run(&mut rig, 12);
        assert_eq!(raised.len(), 1, "{raised:?}");
        assert_eq!(raised[0].severity, Severity::Info);
        assert!(raised[0].is_lowered_by_triage());
        let mut rig = triage_rig(usual_for(5_000, 50.0, 1_000), Settings::default());
        assert_eq!(busy_run(&mut rig, 12)[0].severity, Severity::Warning);
    }

    #[test]
    fn the_triage_keeps_to_leaks_and_sustained_processor_use() {
        // A memory hog (30 % of the RAM) is a warning whatever the program usually weighs.
        let mut rig = triage_rig(usual_for(5_000, 4.0, 100_000), Settings::default());
        let new = rig.step(
            5.0,
            vec![ep_proc(500, "busy", "/opt/busy/busy", 5, WARN_MEM)],
        );
        let hog = of_kind(&new, AnomalyKind::MemoryHog);
        assert_eq!(hog.len(), 1);
        assert_eq!(hog[0].severity, Severity::Warning);
        for kind in AnomalyKind::ALL {
            let lowers = matches!(kind, AnomalyKind::MemoryLeak | AnomalyKind::SustainedCpu);
            assert_eq!(
                triage::can_lower(*kind, Severity::Warning),
                lowers,
                "{kind:?}"
            );
            assert!(!triage::can_lower(*kind, Severity::Critical), "{kind:?}");
            assert!(!triage::can_lower(*kind, Severity::Info), "{kind:?}");
            assert_eq!(
                triage::is_lowered(*kind, Severity::Info),
                lowers,
                "{kind:?}"
            );
            assert!(!triage::is_lowered(*kind, Severity::Warning), "{kind:?}");
        }
    }

    #[test]
    fn the_rules_never_give_information_for_the_kinds_the_triage_lowers() {
        // What makes a pair kind and severity enough to tell a lowered alert: the two rules give
        // a warning or a critical alert, never information.
        let t = Thresholds::default();
        let series = |cpu: f32, mem: &dyn Fn(usize) -> u64| {
            let mut s = ProcSeries {
                pid: 1,
                name: "x".into(),
                exe: None,
                ppid: None,
                parent: String::new(),
                start_time: 1,
                first_seen: 0.0,
                last_seen: 0.0,
                samples: VecDeque::new(),
                alive: true,
            };
            for i in 0..200 {
                s.samples.push_back(ProcSample {
                    ts: i as f64 * 5.0,
                    cpu,
                    mem: mem(i),
                    read_bps: 0.0,
                    write_bps: 0.0,
                    state: ProcState::Running,
                    children: 0,
                });
            }
            s
        };
        for per_cycle in [1u64, 2, 5, 40, 400] {
            let s = series(100.0, &|i| 100 * MIB + i as u64 * per_cycle * MIB / 4);
            for r in [check_memory_leak(&s, &t), check_sustained_cpu(&s, &t)]
                .into_iter()
                .flatten()
            {
                assert_ne!(r.0, Severity::Info, "{r:?}");
            }
        }
    }

    // -- Bursts of new applications --

    const DEPS: &str = "/home/user/proj/target/debug/deps";

    /// One cycle with `running` alive, then the executable watcher raising `found`.
    fn admit_new(rig: &mut Rig, running: Vec<ProcInfo>, found: Vec<Anomaly>) -> Vec<Anomaly> {
        rig.step(5.0, running);
        rig.a.admit(&rig.h, &rig.cfg, found)
    }

    fn tool_in(dir: &str, i: u32) -> ProcInfo {
        ep_proc(
            100 + i,
            &format!("tool-{i:03}"),
            &format!("{dir}/tool-{i:03}"),
            1 + u64::from(i),
            CALM_MEM,
        )
    }

    fn new_app(p: &ProcInfo, signature: &Signature, since: f64) -> Anomaly {
        Anomaly::new_application(p.pid, &p.name, signature, since)
    }

    fn signed() -> Signature {
        Signature::Verified {
            signer: "Acme".to_string(),
        }
    }

    #[test]
    fn new_applications_from_one_directory_are_one_episode() {
        let mut rig = Rig::new();
        let mut running = Vec::new();
        let mut fresh = 0;
        for i in 0..6 {
            running.push(tool_in(DEPS, i));
            let found = vec![new_app(&running[i as usize], &Signature::Unsigned, rig.ts)];
            fresh += admit_new(&mut rig, running.clone(), found).len();
        }
        assert_eq!(fresh, 1, "one episode for the six programs");
        let apps = of_kind(&rig.a.active, AnomalyKind::NewApplication);
        assert_eq!(apps.len(), 1, "{apps:?}");
        let msg = &apps[0].message;
        assert!(msg.contains("6 new programs"), "{msg}");
        for i in 0..6 {
            assert!(msg.contains(&format!("{DEPS}/tool-{i:03}")), "{msg}");
        }
        // Another folder is another episode.
        let other = tool_in("/opt/other", 50);
        running.push(other.clone());
        let found = vec![new_app(&other, &Signature::Unsigned, rig.ts)];
        let kept = admit_new(&mut rig, running.clone(), found);
        assert_eq!(kept.len(), 1);
        assert_eq!(of_kind(&rig.a.active, AnomalyKind::NewApplication).len(), 2);
    }

    /// Three unsigned programs of one folder as one alert, under an analyzer that knows the
    /// publisher of every file.
    fn group_of_three() -> (Rig, Vec<ProcInfo>) {
        let (a, _) = analyzer_with(Some("Acme Corp"), None);
        let mut rig = Rig::with(a, Settings::default());
        let mut running = Vec::new();
        for i in 0..3 {
            running.push(tool_in(DEPS, i));
            let found = vec![new_app(&running[i as usize], &Signature::Unsigned, rig.ts)];
            admit_new(&mut rig, running.clone(), found);
        }
        (rig, running)
    }

    fn ignore_tool(i: u32) -> Settings {
        settings_with(vec![rule(
            &format!("{DEPS}/tool-{i:03}"),
            IgnoreBinding::Publisher("Acme Corp".into()),
            None,
        )])
    }

    #[test]
    fn ignoring_one_member_of_a_group_only_removes_that_member() {
        for ignored in [0, 1, 2] {
            let (mut rig, running) = group_of_three();
            rig.cfg = ignore_tool(ignored);
            rig.step(5.0, running.clone());
            let apps = of_kind(&rig.a.active, AnomalyKind::NewApplication);
            assert_eq!(apps.len(), 1, "member {ignored}: {apps:?}");
            let msg = &apps[0].message;
            assert!(msg.contains("2 new programs"), "member {ignored}: {msg}");
            for i in 0..3 {
                let listed = msg.contains(&format!("{DEPS}/tool-{i:03}"));
                assert_eq!(listed, i != ignored, "member {ignored}, tool {i}: {msg}");
            }
            let shown = running.iter().find(|p| p.pid == apps[0].pid).unwrap();
            assert_ne!(
                shown.name,
                format!("tool-{ignored:03}"),
                "the PID shown is a remaining one"
            );
            // It does not come back, neither by the next cycle nor by the watcher.
            let again = vec![new_app(
                &running[ignored as usize],
                &Signature::Unsigned,
                rig.ts,
            )];
            assert!(admit_new(&mut rig, running.clone(), again).is_empty());
            let apps = of_kind(&rig.a.active, AnomalyKind::NewApplication);
            assert!(
                apps[0].message.contains("2 new programs"),
                "{}",
                apps[0].message
            );
        }
    }

    #[test]
    fn group_leaves_with_its_last_member_and_a_lone_member_gets_its_own_message() {
        let (mut rig, running) = group_of_three();
        rig.cfg = ignore_tool(0);
        rig.step(5.0, running.clone());
        rig.cfg = settings_with(vec![
            rule(
                &format!("{DEPS}/tool-000"),
                IgnoreBinding::Publisher("Acme Corp".into()),
                None,
            ),
            rule(
                &format!("{DEPS}/tool-001"),
                IgnoreBinding::Publisher("Acme Corp".into()),
                None,
            ),
        ]);
        rig.step(5.0, running.clone());
        let apps = of_kind(&rig.a.active, AnomalyKind::NewApplication);
        assert_eq!(apps.len(), 1);
        assert!(
            !apps[0].message.contains("new programs"),
            "{}",
            apps[0].message
        );
        assert_eq!(apps[0].name, "tool-002");
        rig.cfg = settings_with(vec![
            rule(
                &format!("{DEPS}/tool-000"),
                IgnoreBinding::Publisher("Acme Corp".into()),
                None,
            ),
            rule(
                &format!("{DEPS}/tool-001"),
                IgnoreBinding::Publisher("Acme Corp".into()),
                None,
            ),
            rule(
                &format!("{DEPS}/tool-002"),
                IgnoreBinding::Publisher("Acme Corp".into()),
                None,
            ),
        ]);
        rig.step(5.0, running);
        assert!(rig.a.active.is_empty());
        assert!(rig.a.episodes.is_empty());
    }

    #[test]
    fn hide_program_takes_a_member_out_of_a_group_at_once() {
        let (mut rig, _) = group_of_three();
        let r = ignore_tool(1).ignore.remove(0);
        rig.a.hide_program(&rig.h, &r);
        let apps = of_kind(&rig.a.active, AnomalyKind::NewApplication);
        assert_eq!(apps.len(), 1);
        assert!(
            apps[0].message.contains("2 new programs"),
            "{}",
            apps[0].message
        );
        assert!(!apps[0].message.contains("tool-001"));
    }

    #[test]
    fn hide_program_filters_the_alerts_without_rebuilding_them_from_episodes() {
        // With a collector the analyzer holds the alerts it was given and no episode.
        let (a, _) = analyzer_with(Some("Acme Corp"), None);
        let mut rig = Rig::with(a, Settings::default());
        let running = vec![tool_in(DEPS, 0), tool_in(DEPS, 1)];
        rig.step(5.0, running.clone());
        let alert = |p: &ProcInfo, kind| Anomaly {
            pid: p.pid,
            name: p.name.clone(),
            kind,
            severity: Severity::Warning,
            message: "injected".into(),
            since: 1.0,
        };
        let group = Anomaly {
            message: format!("2 new programs in {DEPS}\n{DEPS}/tool-000\n{DEPS}/tool-001"),
            ..alert(&running[1], AnomalyKind::NewApplication)
        };
        rig.a.active = vec![
            alert(&running[0], AnomalyKind::Impersonation),
            alert(&running[0], AnomalyKind::MemoryHog),
            alert(&running[1], AnomalyKind::MemoryHog),
            group.clone(),
        ];
        let rule_for = |i: u32, kind| {
            rule(
                &format!("{DEPS}/tool-{i:03}"),
                IgnoreBinding::Publisher("Acme Corp".into()),
                kind,
            )
        };
        // Every kind on tool-000: its hog goes, the impersonation and the others stay.
        rig.a.hide_program(&rig.h, &rule_for(0, None));
        assert_eq!(rig.a.active.len(), 3, "{:?}", rig.a.active);
        assert!(
            rig.a
                .active
                .iter()
                .any(|a| a.kind == AnomalyKind::Impersonation)
        );
        // The group stays: the interface does not know its members.
        let rule = rule_for(1, None);
        rig.a.hide_program(&rig.h, &rule);
        assert_eq!(
            kinds(&rig.a),
            vec![AnomalyKind::Impersonation, AnomalyKind::NewApplication]
        );
        // A lone new application of that program goes.
        rig.a.active = vec![Anomaly {
            message: "first time seen".into(),
            ..group
        }];
        rig.a.hide_program(&rig.h, &rule);
        assert!(rig.a.active.is_empty());
    }

    #[test]
    fn an_unrelated_rule_leaves_a_group_alone_whoever_was_seen_last() {
        let (mut rig, running) = group_of_three();
        // The oldest member is seen again: it is the one the alert shows now.
        let again = vec![new_app(&running[0], &Signature::Unsigned, rig.ts)];
        admit_new(&mut rig, running.clone(), again);
        let before = of_kind(&rig.a.active, AnomalyKind::NewApplication)[0].clone();
        assert_eq!(before.pid, running[0].pid);
        rig.cfg = settings_with(vec![rule(
            "/somewhere/else",
            IgnoreBinding::Publisher("Acme Corp".into()),
            None,
        )]);
        rig.step(5.0, running.clone());
        let after = of_kind(&rig.a.active, AnomalyKind::NewApplication)[0].clone();
        assert_eq!(after, before);
        // Removing another member keeps the re-seen one as the one shown.
        rig.cfg = ignore_tool(1);
        rig.step(5.0, running.clone());
        let after = of_kind(&rig.a.active, AnomalyKind::NewApplication)[0].clone();
        assert_eq!(after.pid, running[0].pid);
    }

    #[test]
    fn a_more_serious_member_is_new_again_after_the_worst_one_was_ignored() {
        let (a, _) = analyzer_with(Some("Acme Corp"), None);
        let mut rig = Rig::with(a, Settings::default());
        let mut running = vec![tool_in(DEPS, 0), tool_in(DEPS, 1)];
        let found = vec![new_app(&running[0], &Signature::Unsigned, rig.ts)];
        admit_new(&mut rig, running.clone(), found);
        let found = vec![new_app(&running[1], &signed(), rig.ts)];
        admit_new(&mut rig, running.clone(), found);
        rig.cfg = ignore_tool(0);
        rig.step(5.0, running.clone());
        running.push(tool_in(DEPS, 2));
        let found = vec![new_app(&running[2], &Signature::Unsigned, rig.ts)];
        let kept = admit_new(&mut rig, running, found);
        assert_eq!(
            kept.len(),
            1,
            "an unsigned program is worse than what is left"
        );
    }

    #[test]
    fn a_group_larger_than_its_memory_survives_while_programs_are_counted() {
        let (a, _) = analyzer_with(Some("x"), None);
        let mut rig = Rig::with(a, Settings::default());
        let mut running = Vec::new();
        for i in 0..70 {
            running.push(tool_in(DEPS, i));
            let found = vec![new_app(&running[i as usize], &signed(), rig.ts)];
            admit_new(&mut rig, running.clone(), found);
        }
        let shown = of_kind(&rig.a.active, AnomalyKind::NewApplication)[0].pid;
        assert_eq!(shown, running[69].pid);
        // Ignore every program the group remembers: six are only counted, the alert stays.
        let rules: Vec<_> = rig
            .a
            .episodes
            .values()
            .flat_map(|e| e.group.iter().flat_map(|g| g.members.iter()))
            .map(|m| rule(&m.path, IgnoreBinding::Publisher("x".into()), None))
            .collect();
        assert_eq!(rules.len(), 64);
        rig.cfg = settings_with(rules);
        rig.step(5.0, running);
        let apps = of_kind(&rig.a.active, AnomalyKind::NewApplication);
        assert_eq!(apps.len(), 1);
        assert!(
            apps[0].message.contains("6 new programs"),
            "{}",
            apps[0].message
        );
    }

    #[test]
    fn signed_newcomers_never_push_out_unsigned_members_of_a_full_group() {
        let (a, _) = analyzer_with(Some("x"), None);
        let mut rig = Rig::with(a, Settings::default());
        let mut running = Vec::new();
        for i in 0..70 {
            running.push(tool_in(DEPS, i));
            let sig = if i < 64 {
                Signature::Unsigned
            } else {
                signed()
            };
            let found = vec![new_app(&running[i as usize], &sig, rig.ts)];
            admit_new(&mut rig, running.clone(), found);
        }
        let g = rig
            .a
            .episodes
            .values()
            .find_map(|e| e.group.as_ref())
            .unwrap();
        assert_eq!(g.total, 70);
        assert!(g.members.iter().all(|m| m.severity == Severity::Warning));
        assert_eq!(g.worst, Severity::Warning);
    }

    #[test]
    fn a_count_only_alert_names_no_ignored_program() {
        let (a, _) = analyzer_with(Some("x"), None);
        let mut rig = Rig::with(a, Settings::default());
        let mut running = Vec::new();
        for i in 0..70 {
            running.push(tool_in(DEPS, i));
            let found = vec![new_app(&running[i as usize], &Signature::Unsigned, rig.ts)];
            admit_new(&mut rig, running.clone(), found);
        }
        let rules: Vec<_> = rig
            .a
            .episodes
            .values()
            .flat_map(|e| e.group.iter().flat_map(|g| g.members.iter()))
            .map(|m| rule(&m.path, IgnoreBinding::Publisher("x".into()), None))
            .collect();
        rig.cfg = settings_with(rules);
        rig.step(5.0, running);
        let apps = of_kind(&rig.a.active, AnomalyKind::NewApplication);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].pid, 0);
        assert!(!apps[0].name.starts_with("tool-"), "{}", apps[0].name);
        assert_eq!(apps[0].severity, Severity::Warning);
    }

    #[test]
    fn hide_program_recomputes_the_group_it_shows_even_when_the_shown_member_goes() {
        let (mut rig, running) = group_of_three();
        let r = ignore_tool(2).ignore.remove(0);
        rig.a.hide_program(&rig.h, &r);
        let apps = of_kind(&rig.a.active, AnomalyKind::NewApplication);
        assert_eq!(apps.len(), 1);
        assert_ne!(apps[0].pid, running[2].pid);
        assert!(apps[0].message.contains("2 new programs"));
    }

    #[test]
    fn a_counted_only_newcomer_does_not_become_the_program_shown() {
        let (a, _) = analyzer_with(Some("x"), None);
        let mut rig = Rig::with(a, Settings::default());
        let mut running = Vec::new();
        for i in 0..65 {
            running.push(tool_in(DEPS, i));
            let sig = if i < 64 {
                Signature::Unsigned
            } else {
                signed()
            };
            let found = vec![new_app(&running[i as usize], &sig, rig.ts)];
            admit_new(&mut rig, running.clone(), found);
        }
        let apps = of_kind(&rig.a.active, AnomalyKind::NewApplication);
        assert_eq!(
            apps[0].pid, running[63].pid,
            "an unsigned program stays the one shown"
        );
        assert!(apps[0].message.contains("65 new programs"));
    }

    #[test]
    fn no_alert_is_listed_for_pid_zero() {
        let mut a = Analyzer::new();
        a.active.push(Anomaly {
            pid: 0,
            name: "dir".into(),
            kind: AnomalyKind::NewApplication,
            severity: Severity::Warning,
            message: String::new(),
            since: 1.0,
        });
        assert_eq!(a.for_pid(0).count(), 0);
    }

    #[test]
    fn members_seen_more_than_ten_minutes_apart_are_separate_episodes() {
        let mut rig = Rig::new();
        let first = tool_in(DEPS, 0);
        let found = vec![new_app(&first, &Signature::Unsigned, rig.ts)];
        let kept = admit_new(&mut rig, vec![first.clone()], found);
        assert_eq!(kept.len(), 1);
        // 11 minutes later (the first one still runs), a new one from the same folder.
        rig.step(660.0, vec![first.clone()]);
        let second = tool_in(DEPS, 1);
        let found = vec![new_app(&second, &Signature::Unsigned, rig.ts + 5.0)];
        let kept = admit_new(&mut rig, vec![first.clone(), second.clone()], found);
        assert_eq!(kept.len(), 1, "a new episode");
        assert_eq!(
            of_kind(&rig.a.active, AnomalyKind::NewApplication).len(),
            2,
            "the first alert is not lost"
        );
    }

    #[test]
    fn coalesced_episode_lists_warning_members_first_then_caps_at_20() {
        let mut rig = Rig::new();
        let mut running = Vec::new();
        // 25 signed programs first, then 5 that are not signed.
        for i in 0..30 {
            running.push(tool_in(DEPS, i));
            let sig = if i < 25 {
                signed()
            } else {
                Signature::Unsigned
            };
            let found = vec![new_app(&running[i as usize], &sig, rig.ts)];
            admit_new(&mut rig, running.clone(), found);
        }
        let apps = of_kind(&rig.a.active, AnomalyKind::NewApplication);
        assert_eq!(apps.len(), 1);
        assert_eq!(
            apps[0].severity,
            Severity::Warning,
            "the highest of the group"
        );
        let msg = &apps[0].message;
        assert!(msg.contains("30 new programs"), "{msg}");
        let listed: Vec<&str> = msg.lines().filter(|l| l.starts_with('/')).collect();
        assert_eq!(listed.len(), 20, "{msg}");
        // Every unsigned program is listed, and before any signed one.
        for i in 25..30 {
            assert!(
                msg.contains(&format!("tool-{i:03}")),
                "unsigned {i} relegated: {msg}"
            );
        }
        for line in &listed[..5] {
            let n: u32 = line.rsplit('-').next().unwrap().parse().unwrap();
            assert!(n >= 25, "a signed program before an unsigned one: {msg}");
        }
        assert!(msg.contains("10 more"), "the rest is counted: {msg}");
    }

    #[test]
    fn unsigned_new_app_keeps_warning_in_group() {
        let mut rig = Rig::new();
        let mut running = vec![tool_in(DEPS, 0)];
        let found = vec![new_app(&running[0], &signed(), rig.ts)];
        let kept = admit_new(&mut rig, running.clone(), found);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].severity, Severity::Info);
        running.push(tool_in(DEPS, 1));
        let found = vec![new_app(&running[1], &signed(), rig.ts)];
        let kept = admit_new(&mut rig, running.clone(), found);
        assert!(kept.is_empty(), "a signed one joins the episode quietly");
        // An unsigned one raises the group, and that is new again.
        running.push(tool_in(DEPS, 2));
        let found = vec![new_app(&running[2], &Signature::Unsigned, rig.ts)];
        let kept = admit_new(&mut rig, running.clone(), found);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].severity, Severity::Warning);
        // Signed ones joining afterwards do not lower it.
        running.push(tool_in(DEPS, 3));
        let found = vec![new_app(&running[3], &signed(), rig.ts)];
        let kept = admit_new(&mut rig, running.clone(), found);
        assert!(kept.is_empty());
        let apps = of_kind(&rig.a.active, AnomalyKind::NewApplication);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].severity, Severity::Warning);
        let first_listed = apps[0]
            .message
            .lines()
            .find(|l| l.starts_with('/'))
            .unwrap();
        assert!(first_listed.ends_with("tool-002"), "{}", apps[0].message);
    }

    #[test]
    fn impersonation_is_never_coalesced() {
        let mut rig = Rig::new();
        let dir = "/tmp/.cache";
        let mut running = Vec::new();
        for i in 0..3 {
            let p = ep_proc(
                700 + i,
                "svchost.exe",
                &format!("{dir}/svchost.exe"),
                1 + u64::from(i),
                CALM_MEM,
            );
            running.push(p.clone());
            let found = vec![Anomaly::impersonation(
                p.pid,
                &p.name,
                "svchost.exe",
                rig.ts,
            )];
            let kept = admit_new(&mut rig, running.clone(), found);
            assert_eq!(kept.len(), 1, "every impersonation is an alert of its own");
            assert_eq!(kept[0].kind, AnomalyKind::Impersonation);
            assert!(
                kept[0].message.contains("carries the name of"),
                "{}",
                kept[0].message
            );
        }
        // New applications of the same folder form a group that holds no impersonation.
        let a = tool_in(dir, 10);
        let b = tool_in(dir, 11);
        running.extend([a.clone(), b.clone()]);
        let found = vec![
            new_app(&a, &Signature::Unsigned, rig.ts),
            new_app(&b, &Signature::Unsigned, rig.ts),
        ];
        admit_new(&mut rig, running.clone(), found);
        assert_eq!(of_kind(&rig.a.active, AnomalyKind::Impersonation).len(), 3);
        let apps = of_kind(&rig.a.active, AnomalyKind::NewApplication);
        assert_eq!(apps.len(), 1);
        assert!(
            apps[0].message.contains("2 new programs"),
            "{}",
            apps[0].message
        );
        assert!(!apps[0].message.contains("svchost"), "{}", apps[0].message);
        assert_eq!(apps[0].severity, Severity::Warning);
    }
}
