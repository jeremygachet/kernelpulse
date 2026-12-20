//! The background tasks on the collector loop.
//!
//! No thread of their own: the loop that already wakes every 250 ms to look at the shutdown flag
//! gives one step to the task that runs, then sleeps (see `run::wait_for`). A step works for at
//! most [`JOB_STEP_BUDGET`], so a running task takes at most a sixth of one core, at the
//! background priority the whole collector already runs at; without a task a turn is a lock
//! and an empty list.

use std::sync::Arc;

use kernelpulse_core::jobs::{Environment, JobHost, JobKind, JobRunner, WorkFactory, WorkRegistry};
use kernelpulse_core::model::now_ts;

pub use kernelpulse_core::jobs::JOB_STEP_BUDGET;

/// The runner of the collector and where it reads the machine from.
pub struct JobDriver {
    runner: JobRunner,
    environment: Box<dyn Fn() -> Environment + Send>,
}

impl JobDriver {
    /// A driver on the real machine. A kind of task runs only when its work is registered: the
    /// collector registers the one of the usual ranges; the scan of the history has none and
    /// is never created.
    pub fn new(host: Arc<JobHost>) -> Self {
        Self {
            runner: JobRunner::new(host, WorkRegistry::default()),
            environment: Box::new(|| Environment::current(now_ts())),
        }
    }

    pub fn register(&mut self, kind: JobKind, factory: WorkFactory) {
        self.runner.registry_mut().register(kind, factory);
    }

    pub fn set_environment(&mut self, source: impl Fn() -> Environment + Send + 'static) {
        self.environment = Box::new(source);
    }

    /// One turn: true when a step ran. The machine is read only when a task is not over.
    pub fn advance(&mut self, enabled: bool) -> bool {
        self.runner
            .advance(enabled, &*self.environment, JOB_STEP_BUDGET)
    }

    /// Writes the tasks (the collector stops).
    pub fn stop(&mut self) {
        self.runner.stop();
    }
}
