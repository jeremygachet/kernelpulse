//! Actions on processes: signals, suspension, priority.
//!
//! The public way to stop a process is one of the four **verified** calls:
//! [`send_checked`] (one process), [`send_tree_checked`] (a process and its descendants),
//! [`send_group_checked`] (every instance of a program) and [`send_group_tree_checked`] (every
//! instance of a program and all their descendants, whatever their names). Each one
//!
//! 1. refuses a target whose PID now belongs to another process (the start time differs from
//!    the one that was displayed), and
//! 2. refuses a protected process (see [`protection`]) unless the caller passes its exact name.
//!
//! The calls without these checks (`send`, `send_tree`) are an implementation
//! detail of this module.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use sysinfo::{Pid as SPid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use thiserror::Error;

use crate::config::Os;
use crate::model::{Pid, ProcInfo, ProcState};
use crate::platform::proc_ctl::{self, Signal, SignalError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Request for a clean stop (SIGTERM / close on Windows).
    Terminate,
    /// Forced stop (SIGKILL / TerminateProcess).
    Kill,
    /// Suspend (SIGSTOP), Unix only.
    Suspend,
    /// Resume (SIGCONT), Unix only.
    Resume,
    /// Configuration reload (SIGHUP), Unix only.
    Hangup,
    /// Interruption (SIGINT).
    Interrupt,
}

impl Action {
    /// Catalog key (domain `process`) of the localized action name.
    pub fn label_key(self) -> &'static str {
        match self {
            Action::Terminate => "process.action.terminate",
            Action::Kill => "process.action.kill",
            Action::Suspend => "process.action.suspend",
            Action::Resume => "process.action.resume",
            Action::Hangup => "process.action.hangup",
            Action::Interrupt => "process.action.interrupt",
        }
    }

    /// Catalog key (domain `common`) of the plain verb ("Terminate", "Kill"...), used in the
    /// titles and buttons of the confirmation window.
    pub fn verb_key(self) -> &'static str {
        match self {
            Action::Terminate => "common.verb.terminate",
            Action::Kill => "common.verb.kill",
            Action::Suspend => "common.verb.suspend",
            Action::Resume => "common.verb.resume",
            Action::Hangup => "common.verb.hangup",
            Action::Interrupt => "common.verb.interrupt",
        }
    }

    pub fn all() -> &'static [Action] {
        &[
            Action::Terminate,
            Action::Kill,
            Action::Interrupt,
            Action::Hangup,
            Action::Suspend,
            Action::Resume,
        ]
    }

    fn signal(self) -> Signal {
        match self {
            Action::Terminate => Signal::Terminate,
            Action::Kill => Signal::Kill,
            Action::Suspend => Signal::Stop,
            Action::Resume => Signal::Continue,
            Action::Hangup => Signal::Hangup,
            Action::Interrupt => Signal::Interrupt,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Targets, errors and reports
// ---------------------------------------------------------------------------------------------

/// A process as the user saw it: the PID alone is not enough, since the system may give it to
/// another process once the first one is gone. The start time tells them apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcTarget {
    pub pid: Pid,
    /// Start time (Unix seconds), as in [`ProcInfo::start_time`].
    pub start_time: u64,
    pub name: String,
}

impl ProcTarget {
    pub fn from_proc(p: &ProcInfo) -> Self {
        Self {
            pid: p.pid,
            start_time: p.start_time,
            name: p.name.clone(),
        }
    }
}

/// How far an action reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// The process itself.
    Single,
    /// The process and all its descendants.
    Tree,
    /// Every instance of the program (every process with the same name).
    Group,
    /// Every instance of the program and all their descendants, whatever their names, each
    /// process once. KernelPulse's own processes are left out.
    GroupTree,
}

/// Why an action was not carried out.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ActionError {
    /// The process is protected and the exact name was not typed.
    #[error("the exact name of the process must be typed to confirm")]
    NeedsTypedName,
    /// The process no longer exists.
    #[error("the process no longer exists")]
    ProcessGone,
    /// The PID now belongs to another process than the one that was displayed.
    #[error("the process changed since it was displayed (its PID now belongs to another program)")]
    PidReused,
    /// The process belongs to another user, or the system protects it.
    #[error("permission denied")]
    PermissionDenied,
    /// This system has no such action.
    #[error("this action is not supported on this system")]
    Unsupported,
    /// Any other refusal, with the text of the system.
    #[error("{0}")]
    Failed(String),
}

