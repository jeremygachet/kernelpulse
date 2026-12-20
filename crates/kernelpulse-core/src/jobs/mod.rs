//! Types of the background tasks: what runs, when it may start, under which conditions, and
//! where it stands. A task is made of short steps with a resume point, so that it can be
//! suspended, resumed, cancelled or put off; the state machine and the host that run it are the
//! business of the collector (`machine` is the pure state machine, `store` the file `jobs.json`,
//! `work` what a task runs, `host` the list shared with the interface and the runner of the
//! collector loop). These types travel between the collector and the interface
//! (`ipc::Request::Jobs`) and are stored in `jobs.json`.

use serde::{Deserialize, Serialize};

pub mod host;
pub mod machine;
pub mod recurring;
pub mod store;
pub mod work;

pub use host::{JOB_STEP_BUDGET, JobHost, JobRunner};
pub use machine::{Environment, Event, Rules, UnknownSources, next};
pub use recurring::Recurring;
pub use store::{JobRecord, JobStore};
pub use work::{JobWork, StepOutcome, WorkFactory, WorkRegistry};

/// What a task runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobKind {
    /// Recomputes the usual ranges of the programs.
    BaselineRefresh,
    /// First pass over the whole history, for the memory trends.
    HistoryScan,
    /// An AI analysis put off by the user: it keeps the dossier the user saw. It runs in the
    /// interface, which keeps its own list: the job host refuses it, and it is not in the Diagnostic tab.
    ScheduledAnalysis,
}

impl JobKind {
    /// Catalog key of the name of the kind.
    pub fn label_key(&self) -> &'static str {
        match self {
            JobKind::BaselineRefresh => "jobs.kind.baseline_refresh",
            JobKind::HistoryScan => "jobs.kind.history_scan",
            JobKind::ScheduledAnalysis => "jobs.kind.scheduled_analysis",
        }
    }
}

/// When a task may start.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Trigger {
    Now,
    /// When the PC has not been used for a while.
    WhenIdle,
    /// At a time (Unix seconds).
    At(f64),
}

/// What must hold for a task to run; a task stops when one stops holding, and goes on when it
/// holds again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conditions {
    /// Only while plugged in.
    pub only_on_ac: bool,
    /// Only while the PC is idle.
    pub only_if_idle: bool,
}

/// Why a task waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaitReason {
    /// The PC is in use.
    NotIdle,
    OnBattery,
    /// The time of its trigger has not come.
    NotYet,
}

impl WaitReason {
    /// Catalog key of the reason.
    pub fn label_key(&self) -> &'static str {
        match self {
            WaitReason::NotIdle => "jobs.wait.not_idle",
            WaitReason::OnBattery => "jobs.wait.on_battery",
            WaitReason::NotYet => "jobs.wait.not_yet",
        }
    }
}

/// Where a task stands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum JobState {
    Scheduled,
    Waiting(WaitReason),
    Running,
    /// Stopped at its resume point, by the user.
    Suspended,
    Done,
    /// With the reason, as text.
    Failed(String),
    Cancelled,
}

impl JobState {
    /// Catalog key of the name of the state (the reason of a wait is `WaitReason::label_key`).
    pub fn label_key(&self) -> &'static str {
        match self {
            JobState::Scheduled => "jobs.state.scheduled",
            JobState::Waiting(_) => "jobs.state.waiting",
            JobState::Running => "jobs.state.running",
            JobState::Suspended => "jobs.state.suspended",
            JobState::Done => "jobs.state.done",
            JobState::Failed(_) => "jobs.state.failed",
            JobState::Cancelled => "jobs.state.cancelled",
        }
    }
}

/// One task, as the interface sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobInfo {
    pub id: u64,
    pub kind: JobKind,
    pub state: JobState,
    /// Steps done and steps in all, when the task knows them.
    pub progress: Option<(u64, u64)>,
    pub trigger: Trigger,
    pub conditions: Conditions,
    /// When it was created and last changed (Unix seconds).
    pub created: f64,
    pub updated: f64,
    /// The conditions of the task that this machine cannot check (the idle time, the power
    /// source): they hold nothing back, and the interface says so.
    #[serde(default)]
    pub unchecked: UnknownSources,
}

/// What the user asks of a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobAction {
    Suspend,
    Resume,
    Cancel,
}
