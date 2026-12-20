//! The background tasks hosted by the collector: they advance on the collector loop, stop when
//! the insights are off, survive a restart at their resume point, and answer the interface over
//! IPC while a step runs. The work is a fake that counts; nothing here reads the machine or the
//! real data folder.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kernelpulse_collector::jobs::JOB_STEP_BUDGET;
use kernelpulse_collector::run::{Collector, RunContext, SnapshotSource};
use std::sync::RwLock;

use kernelpulse_core::config::Settings;
use kernelpulse_core::ipc::client::{IpcClient, PeerPolicy};
use kernelpulse_core::ipc::server::{IpcServer, JobsAccess, ServerConfig};
use kernelpulse_core::ipc::transport::Endpoint;
use kernelpulse_core::ipc::{Request, Response};
use kernelpulse_core::jobs::{
    Conditions, Environment, JobAction, JobKind, JobState, JobWork, StepOutcome, Trigger,
    WaitReason,
};
use kernelpulse_core::model::{Snapshot, SystemStats};

const NOW: f64 = 1_700_000_000.0;

/// An empty machine: the tasks are what these tests look at.
struct Empty {
    ts: f64,
}

impl SnapshotSource for Empty {
    fn sample(&mut self) -> Snapshot {
        self.ts += 5.0;
        Snapshot {
            system: SystemStats {
                ts: self.ts,
                mem_total: 8 << 30,
                ..SystemStats::default()
            },
            processes: Vec::new(),
            extras: Default::default(),
        }
    }
}

/// Counts to `total`, `per_step` at a time, `cost` of work per step; resumes from its count.
struct Counter {
    done: u64,
    total: u64,
    per_step: u64,
    cost: Duration,
}

impl JobWork for Counter {
    fn step(&mut self, _budget: Duration) -> anyhow::Result<StepOutcome> {
        if !self.cost.is_zero() {
            std::thread::sleep(self.cost);
        }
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

/// What a test sees of the works that were built: the count each one started from.
type Starts = Arc<Mutex<Vec<u64>>>;

fn register_counter(
    collector: &mut Collector,
    total: u64,
    per_step: u64,
    cost: Duration,
) -> Starts {
    let starts: Starts = Arc::default();
    let seen = starts.clone();
    collector.register_job_work(
        JobKind::HistoryScan,
        Box::new(move |checkpoint| {
            let done = checkpoint.parse().unwrap_or(0);
            seen.lock().unwrap().push(done);
            Ok(Box::new(Counter {
                done,
                total,
                per_step,
                cost,
            }))
        }),
    );
    starts
}

fn quiet_environment(collector: &mut Collector) {
    collector.set_job_environment(|| Environment {
        idle_secs: Some(0.0),
        on_battery: Some(false),
        now: NOW,
    });
}

/// What the test keeps of the context the collector took.
struct Handles {
    settings: Arc<RwLock<Settings>>,
    ipc: ServerConfig,
}

fn collector_in(dir: &Path, settings: Settings) -> (Collector, Handles) {
    let ctx = RunContext::new(settings, Vec::new());
    let handles = Handles {
        settings: ctx.settings.clone(),
        ipc: ctx.ipc_config(),
    };
    let mut collector = Collector::new(ctx, db_in(dir), Empty { ts: NOW });
    collector.disable_executable_watch();
    quiet_environment(&mut collector);
    (collector, handles)
}

fn db_in(dir: &Path) -> PathBuf {
    dir.join("history.sqlite3")
}

fn advance_until(collector: &mut Collector, limit: usize, done: impl Fn() -> bool) {
    for _ in 0..limit {
        if done() {
            return;
        }
        collector.advance_jobs();
    }
    assert!(done(), "the task did not get there in {limit} turns");
}

#[test]
fn a_task_advances_on_the_collector_loop_up_to_the_end() {
    let dir = tempfile::tempdir().unwrap();
    let (mut collector, _) = collector_in(dir.path(), Settings::default());
    register_counter(&mut collector, 30, 10, Duration::ZERO);
    let host = collector.jobs();
    let id = host
        .submit(
            JobKind::HistoryScan,
            Trigger::Now,
            Conditions::default(),
            NOW,
        )
        .unwrap();
    advance_until(&mut collector, 10, || {
        host.list()[0].state == JobState::Done
    });
    let list = host.list();
    assert_eq!(list[0].id, id);
    assert_eq!(list[0].progress, Some((30, 30)));
}

#[test]
fn a_kind_without_work_fails_and_a_scheduled_analysis_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (mut collector, _) = collector_in(dir.path(), Settings::default());
    let host = collector.jobs();
    // The scan of the history is never created and has no worker; the usual ranges have one.
    let id = host
        .submit(
            JobKind::HistoryScan,
            Trigger::Now,
            Conditions::default(),
            NOW,
        )
        .unwrap();
    collector.advance_jobs();
    let list = host.list();
    assert_eq!(list[0].id, id);
    assert_eq!(
        list[0].state,
        JobState::Failed("no worker for this kind".into())
    );
    assert!(
        host.submit(
            JobKind::ScheduledAnalysis,
            Trigger::Now,
            Conditions::default(),
            NOW
        )
        .is_err()
    );
}

#[test]
fn nothing_runs_while_the_insights_are_off() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::default();
    settings.insights.enabled = false;
    let (mut collector, handles) = collector_in(dir.path(), settings);
    let starts = register_counter(&mut collector, 30, 10, Duration::ZERO);
    let host = collector.jobs();
    host.submit(
        JobKind::HistoryScan,
        Trigger::Now,
        Conditions::default(),
        NOW,
    )
    .unwrap();
    for _ in 0..5 {
        assert!(!collector.advance_jobs());
    }
    assert!(starts.lock().unwrap().is_empty(), "no work was even built");
    handles.settings.write().unwrap().insights.enabled = true;
    assert!(collector.advance_jobs());
    assert_eq!(starts.lock().unwrap().len(), 1);
    // Switched off again while it runs: it stops and goes back in the plan.
    handles.settings.write().unwrap().insights.enabled = false;
    assert!(!collector.advance_jobs());
    let list = host.list();
    assert_eq!(list[0].state, JobState::Scheduled);
}