impl ActionError {
    /// Catalog key (domain `common`) of the plain-language message.
    pub fn message_key(&self) -> &'static str {
        match self {
            ActionError::NeedsTypedName => "common.error.needs_name",
            ActionError::ProcessGone => "common.error.process_gone",
            ActionError::PidReused => "common.error.pid_reused",
            ActionError::PermissionDenied => "common.error.permission_denied",
            ActionError::Unsupported => "common.error.unsupported",
            ActionError::Failed(_) => "common.error.failed",
        }
    }
}

impl From<SignalError> for ActionError {
    fn from(e: SignalError) -> Self {
        match e {
            SignalError::NotFound => ActionError::ProcessGone,
            SignalError::PermissionDenied => ActionError::PermissionDenied,
            SignalError::Unsupported => ActionError::Unsupported,
            SignalError::Other(text) => ActionError::Failed(text),
        }
    }
}

/// What a tree or group action did, in the order it acted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeReport {
    /// PIDs the action was delivered to, in order (descendants before their parent).
    pub sent: Vec<Pid>,
    /// PIDs that refused, with the reason. A member that had already exited is not a failure.
    pub failed: Vec<(Pid, ActionError)>,
}

// ---------------------------------------------------------------------------------------------
// Protected processes
// ---------------------------------------------------------------------------------------------

/// Reason keys (domain `common`) of a protection.
const REASON_SYSTEM: &str = "common.protection.reason.system";
const REASON_OWN: &str = "common.protection.reason.own";
const REASON_ANCESTOR: &str = "common.protection.reason.ancestor";

/// Linux truncates the name of a process to 15 bytes.
const LINUX_NAME_LEN: usize = 15;
/// How far up the parents of the interface are followed.
const MAX_ANCESTORS: usize = 64;

/// Whether a process is critical enough to ask for its exact name before acting on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protection {
    None,
    Protected {
        /// Catalog key of the reason shown to the user.
        reason_key: &'static str,
    },
}

#[derive(Debug, Clone)]
enum Matcher {
    Exact(String),
    Prefix(String),
    /// A program that is critical only when started with this argument (`systemd --user`).
    WithArg {
        name: String,
        arg: String,
    },
}

#[derive(Debug, Clone)]
struct Rule {
    matcher: Matcher,
    reason_key: &'static str,
}

impl Rule {
    fn matches(&self, os: Os, name: &str, cmd: &[String]) -> bool {
        match &self.matcher {
            Matcher::Exact(n) => same_name(os, n, name),
            Matcher::Prefix(p) => match os {
                Os::Linux => name.starts_with(p.as_str()),
                Os::Windows => name
                    .to_ascii_lowercase()
                    .starts_with(&p.to_ascii_lowercase()),
            },
            Matcher::WithArg { name: n, arg } => {
                same_name(os, n, name) && cmd.iter().skip(1).any(|a| a == arg)
            }
        }
    }
}

/// Names are case sensitive on Linux and not on Windows. A Linux name cut at 15 bytes matches the
/// start of the longer name it comes from.
fn same_name(os: Os, rule: &str, actual: &str) -> bool {
    match os {
        Os::Windows => rule.eq_ignore_ascii_case(actual),
        Os::Linux => {
            rule == actual
                || (rule.len() > LINUX_NAME_LEN
                    && actual.len() == LINUX_NAME_LEN
                    && rule.starts_with(actual))
        }
    }
}

/// The processes whose loss freezes or shuts down the machine, or the session, or this program.
/// Injectable: the interface gets [`ProtectedList::default_for`], tests build their own.
#[derive(Debug, Clone)]
pub struct ProtectedList {
    os: Os,
    pid1: bool,
    own_ancestors: bool,
    pids: Vec<Pid>,
    rules: Vec<Rule>,
}

