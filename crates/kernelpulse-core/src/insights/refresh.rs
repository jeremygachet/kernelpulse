//! The rebuild of the usual ranges as a task of the job host: it is created about once an hour,
//! shows in the list of background tasks, can be suspended, obeys the conditions, and the set the
//! analyzers read is replaced only by a build that is done.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;

use super::baseline::{BaselineBuilder, SharedBaseline, StepOutcome as BuildOutcome};
use crate::history::store::Store;
use crate::jobs::{JobKind, JobWork, Recurring, StepOutcome, WorkFactory};

/// First task this long after the start, not during the startup burst.
const FIRST_BUILD_DELAY_SECS: f64 = 60.0;
/// A task is created at most this often.
const BUILD_EVERY_SECS: f64 = 3_600.0;
/// Work given to the build in one step: a few of these a build, each well under the 50 ms the
/// collector may keep the thread for.
const BUILD_STEP: Duration = Duration::from_millis(25);

/// When the host creates the task that rebuilds the usual ranges.
pub fn baseline_schedule() -> Recurring {
    Recurring::new(
        JobKind::BaselineRefresh,
        FIRST_BUILD_DELAY_SECS,
        BUILD_EVERY_SECS,
    )
}

/// The work of the task: one build of the usual ranges, read from its own read-only view of the
/// history. A build is cheap to start again, so its resume point is only a note.
pub struct BaselineWork {
    store: Store,
    builder: BaselineBuilder,
    target: SharedBaseline,
    steps: u32,
}

impl BaselineWork {
    pub fn new(store: Store, target: SharedBaseline) -> Self {
        Self {
            store,
            builder: BaselineBuilder::new(),
            target,
            steps: 0,
        }
    }
}

impl JobWork for BaselineWork {
    fn step(&mut self, budget: Duration) -> Result<StepOutcome> {
        self.steps += 1;
        match self.builder.step(&self.store, budget.min(BUILD_STEP))? {
            BuildOutcome::More => Ok(StepOutcome::More { progress: None }),
            BuildOutcome::Done => {
                let set = std::mem::take(&mut self.builder).finish();
                self.target.set(Arc::new(set));
                Ok(StepOutcome::Done)
            }
        }
    }

    fn checkpoint(&self) -> String {
        format!("step {}", self.steps)
    }
}

/// The factory of the work of the task, for the registry of the host: whatever the resume point
/// says, the build starts again from the beginning.
pub fn baseline_work_factory(db_path: PathBuf, target: SharedBaseline) -> WorkFactory {
    Box::new(move |_checkpoint| {
        let store = Store::open_read_only(&db_path)?;
        Ok(Box::new(BaselineWork::new(store, target.clone())))
    })
}
