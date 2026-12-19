//! When and how the collector rebuilds the usual ranges: one build an hour at most, a few
//! milliseconds of work per cycle, and the set it has is replaced only by a finished build.

use std::time::Duration;

use super::baseline::{BaselineBuilder, BaselineSet, StepOutcome};
use crate::history::store::Store;

/// First build this long after the start, not during the startup burst.
const FIRST_BUILD_DELAY_SECS: f64 = 60.0;
/// A build starts at most this often.
const BUILD_EVERY_SECS: f64 = 3_600.0;

/// The build of the usual ranges the collector keeps going, a step per cycle.
#[derive(Debug, Default)]
pub struct BaselineRefresh {
    builder: Option<BaselineBuilder>,
    /// Time (Unix seconds) from which the next build may start.
    next_start: Option<f64>,
}

impl BaselineRefresh {
    pub fn new() -> Self {
        Self::default()
    }

    /// One cycle: starts a build when one is due, gives it a step of at most `budget`, and
    /// returns the set when that step finished it. Nothing runs, and a build under way is
    /// dropped, while the analysis is off (`enabled` false). A build that fails is dropped and
    /// the previous set stays: the next one starts an hour after the failed one did.
    pub fn tick(
        &mut self,
        store: &Store,
        now: f64,
        enabled: bool,
        budget: Duration,
    ) -> Option<BaselineSet> {
        if !enabled {
            *self = Self::default();
            return None;
        }
        if self.builder.is_none() {
            let due = *self.next_start.get_or_insert(now + FIRST_BUILD_DELAY_SECS);
            if now < due {
                return None;
            }
            self.builder = Some(BaselineBuilder::new());
            self.next_start = Some(now + BUILD_EVERY_SECS);
        }
        let builder = self.builder.as_mut()?;
        match builder.step(store, budget) {
            Ok(StepOutcome::More) => None,
            Ok(StepOutcome::Done) => self.builder.take().map(BaselineBuilder::finish),
            Err(e) => {
                log::warn!("the usual ranges could not be built: {e:#}");
                self.builder = None;
                None
            }
        }
    }
}