impl ProtectedList {
    /// A list that protects nothing but the interface's own process (always protected).
    pub fn empty() -> Self {
        Self {
            os: Os::current(),
            pid1: false,
            own_ancestors: false,
            pids: Vec::new(),
            rules: Vec::new(),
        }
    }

    /// The list of `os`.
    ///
    /// Windows: the core system processes. Linux: PID 1, the display server, the session
    /// manager, and the parents of the interface itself (terminal and login shell included).
    /// Both: the interface and its collector.
    pub fn default_for(os: Os) -> Self {
        let mut list = Self {
            os,
            ..Self::empty()
        };
        match os {
            Os::Windows => {
                for name in [
                    "csrss.exe",
                    "wininit.exe",
                    "winlogon.exe",
                    "lsass.exe",
                    "smss.exe",
                    "services.exe",
                    "explorer.exe",
                    "svchost.exe",
                    "dwm.exe",
                ] {
                    list.push(Matcher::Exact(name.into()), REASON_SYSTEM);
                }
                list.push(Matcher::Exact("kernelpulse.exe".into()), REASON_OWN);
                list.push(
                    Matcher::Exact("kernelpulse-collector.exe".into()),
                    REASON_OWN,
                );
            }
            Os::Linux => {
                list.pid1 = true;
                list.own_ancestors = true;
                for name in [
                    "Xorg",
                    "Xwayland",
                    "gnome-shell",
                    "kwin_wayland",
                    "kwin_x11",
                    "sway",
                    "lightdm",
                    "sddm",
                    "logind",
                    "systemd-logind",
                    "dbus-daemon",
                ] {
                    list.push(Matcher::Exact(name.into()), REASON_SYSTEM);
                }
                list.push(Matcher::Prefix("gdm".into()), REASON_SYSTEM);
                list.push(
                    Matcher::WithArg {
                        name: "systemd".into(),
                        arg: "--user".into(),
                    },
                    REASON_SYSTEM,
                );
                list.push(Matcher::Exact("kernelpulse".into()), REASON_OWN);
                list.push(Matcher::Exact("kernelpulse-collector".into()), REASON_OWN);
            }
        }
        list
    }

    fn push(&mut self, matcher: Matcher, reason_key: &'static str) {
        self.rules.push(Rule {
            matcher,
            reason_key,
        });
    }

    /// Also protects the processes called `name`.
    pub fn with_name(mut self, name: &str) -> Self {
        self.push(Matcher::Exact(name.to_string()), REASON_SYSTEM);
        self
    }

    /// Also protects the process `pid`.
    pub fn with_pid(mut self, pid: Pid) -> Self {
        self.pids.push(pid);
        self
    }
}

/// The parents of `own_pid`, nearest first (cycle-safe, bounded).
fn ancestors_of(own_pid: Pid, procs: &[ProcInfo]) -> HashSet<Pid> {
    let parent: HashMap<Pid, Option<Pid>> = procs.iter().map(|p| (p.pid, p.ppid)).collect();
    let mut out = HashSet::new();
    let mut current = own_pid;
    for _ in 0..MAX_ANCESTORS {
        let Some(Some(ppid)) = parent.get(&current).copied() else {
            break;
        };
        if ppid == 0 || !out.insert(ppid) {
            break;
        }
        current = ppid;
    }
    out
}

fn protection_with(
    target: &ProcTarget,
    cmd: &[String],
    list: &ProtectedList,
    own_pid: Pid,
    ancestors: &HashSet<Pid>,
) -> Protection {
    let protected = |reason_key| Protection::Protected { reason_key };
    if target.pid == own_pid {
        return protected(REASON_OWN);
    }
    if (list.pid1 && target.pid == 1) || list.pids.contains(&target.pid) {
        return protected(REASON_SYSTEM);
    }
    if let Some(rule) = list
        .rules
        .iter()
        .find(|r| r.matches(list.os, &target.name, cmd))
    {
        return protected(rule.reason_key);
    }
    if list.own_ancestors && ancestors.contains(&target.pid) {
        return protected(REASON_ANCESTOR);
    }
    Protection::None
}

