//! A task the host creates by itself at a regular pace (the rebuild of the usual ranges): it
//! shows in the list like any other, so that the user can suspend or cancel it.

use crate::jobs::host::JobHost;
use crate::jobs::{Conditions, JobKind, Trigger};

/// When to create the next task of one kind.
#[derive(Debug, Clone)]
pub struct Recurring {
    kind: JobKind,
    first_delay_secs: f64,
    every_secs: f64,
    /// Time (Unix seconds) from which the next task may be created.
    next: Option<f64>,
}

impl Recurring {
    pub fn new(kind: JobKind, first_delay_secs: f64, every_secs: f64) -> Self {
        Self {
            kind,
            first_delay_secs,
            every_secs,
            next: None,
        }
    }

    /// One look at the clock. Creates the task when it is due and none of its kind is still
    /// there (one the user suspended counts: it is not over), and says which. Nothing is created
    /// while the analysis is off (`enabled` false), and switching it on starts the count again
    /// as at launch.
    pub fn tick(&mut self, host: &JobHost, now: f64, enabled: bool) -> Option<u64> {
        if !enabled {
            self.next = None;
            return None;
        }
        let due = *self.next.get_or_insert(now + self.first_delay_secs);
        if now < due {
            return None;
        }
        self.next = Some(now + self.every_secs);
        if host.has_live_job(self.kind) {
            return None;
        }
        host.submit(self.kind, Trigger::Now, Conditions::default(), now)
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_the_host_refuses_creates_nothing() {
        let host = JobHost::new();
        let mut every = Recurring::new(JobKind::ScheduledAnalysis, 0.0, 10.0);
        assert_eq!(every.tick(&host, 100.0, true), None);
        assert!(!host.has_live_jobs());
    }
}
