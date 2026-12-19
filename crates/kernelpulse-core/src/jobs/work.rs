//! What a task does: short steps with a resume point. The host asks for one step at a time,
//! each within a time budget, and never holds a lock while the step runs.

use std::time::Duration;

use crate::jobs::JobKind;

/// What a step left to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepOutcome {
    /// More steps follow; the steps done and the steps in all, when the work knows them.
    More { progress: Option<(u64, u64)> },
    /// The work is over.
    Done,
}

/// The work of one task.
pub trait JobWork: Send {
    /// Works for at most about `budget`, then returns. A step must leave the work in a state
    /// it can be resumed from.
    fn step(&mut self, budget: Duration) -> anyhow::Result<StepOutcome>;

    /// The resume point, as text: after a restart the work is built again from it.
    fn checkpoint(&self) -> String;
}

/// Builds the work of a task from its resume point (empty for a task that never ran).
pub type WorkFactory = Box<dyn Fn(&str) -> anyhow::Result<Box<dyn JobWork>> + Send + Sync>;

/// The factories of the works the collector can run, by kind of task.
#[derive(Default)]
pub struct WorkRegistry {
    entries: Vec<(JobKind, WorkFactory)>,
}

impl WorkRegistry {
    /// Sets the factory of `kind`, replacing the one there was.
    pub fn register(&mut self, kind: JobKind, factory: WorkFactory) {
        self.entries.retain(|(k, _)| *k != kind);
        self.entries.push((kind, factory));
    }

    /// The work of `kind` from `checkpoint`; `None` when nothing is registered for that kind.
    pub fn create(
        &self,
        kind: JobKind,
        checkpoint: &str,
    ) -> Option<anyhow::Result<Box<dyn JobWork>>> {
        self.entries
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, factory)| factory(checkpoint))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Nothing;

    impl JobWork for Nothing {
        fn step(&mut self, _budget: Duration) -> anyhow::Result<StepOutcome> {
            Ok(StepOutcome::Done)
        }

        fn checkpoint(&self) -> String {
            "end".into()
        }
    }

    #[test]
    fn the_registry_builds_the_work_of_a_registered_kind_only() {
        let mut registry = WorkRegistry::default();
        assert!(registry.create(JobKind::HistoryScan, "").is_none());
        registry.register(JobKind::HistoryScan, Box::new(|_| Ok(Box::new(Nothing))));
        let work = registry.create(JobKind::HistoryScan, "").unwrap().unwrap();
        assert_eq!(work.checkpoint(), "end");
        assert!(registry.create(JobKind::BaselineRefresh, "").is_none());
    }

    #[test]
    fn registering_a_kind_again_replaces_its_factory_and_the_checkpoint_is_passed() {
        let mut registry = WorkRegistry::default();
        registry.register(JobKind::HistoryScan, Box::new(|_| anyhow::bail!("old")));
        registry.register(
            JobKind::HistoryScan,
            Box::new(|cp| {
                assert_eq!(cp, "day=3");
                Ok(Box::new(Nothing))
            }),
        );
        assert!(
            registry
                .create(JobKind::HistoryScan, "day=3")
                .unwrap()
                .is_ok()
        );
    }
}