/// Whether `target` is critical. `procs` is the list of processes the user sees: it gives the
/// parents of `own_pid` (the process of the interface) and the arguments of the target.
pub fn protection(
    target: &ProcTarget,
    procs: &[ProcInfo],
    list: &ProtectedList,
    own_pid: u32,
) -> Protection {
    let cmd = procs
        .iter()
        .find(|p| p.pid == target.pid)
        .map(|p| p.cmd.as_slice())
        .unwrap_or_default();
    protection_with(target, cmd, list, own_pid, &ancestors_of(own_pid, procs))
}

// ---------------------------------------------------------------------------------------------
// What an action reaches
// ---------------------------------------------------------------------------------------------

/// What an action would reach, and whether it needs the name typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The processes reached, in the order the action acts (descendants before their parent).
    pub members: Vec<ProcTarget>,
    /// [`Protection::Protected`] as soon as one member is protected.
    pub protection: Protection,
    /// The name to type to confirm when protected: the process, the root of the tree, or the
    /// name of the group.
    pub confirm_name: String,
}

/// The parent -> children links of a list of processes, built once so that many subtrees can be
/// walked without scanning the whole list each time.
pub struct ChildIndex<'a> {
    by_parent: HashMap<Pid, Vec<&'a ProcInfo>>,
}

impl<'a> ChildIndex<'a> {
    pub fn new(procs: &'a [ProcInfo]) -> Self {
        let mut by_parent: HashMap<Pid, Vec<&ProcInfo>> = HashMap::new();
        for p in procs {
            if let Some(parent) = p.ppid
                && p.pid != parent
            {
                by_parent.entry(parent).or_default().push(p);
            }
        }
        Self { by_parent }
    }

    /// Walks the subtree of `root` (descendants first, `root` last), skipping what `seen` holds
    /// and adding what it visits to `seen` and `out`.
    fn walk(&self, root: &ProcTarget, seen: &mut HashSet<Pid>, out: &mut Vec<ProcTarget>) {
        if !seen.insert(root.pid) {
            return;
        }
        // Post-order without recursion: (process, whether its children were queued already).
        let mut stack: Vec<(ProcTarget, bool)> = vec![(root.clone(), false)];
        while let Some((node, expanded)) = stack.pop() {
            if expanded {
                out.push(node);
                continue;
            }
            let kids: Vec<ProcTarget> = self
                .by_parent
                .get(&node.pid)
                .into_iter()
                .flatten()
                // A child cannot be older than its root: this drops a stale link to a reused PID.
                .filter(|c| c.start_time >= root.start_time)
                .filter(|c| seen.insert(c.pid))
                .map(|c| ProcTarget::from_proc(c))
                .collect();
            stack.push((node, true));
            for kid in kids.into_iter().rev() {
                stack.push((kid, false));
            }
        }
    }

    /// Processes of the subtree of `root`, descendants first and `root` last.
    pub fn subtree(&self, root: &ProcTarget) -> Vec<ProcTarget> {
        let mut out = Vec::new();
        self.walk(root, &mut HashSet::new(), &mut out);
        out
    }

    /// [`ChildIndex::group_tree`] without KernelPulse's own processes (the interface, the
    /// collector): what the confirmation, the send and the row counts all agree on.
    pub fn group_tree_foreign(
        &self,
        name: &str,
        procs: &[ProcInfo],
        os: Os,
        own_pid: Pid,
    ) -> Vec<ProcTarget> {
        let mut members = self.group_tree(name, procs);
        members.retain(|m| !is_own_process(m, os, own_pid));
        members
    }

    /// The union of every process called `name` and all their descendants, each process once,
    /// descendants before the process they descend from. KernelPulse's own processes are not
    /// left out here (see [`plan`]).
    pub fn group_tree(&self, name: &str, procs: &[ProcInfo]) -> Vec<ProcTarget> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for p in procs.iter().filter(|p| p.name == name) {
            self.walk(&ProcTarget::from_proc(p), &mut seen, &mut out);
        }
        out
    }
}

/// Processes of the subtree of `root`, descendants first and `root` last.
fn tree_members(root: &ProcTarget, procs: &[ProcInfo]) -> Vec<ProcTarget> {
    ChildIndex::new(procs).subtree(root)
}

