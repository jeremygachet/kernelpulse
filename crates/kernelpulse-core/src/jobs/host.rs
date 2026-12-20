//! The host of the tasks: what the collector runs them with.
//!
//! Two halves share one list. [`JobHost`] is the list itself, behind one mutex, which the IPC
//! threads (list, suspend, resume, cancel) and the collector loop (plan, record) both take for
//! a few instructions at a time. [`JobRunner`] belongs to the collector loop alone: it owns the
//! work being run and calls its steps *without* the mutex, so a user who suspends or cancels a
//! task never waits for a step, and a step never waits for the user.
//!
//! The runner and the interface only meet through the list: the interface changes a state, the
//! runner looks at the states before each step and after it, and drops the work of a task that
//! is not running any more (its resume point is already in the list).

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::ipc::server::JobsAccess;
use crate::jobs::machine::{Environment, Event, Rules, is_over, next, unknown_sources};
use crate::jobs::store::{self, JobStore};
use crate::jobs::work::{JobWork, StepOutcome, WorkRegistry};
use crate::jobs::{Conditions, JobAction, JobInfo, JobKind, JobState, Trigger};
use crate::model::now_ts;

/// Longest a step of a task works before it gives the loop back.
pub const JOB_STEP_BUDGET: Duration = Duration::from_millis(50);

/// Progress and resume points are written to disk at most this often; a change of state is
/// written at once.
const SOFT_WRITE_EVERY: Duration = Duration::from_secs(5);

/// Why a task of a kind with no work cannot run.
pub const NO_WORKER: &str = "no worker for this kind";
/// What a task that failed says: the detail goes to the log (it can hold paths), never to the
/// list, which the interface shows and the file keeps.
pub const STEP_FAILED: &str = "the task failed; the details are in the log";
/// What a task that panicked says.
pub const PANICKED: &str = "the task stopped unexpectedly; the details are in the log";
/// A failing write of the list is tried again at most this often.
const WRITE_RETRY_EVERY: Duration = Duration::from_secs(30);
/// Why the host refuses a scheduled analysis.
pub const GUI_ONLY: &str = "a scheduled analysis runs in the interface, not in the collector";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Dirty {
    Clean,
    /// Progress or resume point: may wait for [`SOFT_WRITE_EVERY`].
    Soft,
    /// A state changed or a task was added.
    Hard,
}

struct Inner {
    store: JobStore,
    path: Option<PathBuf>,
    /// False when the file could not be read nor put aside: it is not written over.
    writable: bool,
    dirty: Dirty,
    last_write: Option<Instant>,
    /// The last write failed (said once in the log until one works).
    failing: bool,
    /// When the last write failed.
    last_failure: Option<Instant>,
}

/// The tasks of the collector, shared with the IPC threads.
pub struct JobHost {
    inner: Mutex<Inner>,
}

/// The task the runner is to run now.
#[derive(Debug, Clone, PartialEq)]
struct Plan {
    id: u64,
    kind: JobKind,
    checkpoint: String,
}

impl Default for JobHost {
    fn default() -> Self {
        Self::new()
    }
}

