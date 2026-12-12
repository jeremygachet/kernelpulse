//! Actions on processes: signals, suspension, priority.

use anyhow::{Result, anyhow, bail};
use sysinfo::{Pid as SPid, ProcessRefreshKind, ProcessesToUpdate, Signal, System};

use crate::model::Pid;
use crate::platform::proc_ctl;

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
            Action::Terminate => Signal::Term,
            Action::Kill => Signal::Kill,
            Action::Suspend => Signal::Stop,
            Action::Resume => Signal::Continue,
            Action::Hangup => Signal::Hangup,
            Action::Interrupt => Signal::Interrupt,
        }
    }
}

pub fn send(pid: Pid, action: Action) -> Result<()> {
    let mut sys = System::new().map_err(|e| anyhow!("{e}"))?;
    let spid = SPid::from_u32(pid);
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[spid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    let proc_ = sys
        .process(spid)
        .ok_or_else(|| anyhow!("process {pid} not found"))?;
    match proc_.kill_with(action.signal()) {
        Some(true) => Ok(()),
        Some(false) => bail!("failed to send the signal: insufficient permissions?"),
        None if action == Action::Terminate => {
            // No SIGTERM on this platform: standard stop.
            if proc_.kill() {
                Ok(())
            } else {
                bail!("failed to stop the process: insufficient permissions?")
            }
        }
        None => bail!("'{}' is not supported on this platform", action.label_key()),
    }
}

/// Priority expressed as a Unix `nice` value (-20 = highest priority, 19 = lowest).
/// On Windows, it is converted to a priority class.
pub fn set_priority(pid: Pid, nice: i32) -> Result<()> {
    proc_ctl::set_priority(pid, nice.clamp(-20, 19))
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
/// While the verified variants are public:
///
/// ```
/// use kernelpulse_core::actions::{send_checked, send_group_checked, send_tree_checked};
/// ```
#[cfg(doctest)]
mod unchecked_send_not_exported {}