/// Whether `m` is one of KernelPulse's own processes (the interface, or the collector by name):
/// never stopped from the interface, whatever is typed.
pub fn is_own_process(m: &ProcTarget, os: Os, own_pid: Pid) -> bool {
    m.pid == own_pid
        || ["kernelpulse", "kernelpulse-collector"].iter().any(|n| {
            same_name(os, n, &m.name)
                || (os == Os::Windows && same_name(os, &format!("{n}.exe"), &m.name))
        })
}

/// What `Scope::GroupTree` reaches for the program called `name`, without KernelPulse's own
/// processes. The single definition behind the confirmation window and the send.
fn group_tree_plan(name: &str, procs: &[ProcInfo], list: &ProtectedList, own_pid: Pid) -> Plan {
    let members = ChildIndex::new(procs).group_tree_foreign(name, procs, list.os, own_pid);
    plan_members(members, name.to_string(), procs, list, own_pid)
}

/// What `Scope::Group` reaches for the program called `name`, without KernelPulse's own
/// processes, like [`group_tree_plan`]: the confirmation and the send agree on it.
fn group_plan(name: &str, procs: &[ProcInfo], list: &ProtectedList, own_pid: Pid) -> Plan {
    let mut members = group_members(name, procs);
    members.retain(|m| !is_own_process(m, list.os, own_pid));
    plan_members(members, name.to_string(), procs, list, own_pid)
}

fn group_members(name: &str, procs: &[ProcInfo]) -> Vec<ProcTarget> {
    procs
        .iter()
        .filter(|p| p.name == name)
        .map(ProcTarget::from_proc)
        .collect()
}

fn plan_members(
    members: Vec<ProcTarget>,
    confirm_name: String,
    procs: &[ProcInfo],
    list: &ProtectedList,
    own_pid: Pid,
) -> Plan {
    let ancestors = ancestors_of(own_pid, procs);
    let by_pid: HashMap<Pid, &ProcInfo> = procs.iter().map(|p| (p.pid, p)).collect();
    let protection = members
        .iter()
        .map(|m| {
            let cmd = by_pid.get(&m.pid).map_or(&[][..], |p| p.cmd.as_slice());
            protection_with(m, cmd, list, own_pid, &ancestors)
        })
        .find(|p| matches!(p, Protection::Protected { .. }))
        .unwrap_or(Protection::None);
    Plan {
        members,
        protection,
        confirm_name,
    }
}

/// What an action on `target` would reach with the given `scope` (for [`Scope::Group`], the
/// group is the program named like `target`).
pub fn plan(
    scope: Scope,
    target: &ProcTarget,
    procs: &[ProcInfo],
    list: &ProtectedList,
    own_pid: u32,
) -> Plan {
    let members = match scope {
        Scope::Single => vec![target.clone()],
        Scope::Tree => tree_members(target, procs),
        Scope::Group => return group_plan(&target.name, procs, list, own_pid),
        Scope::GroupTree => return group_tree_plan(&target.name, procs, list, own_pid),
    };
    plan_members(members, target.name.clone(), procs, list, own_pid)
}

/// Passes when nothing is protected or when `typed` is exactly `expected` (case sensitive).
fn require_name(
    protection: Protection,
    expected: &str,
    typed: Option<&str>,
) -> Result<(), ActionError> {
    match protection {
        Protection::None => Ok(()),
        Protection::Protected { .. } if typed == Some(expected) => Ok(()),
        Protection::Protected { .. } => Err(ActionError::NeedsTypedName),
    }
}

// ---------------------------------------------------------------------------------------------
// Looking at the live system
// ---------------------------------------------------------------------------------------------

/// The processes that exist right now, with what is needed to recognise them (no metrics).
fn live_procs() -> Vec<ProcInfo> {
    let Ok(mut sys) = System::new() else {
        return Vec::new();
    };
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::OnlyIfNotSet),
    );
    sys.processes()
        .iter()
        .map(|(pid, p)| ProcInfo {
            pid: pid.as_u32(),
            ppid: p.parent().map(|pp| pp.as_u32()),
            name: p.name().to_string_lossy().into_owned(),
            exe: None,
            cmd: p
                .cmd()
                .iter()
                .map(|c| c.to_string_lossy().into_owned())
                .collect(),
            user: None,
            state: ProcState::Other,
            cpu: 0.0,
            mem: 0,
            vmem: 0,
            threads: None,
            read_bps: 0.0,
            write_bps: 0.0,
            start_time: p.start_time(),
            run_time: 0,
            nice: None,
        })
        .collect()
}

