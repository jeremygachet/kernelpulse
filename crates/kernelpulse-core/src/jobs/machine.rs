//! The state machine of a task: a pure function from a state and an event to the next state.
//! It reads the machine only through an [`Environment`] handed to it, so that every transition
//! is tested with a made-up clock, idle time and power source.

use serde::{Deserialize, Serialize};

use crate::jobs::{Conditions, JobAction, JobInfo, JobState, Trigger, WaitReason};

/// The PC counts as idle after this long without keyboard or mouse input.
pub const IDLE_AFTER_SECS: f64 = 60.0;

/// What the machine looks like at one moment. A source that cannot be read is `None`: it never
/// blocks a task (a task that waited for a source nobody can read would never run), see
/// [`unknown_sources`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Environment {
    /// Seconds since the last input, if known.
    pub idle_secs: Option<f64>,
    /// Whether the PC runs on its battery, if known.
    pub on_battery: Option<bool>,
    /// Unix seconds.
    pub now: f64,
}

impl Environment {
    /// The real machine, now.
    pub fn current(now: f64) -> Self {
        Self {
            idle_secs: crate::platform::idle::idle_seconds(),
            on_battery: crate::platform::power::on_battery(),
            now,
        }
    }
}

/// When a task may start and what must hold while it runs: the part of a task that decides
/// its state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rules {
    pub trigger: Trigger,
    pub conditions: Conditions,
}

impl Rules {
    pub fn of(info: &JobInfo) -> Self {
        Self {
            trigger: info.trigger,
            conditions: info.conditions,
        }
    }
}

/// What happens to a task.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Time passes: the conditions are looked at again.
    Tick,
    /// The user asks.
    Action(JobAction),
    /// The work ran to its end.
    Finished,
    /// The work failed, with the reason.
    Failed(String),
    /// Back to the plan: the collector restarted, or the tasks were switched off. A task that
    /// ran starts again from its resume point once the conditions hold.
    Reset,
}

/// The sources a task depends on that cannot be read now: the task runs anyway, and says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UnknownSources {
    pub idle: bool,
    pub power: bool,
}

/// The state after `event`. A finished task (done, failed, cancelled) never changes.
pub fn next(state: &JobState, rules: &Rules, event: &Event, env: &Environment) -> JobState {
    if is_over(state) {
        return state.clone();
    }
    match event {
        Event::Action(JobAction::Cancel) => JobState::Cancelled,
        Event::Action(JobAction::Suspend) => JobState::Suspended,
        Event::Action(JobAction::Resume) if *state == JobState::Suspended => JobState::Scheduled,
        Event::Action(JobAction::Resume) => state.clone(),
        // A suspended task waits for the user, whatever the conditions say.
        Event::Tick if *state == JobState::Suspended => JobState::Suspended,
        Event::Tick => match blocked_by(rules, env, *state != JobState::Running) {
            Some(reason) => JobState::Waiting(reason),
            None => JobState::Running,
        },
        Event::Finished => JobState::Done,
        Event::Failed(reason) => JobState::Failed(reason.clone()),
        Event::Reset if *state == JobState::Running => JobState::Scheduled,
        Event::Reset => state.clone(),
    }
}

/// True for a task that will not change any more: done, failed or cancelled.
pub fn is_over(state: &JobState) -> bool {
    matches!(
        state,
        JobState::Done | JobState::Failed(_) | JobState::Cancelled
    )
}

/// What keeps a task from running at `env`. The trigger only gates the start (`starting`): a
/// task that began on an idle PC goes on when the user comes back, unless it also has the
/// condition "only if idle".
pub fn blocked_by(rules: &Rules, env: &Environment, starting: bool) -> Option<WaitReason> {
    if starting
        && let Trigger::At(at) = rules.trigger
        && env.now < at
    {
        return Some(WaitReason::NotYet);
    }
    if rules.conditions.only_on_ac && env.on_battery == Some(true) {
        return Some(WaitReason::OnBattery);
    }
    let needs_idle =
        rules.conditions.only_if_idle || (starting && rules.trigger == Trigger::WhenIdle);
    if needs_idle && env.idle_secs.is_some_and(|secs| secs < IDLE_AFTER_SECS) {
        return Some(WaitReason::NotIdle);
    }
    None
}