#[test]
fn the_conditions_come_from_the_environment_of_the_collector() {
    let dir = tempfile::tempdir().unwrap();
    let (mut collector, _) = collector_in(dir.path(), Settings::default());
    register_counter(&mut collector, 30, 10, Duration::ZERO);
    let host = collector.jobs();
    host.submit(
        JobKind::HistoryScan,
        Trigger::Now,
        Conditions {
            only_on_ac: true,
            only_if_idle: false,
        },
        NOW,
    )
    .unwrap();
    collector.set_job_environment(|| Environment {
        idle_secs: Some(0.0),
        on_battery: Some(true),
        now: NOW,
    });
    assert!(!collector.advance_jobs());
    let list = host.list();
    assert_eq!(list[0].state, JobState::Waiting(WaitReason::OnBattery));
}

#[test]
fn a_task_running_at_restart_goes_on_at_its_resume_point() {
    let dir = tempfile::tempdir().unwrap();
    {
        let (mut collector, _) = collector_in(dir.path(), Settings::default());
        collector.start_jobs();
        register_counter(&mut collector, 100, 10, Duration::ZERO);
        collector
            .jobs()
            .submit(
                JobKind::HistoryScan,
                Trigger::Now,
                Conditions::default(),
                NOW,
            )
            .unwrap();
        for _ in 0..3 {
            assert!(collector.advance_jobs());
        }
        collector.finish();
    }
    assert!(dir.path().join("jobs.json").is_file());

    let (mut collector, _) = collector_in(dir.path(), Settings::default());
    collector.start_jobs();
    let starts = register_counter(&mut collector, 100, 10, Duration::ZERO);
    let host = collector.jobs();
    let list = host.list();
    assert_eq!(list.len(), 1, "the task is still known");
    assert_eq!(
        list[0].state,
        JobState::Scheduled,
        "back in the plan, not lost"
    );
    advance_until(&mut collector, 20, || {
        host.list()[0].state == JobState::Done
    });
    assert_eq!(
        *starts.lock().unwrap(),
        vec![30],
        "it went on at its checkpoint"
    );
}