/// Start time and name of the process that holds `pid` right now.
fn live_process(pid: Pid) -> Option<(u64, String)> {
    let mut sys = System::new().ok()?;
    let spid = SPid::from_u32(pid);
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[spid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    sys.process(spid)
        .map(|p| (p.start_time(), p.name().to_string_lossy().into_owned()))
}

/// How many seconds two readings of the same process start time may differ.
///
/// On Linux the start time is `starttime / CLK_TCK + btime`, where `btime` (the boot time read
/// from `/proc/stat`) is derived from the wall clock. A reading taken by a long-lived `System`
/// and one taken by a fresh `System` therefore differ by whatever the clock drifted or was
/// stepped in between (NTP, resume from suspend), and by rounding. Windows reads the exact
/// creation time of the process: any difference there is a different process.
const START_TIME_SLACK_SECS: u64 = if cfg!(windows) { 0 } else { 10 };

/// Whether the start time `live` read now is the one that was `displayed`.
// The slack is 0 on Windows, where this reads as an equality.
#[allow(clippy::absurd_extreme_comparisons)]
fn same_start_time(displayed: u64, live: u64) -> bool {
    displayed.abs_diff(live) <= START_TIME_SLACK_SECS
}

/// Fails unless the process that holds `target.pid` is still the one that was displayed; gives
/// its current name.
fn check_identity(target: &ProcTarget, live: Option<(u64, String)>) -> Result<String, ActionError> {
    match live {
        None => Err(ActionError::ProcessGone),
        Some((start, _)) if !same_start_time(target.start_time, start) => {
            Err(ActionError::PidReused)
        }
        Some((_, name)) => Ok(name),
    }
}

fn deliver(pid: Pid, action: Action) -> Result<(), ActionError> {
    proc_ctl::send_signal(pid, action.signal()).map_err(ActionError::from)
}

// ---------------------------------------------------------------------------------------------
// Sending without the protection check (implementation detail)
// ---------------------------------------------------------------------------------------------

/// Delivers `action` to `target` if it is still the same process.
pub(crate) fn send(target: &ProcTarget, action: Action) -> Result<(), ActionError> {
    check_identity(target, live_process(target.pid))?;
    deliver(target.pid, action)
}

/// Delivers `action` to each member in order. A member that exited meanwhile is skipped (it
/// reached the goal); the others that refuse are listed in the report. Fails only when nothing
/// could be delivered at all.
fn send_members(members: &[ProcTarget], action: Action) -> Result<TreeReport, ActionError> {
    let mut report = TreeReport::default();
    for member in members {
        match send(member, action) {
            Ok(()) => report.sent.push(member.pid),
            Err(ActionError::ProcessGone) => {}
            Err(e) => report.failed.push((member.pid, e)),
        }
    }
    if report.sent.is_empty() {
        return Err(report
            .failed
            .into_iter()
            .next()
            .map_or(ActionError::ProcessGone, |(_, e)| e));
    }
    Ok(report)
}

/// `root` and its descendants, descendants first. Nothing is sent when `root` is not the
/// process that was displayed.
pub(crate) fn send_tree(
    root: &ProcTarget,
    action: Action,
    procs: &[ProcInfo],
) -> Result<TreeReport, ActionError> {
    check_identity(root, live_process(root.pid))?;
    send_members(&tree_members(root, procs), action)
}

// ---------------------------------------------------------------------------------------------
// Public, verified API
// ---------------------------------------------------------------------------------------------

/// Sends `action` to `target`, if the process that holds the PID is still the one the user saw
/// and, when it is protected, `typed_name` is exactly its name.
pub fn send_checked(
    target: &ProcTarget,
    action: Action,
    list: &ProtectedList,
    own_pid: u32,
    typed_name: Option<&str>,
) -> Result<(), ActionError> {
    let procs = live_procs();
    let live = procs
        .iter()
        .find(|p| p.pid == target.pid)
        .map(|p| (p.start_time, p.name.clone()));
    let name = check_identity(target, live)?;
    let live_target = ProcTarget {
        name: name.clone(),
        ..target.clone()
    };
    require_name(
        protection(&live_target, &procs, list, own_pid),
        &name,
        typed_name,
    )?;
    deliver(target.pid, action)
}

/// Sends `action` to `root` and all its descendants (descendants first, then `root`). When one
/// member is protected, `typed_name` must be exactly the name of `root`. Nothing is sent if
/// `root` is not the process that was displayed, or if the name is missing or wrong.
pub fn send_tree_checked(
    root: &ProcTarget,
    action: Action,
    procs: &[ProcInfo],
    list: &ProtectedList,
    own_pid: u32,
    typed_name: Option<&str>,
) -> Result<TreeReport, ActionError> {
    let plan = plan(Scope::Tree, root, procs, list, own_pid);
    require_name(plan.protection, &plan.confirm_name, typed_name)?;
    send_tree(root, action, procs)
}

/// Sends `action` to every process called `name`, except KernelPulse's own (the interface and
/// the collector, even with the name typed). When one of them is protected, `typed_name` must be
/// exactly `name`.
pub fn send_group_checked(
    name: &str,
    action: Action,
    procs: &[ProcInfo],
    list: &ProtectedList,
    own_pid: u32,
    typed_name: Option<&str>,
) -> Result<TreeReport, ActionError> {
    let plan = group_plan(name, procs, list, own_pid);
    require_name(plan.protection, name, typed_name)?;
    if plan.members.is_empty() {
        return Err(ActionError::Failed(
            "no process to act on (KernelPulse never stops its own processes)".to_string(),
        ));
    }
    send_members(&plan.members, action)
}

/// Sends `action` to every process called `name` and to all their descendants (whatever their
/// names), each process once. The protection is evaluated on the whole union: when any member is
/// protected, `typed_name` must be exactly `name`. KernelPulse's own processes (the interface and
/// the collector) are always left out, even with the name typed. Each member is checked against
/// the live process (PID and start time) before it receives the action.
pub fn send_group_tree_checked(
    name: &str,
    action: Action,
    procs: &[ProcInfo],
    list: &ProtectedList,
    own_pid: u32,
    typed_name: Option<&str>,
) -> Result<TreeReport, ActionError> {
    let plan = group_tree_plan(name, procs, list, own_pid);
    require_name(plan.protection, name, typed_name)?;
    if plan.members.is_empty() {
        return Err(ActionError::Failed(
            "no process to act on (KernelPulse never stops its own processes)".to_string(),
        ));
    }
    send_members(&plan.members, action)
}

/// Sets the priority of `target`, if the process that holds the PID is still the one the user
/// saw. The priority is a Unix `nice` value (-20 = highest priority, 19 = lowest); on Windows it
/// is converted to a priority class.
///
/// The protection list does not apply: a priority change loses nothing, unlike a stop.
pub fn set_priority(target: &ProcTarget, nice: i32) -> Result<(), ActionError> {
    check_identity(target, live_process(target.pid))?;
    proc_ctl::set_priority(target.pid, nice.clamp(-20, 19))
        .map_err(|e| ActionError::Failed(format!("{e:#}")))
}

pub fn get_priority(pid: Pid) -> Option<i32> {
    proc_ctl::get_priority(pid)
}

/// Documentation test `unchecked_send_not_exported`: the calls that do not verify the target
/// stay an implementation detail of this module.
///
/// ```compile_fail
/// use kernelpulse_core::actions::{send, send_tree, send_group};
/// ```
///
/// ```compile_fail
/// use kernelpulse_core::actions::send;
/// ```
///
/// The raw system call of the platform layer is not reachable from outside the crate either:
///
/// ```compile_fail
/// use kernelpulse_core::platform::proc_ctl::send_signal;
/// ```
///
/// While the verified variants are public:
///
/// ```
/// use kernelpulse_core::actions::{
///     send_checked, send_group_checked, send_group_tree_checked, send_tree_checked,
/// };
/// ```
#[cfg(doctest)]
mod unchecked_send_not_exported {}