impl JobHost {
    /// A host that keeps its tasks in memory only, until [`JobHost::attach`].
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner {
                store: JobStore::default(),
                path: None,
                writable: true,
                dirty: Dirty::Clean,
                last_write: None,
                failing: false,
                last_failure: None,
            }),
        }
    }

    /// Keeps the tasks in the file at `path`: reads them, puts the ones that were running at
    /// the last stop back in the plan (they go on from their resume point), and writes from
    /// now on. Only the collector that stays calls it, never a `--once` run next to it.
    pub fn attach(&self, path: PathBuf, now: f64) {
        let opened = store::open(&path);
        for note in &opened.notes {
            log::warn!("{note}");
        }
        let mut inner = self.lock();
        inner.store = opened.store;
        inner.writable = opened.writable;
        inner.path = Some(path);
        let env = Environment {
            idle_secs: None,
            on_battery: None,
            now,
        };
        for record in &mut inner.store.records {
            let info = &mut record.info;
            let rules = Rules::of(info);
            let mut state = next(&info.state, &rules, &Event::Reset, &env);
            if info.kind == JobKind::ScheduledAnalysis && !is_over(&state) {
                state = JobState::Failed(GUI_ONLY.to_string());
            }
            if state != info.state {
                info.state = state;
                info.updated = now;
            }
        }
        inner.store.prune(now);
        inner.dirty = Dirty::Hard;
    }

    /// Adds a task. A scheduled analysis is refused: it runs in the interface.
    pub fn submit(
        &self,
        kind: JobKind,
        trigger: Trigger,
        conditions: Conditions,
        now: f64,
    ) -> Result<u64, String> {
        if kind == JobKind::ScheduledAnalysis {
            return Err(GUI_ONLY.to_string());
        }
        let mut inner = self.lock();
        let id = inner.store.add(kind, trigger, conditions, now);
        inner.dirty = Dirty::Hard;
        Ok(id)
    }

    /// True while a task is not over: the runner has something to look at.
    pub fn has_live_jobs(&self) -> bool {
        self.lock()
            .store
            .records
            .iter()
            .any(|r| !is_over(&r.info.state))
    }

    /// True while a task of `kind` is not over (a suspended one counts).
    pub fn has_live_job(&self, kind: JobKind) -> bool {
        self.lock()
            .store
            .records
            .iter()
            .any(|r| r.info.kind == kind && !is_over(&r.info.state))
    }

    /// Writes the list when it changed: at once for a state, at most every few seconds for
    /// progress; `force` writes whatever is waiting. A failure keeps the change for the next
    /// call.
    pub fn persist(&self, force: bool) {
        self.persist_at(force, Instant::now());
    }

    /// [`JobHost::persist`] with the clock given (tests).
    fn persist_at(&self, force: bool, now: Instant) {
        let (path, text, was) = {
            let mut inner = self.lock();
            // A write that failed waits before it is tried again, even for a state change:
            // the disk is not asked every turn of the loop.
            if !force
                && inner
                    .last_failure
                    .is_some_and(|at| now.saturating_duration_since(at) < WRITE_RETRY_EVERY)
            {
                return;
            }
            let due = match inner.dirty {
                Dirty::Clean => false,
                Dirty::Hard => true,
                Dirty::Soft => {
                    force
                        || inner
                            .last_write
                            .is_none_or(|at| now.saturating_duration_since(at) >= SOFT_WRITE_EVERY)
                }
            };
            let Some(path) = inner.path.clone().filter(|_| due && inner.writable) else {
                return;
            };
            let was = std::mem::replace(&mut inner.dirty, Dirty::Clean);
            (path, inner.store.to_text(), was)
        };
        // The file is written without the list: the interface is never made to wait for the disk.
        let outcome = store::write(&path, &text);
        let mut inner = self.lock();
        match outcome {
            Ok(()) => {
                inner.last_write = Some(now);
                inner.last_failure = None;
                if std::mem::replace(&mut inner.failing, false) {
                    log::info!("{} is written again", path.display());
                }
            }
            Err(e) => {
                inner.dirty = inner.dirty.max(was);
                inner.last_failure = Some(now);
                if !std::mem::replace(&mut inner.failing, true) {
                    log::warn!("cannot write {}: {e}", path.display());
                }
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Looks at every task against `env`, lets at most one of them run, and says which.
    fn plan(&self, env: &Environment) -> Option<Plan> {
        let mut inner = self.lock();
        let mut running = None;
        // The task that runs is looked at first: when it must stop, its place is free for the
        // next one in the same turn.
        let current = inner
            .store
            .records
            .iter()
            .position(|r| r.info.state == JobState::Running);
        let order = current
            .into_iter()
            .chain((0..inner.store.records.len()).filter(|i| Some(*i) != current));
        let order: Vec<usize> = order.collect();
        for i in order {
            let inner = &mut *inner;
            let record = &mut inner.store.records[i];
            if is_over(&record.info.state) {
                continue;
            }
            let rules = Rules::of(&record.info);
            let was_running = record.info.state == JobState::Running;
            let unknown = unknown_sources(&rules, env);
            if unknown != record.info.unchecked {
                record.info.unchecked = unknown;
                inner.dirty = inner.dirty.max(Dirty::Soft);
            }
            let mut state = next(&record.info.state, &rules, &Event::Tick, env);
            if state == JobState::Running {
                if running.is_some() {
                    // Another task has the turn: this one is in the queue.
                    state = JobState::Scheduled;
                } else {
                    running = Some(Plan {
                        id: record.info.id,
                        kind: record.info.kind,
                        checkpoint: record.checkpoint.clone(),
                    });
                    if !was_running && (unknown.idle || unknown.power) {
                        log::info!(
                            "task {} runs although the {} cannot be read on this machine",
                            record.info.id,
                            match (unknown.idle, unknown.power) {
                                (true, true) => "idle time and the power source",
                                (true, false) => "idle time",
                                _ => "power source",
                            }
                        );
                    }
                }
            }
            if state != record.info.state {
                record.info.state = state;
                record.info.updated = env.now;
                inner.dirty = Dirty::Hard;
            }
        }
        running
    }

    /// Records what a step did. False when the task is not running any more (the user
    /// suspended or cancelled it meanwhile): the runner then drops the work.
    fn finish_step(
        &self,
        id: u64,
        outcome: Result<StepOutcome, String>,
        checkpoint: String,
        now: f64,
    ) -> bool {
        let mut inner = self.lock();
        let inner = &mut *inner;
        let Some(record) = inner.store.find_mut(id) else {
            return false;
        };
        if is_over(&record.info.state) {
            return false;
        }
        let was_running = record.info.state == JobState::Running;
        // The resume point is kept whatever became of the state meanwhile: a task suspended
        // during its step goes on from where this step ended.
        record.checkpoint = checkpoint;
        record.info.updated = now;
        inner.dirty = inner.dirty.max(Dirty::Soft);
        let rules = Rules::of(&record.info);
        let env = Environment {
            idle_secs: None,
            on_battery: None,
            now,
        };
        let mut goes_on = false;
        let event = match outcome {
            Ok(StepOutcome::More { progress }) => {
                if progress.is_some() {
                    record.info.progress = progress;
                }
                goes_on = was_running;
                None
            }
            Ok(StepOutcome::Done) => {
                if let Some((_, total)) = record.info.progress {
                    record.info.progress = Some((total, total));
                }
                Some(Event::Finished)
            }
            Err(reason) => Some(Event::Failed(reason)),
        };
        if let Some(event) = event {
            record.info.state = next(&record.info.state, &rules, &event, &env);
            inner.dirty = Dirty::Hard;
            inner.store.prune(now);
        }
        goes_on
    }

    fn fail(&self, id: u64, reason: &str, now: f64) {
        let mut inner = self.lock();
        let inner = &mut *inner;
        let Some(record) = inner.store.find_mut(id) else {
            return;
        };
        let rules = Rules::of(&record.info);
        let env = Environment {
            idle_secs: None,
            on_battery: None,
            now,
        };
        let state = next(
            &record.info.state,
            &rules,
            &Event::Failed(reason.to_string()),
            &env,
        );
        if state != record.info.state {
            record.info.state = state;
            record.info.updated = now;
            inner.dirty = Dirty::Hard;
            inner.store.prune(now);
        }
    }

    /// Puts the running task back in the plan (the tasks are switched off).
    fn reset_running(&self, now: f64) {
        let mut inner = self.lock();
        let inner = &mut *inner;
        let env = Environment {
            idle_secs: None,
            on_battery: None,
            now,
        };
        for record in &mut inner.store.records {
            if record.info.state == JobState::Running {
                let rules = Rules::of(&record.info);
                record.info.state = next(&record.info.state, &rules, &Event::Reset, &env);
                record.info.updated = now;
                inner.dirty = Dirty::Hard;
            }
        }
    }
}

impl JobsAccess for JobHost {
    fn list(&self) -> Vec<JobInfo> {
        self.lock()
            .store
            .records
            .iter()
            .map(|r| r.info.clone())
            .collect()
    }

    fn control(&self, id: u64, action: JobAction) -> Result<(), String> {
        let now = now_ts();
        let mut inner = self.lock();
        let inner = &mut *inner;
        let record = inner
            .store
            .find_mut(id)
            .ok_or_else(|| format!("there is no task {id}"))?;
        if is_over(&record.info.state) {
            return Err("the task is over".to_string());
        }
        let rules = Rules::of(&record.info);
        let env = Environment {
            idle_secs: None,
            on_battery: None,
            now,
        };
        let state = next(&record.info.state, &rules, &Event::Action(action), &env);
        if state != record.info.state {
            record.info.state = state;
            record.info.updated = now;
            inner.dirty = Dirty::Hard;
            inner.store.prune(now);
        }
        Ok(())
    }
}

/// Says in the log why a task failed, with the folders of the user's profile masked.
fn log_failure(id: u64, detail: &str) {
    log::warn!("task {id} failed: {}", crate::redact::redact_home(detail));
}

/// Runs the tasks, a step at a time, on the thread that calls [`JobRunner::advance`].
pub struct JobRunner {
    host: Arc<JobHost>,
    registry: WorkRegistry,
    active: Option<Active>,
}

struct Active {
    id: u64,
    work: Box<dyn JobWork>,
}

impl JobRunner {
    pub fn new(host: Arc<JobHost>, registry: WorkRegistry) -> Self {
        Self {
            host,
            registry,
            active: None,
        }
    }

    pub fn registry_mut(&mut self) -> &mut WorkRegistry {
        &mut self.registry
    }

    /// One turn of the host: looks at the tasks and runs one step of the one that runs, within
    /// `budget`. Nothing runs when `enabled` is false. `env` is read only when a task is not
    /// over, so that a collector without tasks asks the machine for nothing. True when a step
    /// ran.
    pub fn advance(
        &mut self,
        enabled: bool,
        env: &dyn Fn() -> Environment,
        budget: Duration,
    ) -> bool {
        if !enabled {
            self.active = None;
            self.host.reset_running(now_ts());
            self.host.persist(false);
            return false;
        }
        if !self.host.has_live_jobs() {
            self.active = None;
            self.host.persist(false);
            return false;
        }
        let env = env();
        let ran = self.run_one_step(&env, budget);
        self.host.persist(false);
        ran
    }

    fn run_one_step(&mut self, env: &Environment, budget: Duration) -> bool {
        let Some(plan) = self.host.plan(env) else {
            // Nothing runs: a task that stopped keeps its resume point in the list.
            self.active = None;
            return false;
        };
        if self.active.as_ref().is_none_or(|a| a.id != plan.id) {
            self.active = None;
            match self.registry.create(plan.kind, &plan.checkpoint) {
                None => self.host.fail(plan.id, NO_WORKER, env.now),
                Some(Err(e)) => {
                    log_failure(plan.id, &format!("{e:#}"));
                    self.host.fail(plan.id, STEP_FAILED, env.now);
                }
                Some(Ok(work)) => {
                    self.active = Some(Active { id: plan.id, work });
                }
            }
        }
        let Some(active) = self.active.as_mut() else {
            return false;
        };
        let started = Instant::now();
        // The list is not held here: the interface can suspend or cancel while the step runs.
        let stepped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let outcome = active.work.step(budget);
            (outcome, active.work.checkpoint())
        }));
        let elapsed = started.elapsed();
        if elapsed > budget * 2 {
            log::warn!(
                "a step of task {} took {} ms for a budget of {} ms",
                plan.id,
                elapsed.as_millis(),
                budget.as_millis()
            );
        }
        let (outcome, checkpoint) = match stepped {
            Ok((outcome, checkpoint)) => (
                outcome.map_err(|e| {
                    log_failure(plan.id, &format!("{e:#}"));
                    STEP_FAILED.to_string()
                }),
                checkpoint,
            ),
            Err(panic) => {
                let what = panic
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| panic.downcast_ref::<String>().cloned())
                    .unwrap_or_default();
                log_failure(plan.id, &format!("panicked: {what}"));
                (Err(PANICKED.to_string()), plan.checkpoint.clone())
            }
        };
        if !self
            .host
            .finish_step(plan.id, outcome, checkpoint, now_ts().max(env.now))
        {
            self.active = None;
        }
        true
    }

    /// Lets go of the work and writes everything (the collector stops).
    pub fn stop(&mut self) {
        self.active = None;
        self.host.persist(true);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::mpsc;

    use super::*;
    use crate::jobs::{UnknownSources, WaitReason};

    const NOW: f64 = 1_700_000_000.0;
    const BUDGET: Duration = Duration::from_millis(50);

    fn at(now: f64, idle: Option<f64>, battery: Option<bool>) -> Environment {
        Environment {
            idle_secs: idle,
            on_battery: battery,
            now,
        }
    }

    fn quiet() -> Environment {
        at(NOW, Some(0.0), Some(false))
    }

    /// Counts to `total`, `per_step` at a time; its resume point is the count. `starts` records
    /// the count each work was built from.
    struct Counter {
        done: u64,
        total: u64,
        per_step: u64,
    }

    impl JobWork for Counter {
        fn step(&mut self, _budget: Duration) -> anyhow::Result<StepOutcome> {
            self.done = (self.done + self.per_step).min(self.total);
            Ok(if self.done == self.total {
                StepOutcome::Done
            } else {
                StepOutcome::More {
                    progress: Some((self.done, self.total)),
                }
            })
        }

        fn checkpoint(&self) -> String {
            self.done.to_string()
        }
    }

    fn counter_registry(total: u64, per_step: u64, starts: Arc<Mutex<Vec<u64>>>) -> WorkRegistry {
        let mut registry = WorkRegistry::default();
        registry.register(
            JobKind::HistoryScan,
            Box::new(move |checkpoint| {
                let done = checkpoint.parse().unwrap_or(0);
                starts.lock().unwrap().push(done);
                Ok(Box::new(Counter {
                    done,
                    total,
                    per_step,
                }))
            }),
        );
        registry
    }

    fn submit(host: &JobHost, trigger: Trigger, conditions: Conditions) -> u64 {
        host.submit(JobKind::HistoryScan, trigger, conditions, NOW)
            .unwrap()
    }

    fn state(host: &JobHost, id: u64) -> JobState {
        host.list().into_iter().find(|j| j.id == id).unwrap().state
    }

    fn checkpoint(host: &JobHost, id: u64) -> String {
        let inner = host.lock();
        inner
            .store
            .records
            .iter()
            .find(|r| r.info.id == id)
            .unwrap()
            .checkpoint
            .clone()
    }

    fn turn(runner: &mut JobRunner, env: Environment) -> bool {
        runner.advance(true, &|| env, BUDGET)
    }

    fn setup(total: u64, per_step: u64) -> (Arc<JobHost>, JobRunner, Arc<Mutex<Vec<u64>>>) {
        let host = Arc::new(JobHost::new());
        let starts = Arc::new(Mutex::new(Vec::new()));
        let runner = JobRunner::new(
            host.clone(),
            counter_registry(total, per_step, starts.clone()),
        );
        (host, runner, starts)
    }

    #[test]
    fn a_scheduled_analysis_is_refused_the_other_kinds_are_planned() {
        let host = JobHost::new();
        let refused = host.submit(
            JobKind::ScheduledAnalysis,
            Trigger::Now,
            Conditions::default(),
            NOW,
        );
        assert_eq!(refused, Err(GUI_ONLY.to_string()));
        assert!(host.list().is_empty());
        let id = submit(&host, Trigger::Now, Conditions::default());
        assert_eq!(state(&host, id), JobState::Scheduled);
        assert!(host.has_live_jobs());
    }

    #[test]
    fn a_task_runs_step_by_step_to_the_end() {
        let (host, mut runner, starts) = setup(10, 4);
        let id = submit(&host, Trigger::Now, Conditions::default());
        assert!(turn(&mut runner, quiet()));
        assert_eq!(state(&host, id), JobState::Running);
        let info = host.list().remove(0);
        assert_eq!(info.progress, Some((4, 10)));
        assert_eq!(checkpoint(&host, id), "4");
        assert!(turn(&mut runner, quiet()));
        assert!(turn(&mut runner, quiet()));
        assert_eq!(state(&host, id), JobState::Done);
        assert_eq!(host.list()[0].progress, Some((10, 10)));
        assert!(!host.has_live_jobs());
        // Nothing left to run: no step, and the machine is not even asked.
        let asked = AtomicBool::new(false);
        let ran = runner.advance(
            true,
            &|| {
                asked.store(true, Ordering::SeqCst);
                quiet()
            },
            BUDGET,
        );
        assert!(!ran && !asked.load(Ordering::SeqCst));
        assert_eq!(*starts.lock().unwrap(), vec![0]);
    }

    #[test]
    fn a_kind_without_work_fails_with_its_reason() {
        let (host, mut runner, _) = setup(5, 1);
        let id = host
            .submit(
                JobKind::BaselineRefresh,
                Trigger::Now,
                Conditions::default(),
                NOW,
            )
            .unwrap();
        assert!(!turn(&mut runner, quiet()));
        assert_eq!(state(&host, id), JobState::Failed(NO_WORKER.to_string()));
    }

    #[test]
    fn a_failing_or_panicking_step_fails_the_task_and_not_the_collector() {
        struct Broken(bool);
        impl JobWork for Broken {
            fn step(&mut self, _b: Duration) -> anyhow::Result<StepOutcome> {
                if self.0 {
                    panic!("bug in the work");
                }
                anyhow::bail!("disk is full")
            }
            fn checkpoint(&self) -> String {
                String::new()
            }
        }
        let host = Arc::new(JobHost::new());
        let mut registry = WorkRegistry::default();
        registry.register(
            JobKind::HistoryScan,
            Box::new(|_| Ok(Box::new(Broken(false)))),
        );
        registry.register(
            JobKind::BaselineRefresh,
            Box::new(|_| Ok(Box::new(Broken(true)))),
        );
        let mut runner = JobRunner::new(host.clone(), registry);
        let a = submit(&host, Trigger::Now, Conditions::default());
        let b = host
            .submit(
                JobKind::BaselineRefresh,
                Trigger::Now,
                Conditions::default(),
                NOW,
            )
            .unwrap();
        turn(&mut runner, quiet());
        assert_eq!(state(&host, a), JobState::Failed(STEP_FAILED.into()));
        turn(&mut runner, quiet());
        match state(&host, b) {
            JobState::Failed(reason) => assert_eq!(reason, PANICKED),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_factory_that_fails_fails_the_task() {
        let host = Arc::new(JobHost::new());
        let mut registry = WorkRegistry::default();
        registry.register(
            JobKind::HistoryScan,
            Box::new(|_| anyhow::bail!("bad checkpoint")),
        );
        let mut runner = JobRunner::new(host.clone(), registry);
        let id = submit(&host, Trigger::Now, Conditions::default());
        turn(&mut runner, quiet());
        assert_eq!(state(&host, id), JobState::Failed(STEP_FAILED.into()));
    }

    #[test]
    fn a_failure_never_carries_a_path_or_a_panic_payload() {
        struct Leaky(bool);
        impl JobWork for Leaky {
            fn step(&mut self, _b: Duration) -> anyhow::Result<StepOutcome> {
                if self.0 {
                    panic!("broke at C:\\Users\\alice\\history.sqlite3");
                }
                Err(anyhow::anyhow!("no such file")
                    .context("cannot open /home/alice/.local/share/history.sqlite3"))
            }
            fn checkpoint(&self) -> String {
                String::new()
            }
        }
        let host = Arc::new(JobHost::new());
        let mut registry = WorkRegistry::default();
        registry.register(
            JobKind::HistoryScan,
            Box::new(|_| Ok(Box::new(Leaky(false)))),
        );
        registry.register(
            JobKind::BaselineRefresh,
            Box::new(|_| Ok(Box::new(Leaky(true)))),
        );
        let mut runner = JobRunner::new(host.clone(), registry);
        submit(&host, Trigger::Now, Conditions::default());
        host.submit(
            JobKind::BaselineRefresh,
            Trigger::Now,
            Conditions::default(),
            NOW,
        )
        .unwrap();
        turn(&mut runner, quiet());
        turn(&mut runner, quiet());
        for job in host.list() {
            match job.state {
                JobState::Failed(reason) => {
                    assert!(
                        !reason.contains("alice") && !reason.contains("history"),
                        "{reason}"
                    );
                }
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn a_failing_write_is_not_retried_more_than_once_in_thirty_seconds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("jobs.json");
        let host = JobHost::new();
        host.attach(path.clone(), NOW);
        // A folder where the temporary file goes: every write fails until it is removed.
        let blocker = dir.path().join("jobs.json.tmp");
        std::fs::create_dir(&blocker).unwrap();
        let t0 = Instant::now();
        host.persist_at(false, t0);
        assert!(host.lock().failing, "the first attempt happened and failed");
        std::fs::remove_dir(&blocker).unwrap();
        host.persist_at(false, t0 + Duration::from_secs(10));
        host.persist_at(false, t0 + Duration::from_secs(29));
        assert!(!path.exists(), "retried within 30 s");
        host.persist_at(false, t0 + Duration::from_secs(31));
        assert!(path.is_file(), "not retried after 30 s");
        assert!(!host.lock().failing);
        // A write that works again is not held back.
        host.submit(
            JobKind::HistoryScan,
            Trigger::Now,
            Conditions::default(),
            NOW,
        )
        .unwrap();
        host.persist_at(false, t0 + Duration::from_secs(32));
        assert_eq!(store::open(&path).store.records.len(), 1);
    }

    #[test]
    fn a_condition_on_a_source_nobody_can_read_is_reported() {
        let (host, mut runner, _) = setup(10, 4);
        let id = submit(
            &host,
            Trigger::WhenIdle,
            Conditions {
                only_on_ac: true,
                only_if_idle: false,
            },
        );
        turn(&mut runner, at(NOW, None, None));
        let info = host.list().into_iter().find(|j| j.id == id).unwrap();
        assert_eq!(info.state, JobState::Running);
        assert!(info.unchecked.idle && info.unchecked.power, "{info:?}");
        // The machine can tell now: nothing is unchecked any more.
        turn(&mut runner, at(NOW, Some(600.0), Some(false)));
        let info = host.list().into_iter().find(|j| j.id == id).unwrap();
        assert_eq!(info.unchecked, UnknownSources::default());
    }

    #[test]
    fn nothing_runs_while_the_insights_are_off_and_it_goes_on_when_they_are_back() {
        let (host, mut runner, starts) = setup(10, 4);
        let id = submit(&host, Trigger::Now, Conditions::default());
        assert!(turn(&mut runner, quiet()));
        assert_eq!(checkpoint(&host, id), "4");
        assert!(!runner.advance(false, &|| quiet(), BUDGET));
        // Back in the plan, not "running" for nobody.
        assert_eq!(state(&host, id), JobState::Scheduled);
        assert!(!runner.advance(false, &|| quiet(), BUDGET));
        assert_eq!(checkpoint(&host, id), "4");
        assert!(turn(&mut runner, quiet()));
        assert_eq!(*starts.lock().unwrap(), vec![0, 4]);
    }

    #[test]
    fn suspend_while_running_then_resume_goes_on_from_the_resume_point() {
        let (host, mut runner, starts) = setup(12, 4);
        let id = submit(&host, Trigger::Now, Conditions::default());
        turn(&mut runner, quiet());
        host.control(id, JobAction::Suspend).unwrap();
        assert_eq!(state(&host, id), JobState::Suspended);
        assert!(!turn(&mut runner, quiet()), "no step while suspended");
        assert_eq!(state(&host, id), JobState::Suspended);
        assert_eq!(checkpoint(&host, id), "4");
        host.control(id, JobAction::Resume).unwrap();
        assert_eq!(state(&host, id), JobState::Scheduled);
        assert!(turn(&mut runner, quiet()));
        assert_eq!(state(&host, id), JobState::Running);
        assert_eq!(*starts.lock().unwrap(), vec![0, 4]);
        turn(&mut runner, quiet());
        assert_eq!(state(&host, id), JobState::Done);
    }

    /// A work whose step says it started, then waits to be let go.
    struct Gated {
        started: mpsc::Sender<()>,
        release: mpsc::Receiver<()>,
        done: u64,
    }

    impl JobWork for Gated {
        fn step(&mut self, _budget: Duration) -> anyhow::Result<StepOutcome> {
            self.started.send(()).unwrap();
            self.release.recv().unwrap();
            self.done += 1;
            Ok(StepOutcome::More { progress: None })
        }
        fn checkpoint(&self) -> String {
            self.done.to_string()
        }
    }

    /// Runs one step of a gated task on a thread; returns the control handles.
    fn gated_step() -> (
        Arc<JobHost>,
        u64,
        mpsc::Receiver<()>,
        mpsc::Sender<()>,
        std::thread::JoinHandle<()>,
    ) {
        let host = Arc::new(JobHost::new());
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let work = Mutex::new(Some(Gated {
            started: started_tx,
            release: release_rx,
            done: 0,
        }));
        let mut registry = WorkRegistry::default();
        registry.register(
            JobKind::HistoryScan,
            Box::new(move |_| Ok(Box::new(work.lock().unwrap().take().unwrap()))),
        );
        let mut runner = JobRunner::new(host.clone(), registry);
        let id = submit(&host, Trigger::Now, Conditions::default());
        let handle = std::thread::spawn(move || {
            runner.advance(true, &quiet, BUDGET);
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        (host, id, started_rx, release_tx, handle)
    }

    /// Runs `f` and fails the test when it does not return in time (a lock held across a step
    /// would hang here).
    fn within<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || tx.send(f()).ok());
        rx.recv_timeout(Duration::from_secs(5))
            .expect("the call is blocked: a lock is held across a step")
    }

    #[test]
    fn suspend_while_a_step_is_in_flight_does_not_wait_for_it_and_keeps_the_task_suspended() {
        let (host, id, _started, release, handle) = gated_step();
        let h = host.clone();
        within(move || h.control(id, JobAction::Suspend)).unwrap();
        let h = host.clone();
        assert_eq!(within(move || h.list()).len(), 1);
        assert_eq!(state(&host, id), JobState::Suspended);
        release.send(()).unwrap();
        handle.join().unwrap();
        // The step ended after the suspension: the task stays suspended and keeps what the
        // step did.
        assert_eq!(state(&host, id), JobState::Suspended);
        assert_eq!(checkpoint(&host, id), "1");
    }

    #[test]
    fn cancel_while_a_step_is_in_flight_wins_over_the_end_of_the_step() {
        let (host, id, _started, release, handle) = gated_step();
        let h = host.clone();
        within(move || h.control(id, JobAction::Cancel)).unwrap();
        release.send(()).unwrap();
        handle.join().unwrap();
        assert_eq!(state(&host, id), JobState::Cancelled);
    }

    #[test]
    fn cancel_while_waiting_never_runs_even_when_the_wait_ends() {
        let (host, mut runner, starts) = setup(10, 4);
        let id = submit(
            &host,
            Trigger::Now,
            Conditions {
                only_on_ac: true,
                only_if_idle: false,
            },
        );
        let battery = at(NOW, Some(0.0), Some(true));
        assert!(!turn(&mut runner, battery));
        assert_eq!(state(&host, id), JobState::Waiting(WaitReason::OnBattery));
        host.control(id, JobAction::Cancel).unwrap();
        assert!(!turn(&mut runner, quiet()));
        assert_eq!(state(&host, id), JobState::Cancelled);
        assert!(starts.lock().unwrap().is_empty());
        // A task that is over answers an error to every action.
        assert!(host.control(id, JobAction::Resume).is_err());
        assert!(host.control(id, JobAction::Cancel).is_err());
    }

    #[test]
    fn an_unknown_task_is_an_error() {
        let host = JobHost::new();
        assert!(host.control(42, JobAction::Suspend).is_err());
    }

    #[test]
    fn leaving_the_ac_stops_the_task_and_returning_resumes_it_from_its_resume_point() {
        let (host, mut runner, starts) = setup(12, 4);
        let id = submit(
            &host,
            Trigger::Now,
            Conditions {
                only_on_ac: true,
                only_if_idle: false,
            },
        );
        assert!(turn(&mut runner, quiet()));
        let battery = at(NOW + 1.0, Some(0.0), Some(true));
        assert!(!turn(&mut runner, battery));
        assert_eq!(state(&host, id), JobState::Waiting(WaitReason::OnBattery));
        assert!(turn(&mut runner, at(NOW + 2.0, Some(0.0), Some(false))));
        assert_eq!(state(&host, id), JobState::Running);
        assert_eq!(*starts.lock().unwrap(), vec![0, 4]);
    }

    #[test]
    fn an_unknown_power_source_lets_the_task_run() {
        let (host, mut runner, _) = setup(4, 4);
        let id = submit(
            &host,
            Trigger::WhenIdle,
            Conditions {
                only_on_ac: true,
                only_if_idle: true,
            },
        );
        let unknown = at(NOW, None, None);
        let rules = Rules {
            trigger: Trigger::WhenIdle,
            conditions: Conditions {
                only_on_ac: true,
                only_if_idle: true,
            },
        };
        assert!(unknown_sources(&rules, &unknown).idle);
        assert!(turn(&mut runner, unknown));
        assert_eq!(state(&host, id), JobState::Done);
    }

    #[test]
    fn one_task_runs_at_a_time_in_the_order_of_their_creation() {
        let (host, mut runner, _) = setup(8, 4);
        let a = submit(&host, Trigger::Now, Conditions::default());
        let b = submit(&host, Trigger::Now, Conditions::default());
        turn(&mut runner, quiet());
        assert_eq!(state(&host, a), JobState::Running);
        assert_eq!(state(&host, b), JobState::Scheduled);
        turn(&mut runner, quiet());
        assert_eq!(state(&host, a), JobState::Done);
        assert_eq!(state(&host, b), JobState::Scheduled);
        turn(&mut runner, quiet());
        assert_eq!(state(&host, b), JobState::Running);
        turn(&mut runner, quiet());
        assert_eq!(state(&host, b), JobState::Done);
    }

    #[test]
    fn a_waiting_task_does_not_hold_the_others_back() {
        let (host, mut runner, _) = setup(4, 4);
        let waits = submit(
            &host,
            Trigger::Now,
            Conditions {
                only_on_ac: true,
                only_if_idle: false,
            },
        );
        let free = submit(&host, Trigger::Now, Conditions::default());
        turn(&mut runner, at(NOW, Some(0.0), Some(true)));
        assert_eq!(
            state(&host, waits),
            JobState::Waiting(WaitReason::OnBattery)
        );
        assert_eq!(state(&host, free), JobState::Done);
    }

    fn temp_file() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(store::FILE_NAME);
        (dir, path)
    }

    #[test]
    fn after_a_clean_stop_the_task_goes_on_exactly_where_it_stopped() {
        let (_dir, path) = temp_file();
        let (host, mut runner, _) = setup(12, 4);
        host.attach(path.clone(), NOW);
        let id = submit(&host, Trigger::Now, Conditions::default());
        turn(&mut runner, quiet());
        turn(&mut runner, quiet());
        runner.stop();
        drop((host, runner));

        let host = Arc::new(JobHost::new());
        let starts = Arc::new(Mutex::new(Vec::new()));
        let mut runner = JobRunner::new(host.clone(), counter_registry(12, 4, starts.clone()));
        host.attach(path, NOW + 30.0);
        // It was running when the collector stopped: back in the plan, not lost.
        assert_eq!(state(&host, id), JobState::Scheduled);
        turn(&mut runner, at(NOW + 30.0, Some(0.0), Some(false)));
        assert_eq!(*starts.lock().unwrap(), vec![8]);
        assert_eq!(state(&host, id), JobState::Done);
    }

    #[test]
    fn after_a_kill_the_task_goes_on_from_the_last_resume_point_written() {
        let (_dir, path) = temp_file();
        let (host, mut runner, _) = setup(1_000, 1);
        host.attach(path.clone(), NOW);
        let id = submit(&host, Trigger::Now, Conditions::default());
        for _ in 0..10 {
            turn(&mut runner, quiet());
        }
        // Killed: no `stop`. What was written is at most the progress made, never ahead.
        let written = store::open(&path).store;
        let record = &written.records[0];
        assert_eq!(record.info.id, id);
        let cp: u64 = record.checkpoint.parse().unwrap_or(0);
        assert!(cp <= 10, "{cp}");
        drop((host, runner));

        let host = Arc::new(JobHost::new());
        let starts = Arc::new(Mutex::new(Vec::new()));
        let mut runner = JobRunner::new(host.clone(), counter_registry(1_000, 1, starts.clone()));
        host.attach(path, NOW + 30.0);
        turn(&mut runner, at(NOW + 30.0, Some(0.0), Some(false)));
        assert_eq!(*starts.lock().unwrap(), vec![cp]);
    }

    #[test]
    fn a_change_of_state_is_written_at_once() {
        let (_dir, path) = temp_file();
        let (host, mut runner, _) = setup(1_000, 1);
        host.attach(path.clone(), NOW);
        let id = submit(&host, Trigger::Now, Conditions::default());
        turn(&mut runner, quiet());
        host.control(id, JobAction::Suspend).unwrap();
        turn(&mut runner, quiet());
        let written = store::open(&path).store;
        assert_eq!(written.records[0].info.state, JobState::Suspended);
    }

    #[test]
    fn concurrent_actions_and_steps_never_deadlock_nor_corrupt_the_list() {
        let host = Arc::new(JobHost::new());
        let starts = Arc::new(Mutex::new(Vec::new()));
        let mut runner = JobRunner::new(host.clone(), counter_registry(5_000, 1, starts));
        let ids: Vec<u64> = (0..3)
            .map(|_| submit(&host, Trigger::Now, Conditions::default()))
            .collect();
        let stop = Arc::new(AtomicBool::new(false));
        let steps = Arc::new(AtomicU64::new(0));
        let interface: Vec<_> = (0..3)
            .map(|n| {
                let (host, stop, ids) = (host.clone(), stop.clone(), ids.clone());
                std::thread::spawn(move || {
                    let mut i = n;
                    while !stop.load(Ordering::SeqCst) {
                        let id = ids[i % ids.len()];
                        let action = [JobAction::Suspend, JobAction::Resume][i % 2];
                        let _ = host.control(id, action);
                        let _ = host.list();
                        i += 1;
                    }
                })
            })
            .collect();
        let collector = {
            let (stop, steps) = (stop.clone(), steps.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    if turn(&mut runner, quiet()) {
                        steps.fetch_add(1, Ordering::SeqCst);
                    }
                }
            })
        };
        std::thread::sleep(Duration::from_millis(300));
        stop.store(true, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for t in interface {
                t.join().unwrap();
            }
            collector.join().unwrap();
            tx.send(()).unwrap();
        });
        rx.recv_timeout(Duration::from_secs(10)).expect("deadlock");
        assert!(steps.load(Ordering::SeqCst) > 0);
        for job in host.list() {
            // Each task is in a state the machine can reach, never a half-way one.
            assert!(
                matches!(
                    job.state,
                    JobState::Scheduled | JobState::Running | JobState::Suspended | JobState::Done
                ),
                "{job:?}"
            );
            assert!(job.progress.is_none_or(|(d, t)| d <= t));
        }
        // At most one task runs.
        let running = host
            .list()
            .iter()
            .filter(|j| j.state == JobState::Running)
            .count();
        assert!(running <= 1);
    }
}