#[test]
fn nothing_is_written_until_the_jobs_are_started() {
    let dir = tempfile::tempdir().unwrap();
    // A `--once` run builds a collector and never starts the tasks: it must not touch the file
    // of the collector that stays.
    let (mut collector, _) = collector_in(dir.path(), Settings::default());
    register_counter(&mut collector, 30, 10, Duration::ZERO);
    collector
        .jobs()
        .submit(
            JobKind::HistoryScan,
            Trigger::Now,
            Conditions::default(),
            NOW,
        )
        .unwrap();
    collector.advance_jobs();
    collector.finish();
    assert!(!dir.path().join("jobs.json").exists());
}

#[test]
fn a_corrupt_jobs_file_does_not_stop_the_collector() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("jobs.json"), b"\x00\x01 not json").unwrap();
    let (mut collector, _) = collector_in(dir.path(), Settings::default());
    collector.start_jobs();
    assert!(collector.jobs().list().is_empty());
    assert!(dir.path().join("jobs.json.bad").is_file());
}

fn endpoint(dir: &Path) -> Endpoint {
    let name = format!(
        "kernelpulse-test-{}",
        dir.file_name().unwrap().to_string_lossy()
    );
    Endpoint::in_dir(dir, &name)
}

#[test]
fn the_interface_suspends_and_cancels_over_ipc_while_steps_run() {
    let dir = tempfile::tempdir().unwrap();
    let (mut collector, handles) = collector_in(dir.path(), Settings::default());
    // A step takes 30 ms: the requests arrive in the middle of steps.
    register_counter(&mut collector, 100_000, 1, Duration::from_millis(30));
    collector
        .jobs()
        .submit(
            JobKind::HistoryScan,
            Trigger::Now,
            Conditions::default(),
            NOW,
        )
        .unwrap();
    let endpoint = endpoint(dir.path());
    let mut config = handles.ipc;
    config.endpoint = endpoint.clone();
    let _server = IpcServer::start(config).unwrap();
    // The collector is not `Send`: its loop runs here, the interface in a thread.
    let finished = Arc::new(AtomicBool::new(false));
    let steps = Arc::new(AtomicU64::new(0));
    let interface = {
        let (finished, steps) = (finished.clone(), steps.clone());
        std::thread::spawn(move || {
            // Ends the loop whatever happens to the scenario.
            struct Finish(Arc<AtomicBool>);
            impl Drop for Finish {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::SeqCst);
                }
            }
            let _finish = Finish(finished);
            interface_scenario(&endpoint, &steps);
        })
    };
    while !finished.load(Ordering::SeqCst) {
        if collector.advance_jobs() {
            steps.fetch_add(1, Ordering::SeqCst);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    interface.join().unwrap();
}

fn interface_scenario(endpoint: &Endpoint, steps: &AtomicU64) {
    let policy = PeerPolicy::path_only([std::env::current_exe().unwrap()]);
    let mut client = IpcClient::connect(endpoint, &policy).unwrap();
    let jobs = |client: &mut IpcClient| match client.request(&Request::Jobs).unwrap() {
        Response::Jobs(list) => list,
        other => panic!("{other:?}"),
    };
    let wait = |what: &str, cond: &dyn Fn() -> bool| {
        let start = Instant::now();
        while !cond() {
            assert!(start.elapsed() < Duration::from_secs(10), "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    };

    wait("the task runs", &|| steps.load(Ordering::SeqCst) >= 3);
    let id = jobs(&mut client)[0].id;
    let started = Instant::now();
    let reply = client
        .request(&Request::JobControl {
            id,
            action: JobAction::Suspend,
        })
        .unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the answer waited for a step"
    );
    assert!(matches!(&reply, Response::Jobs(l) if l[0].state == JobState::Suspended));
    // Once the step in flight is over, no other one starts.
    std::thread::sleep(Duration::from_millis(150));
    let frozen = steps.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(
        steps.load(Ordering::SeqCst),
        frozen,
        "a suspended task steps"
    );
    let progress = jobs(&mut client)[0].progress;

    client
        .request(&Request::JobControl {
            id,
            action: JobAction::Resume,
        })
        .unwrap();
    wait("it resumes", &|| steps.load(Ordering::SeqCst) > frozen + 2);
    assert!(
        jobs(&mut client)[0].progress > progress,
        "it went on from where it was"
    );

    client
        .request(&Request::JobControl {
            id,
            action: JobAction::Cancel,
        })
        .unwrap();
    std::thread::sleep(Duration::from_millis(150));
    let frozen = steps.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(
        steps.load(Ordering::SeqCst),
        frozen,
        "a cancelled task steps"
    );
    assert_eq!(jobs(&mut client)[0].state, JobState::Cancelled);
}

/// Stand-in for the scan of the history: 700 000 rows, about 2 us of CPU each, worked on until
/// the budget is spent. The real scan belongs to another task.
struct RowScan {
    row: u64,
}

const SCAN_ROWS: u64 = 700_000;

impl JobWork for RowScan {
    fn step(&mut self, budget: Duration) -> anyhow::Result<StepOutcome> {
        let started = Instant::now();
        while self.row < SCAN_ROWS && started.elapsed() < budget {
            let row_started = Instant::now();
            while row_started.elapsed() < Duration::from_micros(2) {
                std::hint::spin_loop();
            }
            self.row += 1;
        }
        Ok(if self.row == SCAN_ROWS {
            StepOutcome::Done
        } else {
            StepOutcome::More {
                progress: Some((self.row, SCAN_ROWS)),
            }
        })
    }

    fn checkpoint(&self) -> String {
        self.row.to_string()
    }
}

/// Cost of the host. Not a check: `cargo test -p kernelpulse-collector --test jobs -- --ignored
/// --nocapture measure` prints the numbers the report quotes.
#[test]
#[ignore = "measurement"]
fn measure_the_cost_of_the_host() {
    let dir = tempfile::tempdir().unwrap();
    let (mut collector, _) = collector_in(dir.path(), Settings::default());
    collector.start_jobs();

    // No task: the cost of one turn of the host, as the collector loop pays it four times a
    // second.
    let turns = 1_000_000u32;
    let started = Instant::now();
    for _ in 0..turns {
        collector.advance_jobs();
    }
    let per_turn = started.elapsed() / turns;
    println!(
        "no task: {per_turn:?} per turn, {:.6} % of one core at 4 turns a second",
        per_turn.as_secs_f64() * 4.0 * 100.0
    );

    // A task whose steps cost nothing: what the host adds to a step.
    register_counter(&mut collector, u64::MAX, 1, Duration::ZERO);
    collector
        .jobs()
        .submit(
            JobKind::HistoryScan,
            Trigger::Now,
            Conditions::default(),
            NOW,
        )
        .unwrap();
    let steps = 200_000u32;
    let started = Instant::now();
    for _ in 0..steps {
        collector.advance_jobs();
    }
    println!(
        "empty steps: {:?} of host work per step (plan, record, write now and then)",
        started.elapsed() / steps
    );
    println!("step budget: {JOB_STEP_BUDGET:?}");

    // A long task, on the rhythm of the real loop: one turn, then a slice of sleep.
    let (mut collector, _) = collector_in(dir.path(), Settings::default());
    collector.register_job_work(
        JobKind::HistoryScan,
        Box::new(|_| Ok(Box::new(RowScan { row: 0 }))),
    );
    let host = collector.jobs();
    host.submit(
        JobKind::HistoryScan,
        Trigger::Now,
        Conditions::default(),
        NOW,
    )
    .unwrap();
    let (mut busy, mut worst, mut turns) = (Duration::ZERO, Duration::ZERO, 0u32);
    let started = Instant::now();
    while host.list()[0].state != JobState::Done {
        let turn = Instant::now();
        collector.advance_jobs();
        let took = turn.elapsed();
        busy += took;
        worst = worst.max(took);
        turns += 1;
        std::thread::sleep(Duration::from_millis(250));
    }
    let wall = started.elapsed();
    println!(
        "{SCAN_ROWS} rows: {wall:.1?} wall in {turns} turns, {busy:.1?} busy ({:.1} % of one core), \
         longest turn {worst:?}",
        busy.as_secs_f64() / wall.as_secs_f64() * 100.0
    );
}