/// The sources the rules depend on that `env` does not know.
pub fn unknown_sources(rules: &Rules, env: &Environment) -> UnknownSources {
    let needs_idle = rules.conditions.only_if_idle || rules.trigger == Trigger::WhenIdle;
    UnknownSources {
        idle: needs_idle && env.idle_secs.is_none(),
        power: rules.conditions.only_on_ac && env.on_battery.is_none(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: f64 = 1_700_000_000.0;

    fn env(idle: Option<f64>, battery: Option<bool>) -> Environment {
        Environment {
            idle_secs: idle,
            on_battery: battery,
            now: NOW,
        }
    }

    fn quiet() -> Environment {
        env(Some(0.0), Some(false))
    }

    fn rules(trigger: Trigger, only_on_ac: bool, only_if_idle: bool) -> Rules {
        Rules {
            trigger,
            conditions: Conditions {
                only_on_ac,
                only_if_idle,
            },
        }
    }

    fn now_rules() -> Rules {
        rules(Trigger::Now, false, false)
    }

    fn step(state: &JobState, r: &Rules, event: Event, e: &Environment) -> JobState {
        next(state, r, &event, e)
    }

    #[test]
    fn a_task_without_conditions_starts_at_the_first_tick() {
        let s = step(&JobState::Scheduled, &now_rules(), Event::Tick, &quiet());
        assert_eq!(s, JobState::Running);
    }

    #[test]
    fn a_task_at_a_time_waits_until_that_time() {
        let r = rules(Trigger::At(NOW + 60.0), false, false);
        let s = step(&JobState::Scheduled, &r, Event::Tick, &quiet());
        assert_eq!(s, JobState::Waiting(WaitReason::NotYet));
        let later = Environment {
            now: NOW + 60.0,
            ..quiet()
        };
        assert_eq!(
            step(
                &JobState::Waiting(WaitReason::NotYet),
                &r,
                Event::Tick,
                &later
            ),
            JobState::Running
        );
    }

    #[test]
    fn a_task_when_idle_starts_only_on_an_idle_pc() {
        let r = rules(Trigger::WhenIdle, false, false);
        let busy = env(Some(5.0), Some(false));
        let idle = env(Some(IDLE_AFTER_SECS), Some(false));
        let waiting = step(&JobState::Scheduled, &r, Event::Tick, &busy);
        assert_eq!(waiting, JobState::Waiting(WaitReason::NotIdle));
        assert_eq!(step(&waiting, &r, Event::Tick, &idle), JobState::Running);
    }

    #[test]
    fn the_idle_trigger_gates_the_start_only() {
        let r = rules(Trigger::WhenIdle, false, false);
        let busy = env(Some(2.0), Some(false));
        // It started while the PC was idle; the user comes back: it goes on.
        assert_eq!(
            step(&JobState::Running, &r, Event::Tick, &busy),
            JobState::Running
        );
    }

    #[test]
    fn the_idle_condition_stops_a_running_task_and_resumes_it_by_itself() {
        let r = rules(Trigger::Now, false, true);
        let busy = env(Some(2.0), Some(false));
        let idle = env(Some(300.0), Some(false));
        let stopped = step(&JobState::Running, &r, Event::Tick, &busy);
        assert_eq!(stopped, JobState::Waiting(WaitReason::NotIdle));
        assert_eq!(step(&stopped, &r, Event::Tick, &idle), JobState::Running);
    }

    #[test]
    fn the_ac_condition_stops_a_task_on_battery_and_resumes_it_when_plugged() {
        let r = rules(Trigger::Now, true, false);
        let battery = env(Some(0.0), Some(true));
        let stopped = step(&JobState::Running, &r, Event::Tick, &battery);
        assert_eq!(stopped, JobState::Waiting(WaitReason::OnBattery));
        assert_eq!(step(&stopped, &r, Event::Tick, &quiet()), JobState::Running);
    }

    #[test]
    fn an_unknown_source_does_not_block() {
        let r = rules(Trigger::WhenIdle, true, true);
        let unknown = env(None, None);
        assert_eq!(
            step(&JobState::Scheduled, &r, Event::Tick, &unknown),
            JobState::Running
        );
        assert_eq!(
            unknown_sources(&r, &unknown),
            UnknownSources {
                idle: true,
                power: true
            }
        );
        // A source nobody asks for is not reported.
        assert_eq!(
            unknown_sources(&now_rules(), &unknown),
            UnknownSources::default()
        );
        assert_eq!(unknown_sources(&r, &quiet()), UnknownSources::default());
    }

    #[test]
    fn the_first_blocking_reason_is_told() {
        let r = rules(Trigger::At(NOW + 10.0), true, true);
        let e = env(Some(1.0), Some(true));
        assert_eq!(blocked_by(&r, &e, true), Some(WaitReason::NotYet));
        let r = rules(Trigger::Now, true, true);
        assert_eq!(blocked_by(&r, &e, true), Some(WaitReason::OnBattery));
    }

    #[test]
    fn suspend_and_resume_by_the_user() {
        let r = now_rules();
        for from in [
            JobState::Scheduled,
            JobState::Waiting(WaitReason::NotIdle),
            JobState::Running,
        ] {
            let s = step(&from, &r, Event::Action(JobAction::Suspend), &quiet());
            assert_eq!(s, JobState::Suspended, "from {from:?}");
        }
        // A suspended task does not start by itself, whatever the conditions say.
        assert_eq!(
            step(&JobState::Suspended, &r, Event::Tick, &quiet()),
            JobState::Suspended
        );
        // Resumed, it is looked at again (the next tick starts it or makes it wait).
        assert_eq!(
            step(
                &JobState::Suspended,
                &r,
                Event::Action(JobAction::Resume),
                &quiet()
            ),
            JobState::Scheduled
        );
        // Resume on a task that is not suspended changes nothing.
        assert_eq!(
            step(
                &JobState::Running,
                &r,
                Event::Action(JobAction::Resume),
                &quiet()
            ),
            JobState::Running
        );
    }

    #[test]
    fn cancel_from_any_live_state() {
        for from in [
            JobState::Scheduled,
            JobState::Waiting(WaitReason::OnBattery),
            JobState::Running,
            JobState::Suspended,
        ] {
            let s = step(
                &from,
                &now_rules(),
                Event::Action(JobAction::Cancel),
                &quiet(),
            );
            assert_eq!(s, JobState::Cancelled, "from {from:?}");
        }
    }

    #[test]
    fn a_finished_task_never_changes() {
        let all = [
            Event::Tick,
            Event::Action(JobAction::Suspend),
            Event::Action(JobAction::Resume),
            Event::Action(JobAction::Cancel),
            Event::Finished,
            Event::Failed("late".into()),
            Event::Reset,
        ];
        for done in [
            JobState::Done,
            JobState::Failed("boom".into()),
            JobState::Cancelled,
        ] {
            for event in &all {
                assert_eq!(
                    step(&done, &now_rules(), event.clone(), &quiet()),
                    done,
                    "{done:?} after {event:?}"
                );
            }
        }
    }

    #[test]
    fn finished_and_failed_end_the_task() {
        let r = now_rules();
        assert_eq!(
            step(&JobState::Running, &r, Event::Finished, &quiet()),
            JobState::Done
        );
        assert_eq!(
            step(
                &JobState::Running,
                &r,
                Event::Failed("disk".into()),
                &quiet()
            ),
            JobState::Failed("disk".into())
        );
        // The work ended while the user suspended it: it is done all the same.
        assert_eq!(
            step(&JobState::Suspended, &r, Event::Finished, &quiet()),
            JobState::Done
        );
    }

    #[test]
    fn reset_puts_a_running_task_back_in_the_plan_and_touches_nothing_else() {
        let r = now_rules();
        assert_eq!(
            step(&JobState::Running, &r, Event::Reset, &quiet()),
            JobState::Scheduled
        );
        assert_eq!(
            step(&JobState::Suspended, &r, Event::Reset, &quiet()),
            JobState::Suspended
        );
        assert_eq!(
            step(
                &JobState::Waiting(WaitReason::NotIdle),
                &r,
                Event::Reset,
                &quiet()
            ),
            JobState::Waiting(WaitReason::NotIdle)
        );
    }
}
