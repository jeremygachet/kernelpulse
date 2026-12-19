//! The background tasks on the collector loop.

use std::time::Duration;

/// Longest a step of a task works before it gives the loop back.
pub const JOB_STEP_BUDGET: Duration = Duration::from_millis(50);
