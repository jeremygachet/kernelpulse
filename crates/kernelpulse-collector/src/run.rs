//! The collector loop: sample, update the in-memory history, analyze, persist, publish the live
//! state. One [`Collector::cycle`] is one iteration; [`run`] repeats it until asked to stop.
//!
//! Persistence cadence (what keeps the database small): system rows every
//! `persist_every_secs`; per-process rows are aggregated in memory (mean CPU, peak memory, mean
//! I/O rates) every `persist_process_secs`, not at every cycle. These rows, the process events
//! and the anomalies go to the write buffer, written in one transaction every
//! `flush_interval_secs` or on another trigger (see [`crate::flush`]). Notifications and the
//! live state never wait for the buffer.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use kernelpulse_core::analyzer::{Analyzer, Anomaly};
use kernelpulse_core::config::{Settings, SettingsFault, SettingsRead, SharedFault};
use kernelpulse_core::history::buffer::PendingRow;
use kernelpulse_core::history::known_exe::ExeWatcher;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::history::store::persist::ProcessRow;
use kernelpulse_core::history::{History, gap_threshold};
use kernelpulse_core::insights::{
    BaselineSet, SharedBaseline, baseline_schedule, baseline_work_factory,
};
use kernelpulse_core::ipc::server::{IpcServer, MaintenanceLog, PendingSource, ServerConfig};
use kernelpulse_core::ipc::{CollectorStatus, LiveState};
use kernelpulse_core::jobs::{Environment, JobHost, JobKind, Recurring, WorkFactory};
use kernelpulse_core::model::{Pid, ProcEvent, Snapshot, now_ts};
use kernelpulse_core::platform::shutdown::{StopReason, stop_reason};
use kernelpulse_core::sampler::Sampler;

use crate::data_dir_with_env;
use crate::flush::{FlushHandle, FlushReason, FlushStep, Flusher};
use crate::jobs::JobDriver;
use crate::notify::{Notifications, Notifier, resolve_lang};

/// Everything shared between the collector loop, its IPC server and the process entry point.
pub struct RunContext {
    pub settings: Arc<RwLock<Settings>>,
    /// Set to ask the loop to stop.
    pub shutdown: Arc<AtomicBool>,
    /// Current sampling interval (ms): the background interval, or the fast interval requested
    /// by a subscribed interface.
    pub cadence: Arc<AtomicU32>,
    pub live: Arc<RwLock<LiveState>>,
    /// Set to ask for a maintenance run at the next iteration.
    pub maintenance_now: Arc<AtomicBool>,
    /// Outcome of the maintenance runs that were asked for, read by the IPC server to answer
    /// the interface that asked.
    pub maintenance_log: Arc<MaintenanceLog>,
    /// The write buffer and its controls ("Write now", what is pending), also read by the IPC
    /// server.
    pub flush: Arc<FlushHandle>,
    /// Stable warning keys found at startup (for example `autostart_hash_changed`).
    pub startup_warnings: Vec<String>,
    /// Set while the retention policy in `settings` is a guess: `settings.json` exists but could
    /// not be read (or its retention is invalid), so `settings` holds the defaults. No purge
    /// runs until the file is read again.
    pub settings_fault: SharedFault,
    /// Reads `settings.json` again (the real file; tests inject their own).
    pub settings_reader: SettingsReader,
    /// The background tasks, shared with the IPC server (the interface lists and drives them).
    pub jobs: Arc<JobHost>,
}

/// Where the settings file is read again from.
pub type SettingsReader = Arc<dyn Fn() -> SettingsRead + Send + Sync>;

impl RunContext {
    /// A context for `settings`, with the cadence set to the background interval.
    pub fn new(settings: Settings, startup_warnings: Vec<String>) -> Self {
        let cadence = clamp_interval_ms(settings.background_interval_ms);
        let flush = Arc::new(FlushHandle::new(&settings));
        Self {
            settings: Arc::new(RwLock::new(settings)),
            shutdown: Arc::new(AtomicBool::new(false)),
            cadence: Arc::new(AtomicU32::new(cadence)),
            live: Arc::new(RwLock::new(LiveState::default())),
            maintenance_now: Arc::new(AtomicBool::new(false)),
            maintenance_log: Arc::new(MaintenanceLog::default()),
            flush,
            startup_warnings,
            settings_fault: SharedFault::default(),
            settings_reader: Arc::new(Settings::read),
            jobs: Arc::new(JobHost::new()),
        }
    }

    /// A context for what was read from `settings.json`: when its retention cannot be trusted
    /// the context starts on the defaults and holds the purge back (see
    /// [`RunContext::settings_fault`]).
    pub fn from_read(read: SettingsRead, startup_warnings: Vec<String>) -> Self {
        let ctx = Self::new(read.settings, startup_warnings);
        *ctx.settings_fault
            .write()
            .unwrap_or_else(PoisonError::into_inner) =
            read.fault.filter(SettingsFault::retention_unknown);
        ctx
    }

    /// Replaces where the settings file is read again from.
    pub fn with_settings_reader(mut self, reader: SettingsReader) -> Self {
        self.settings_reader = reader;
        self
    }

    /// The configuration of the IPC server that serves this collector: it shares the live
    /// state, the cadence, the settings, the maintenance request and the write buffer of the
    /// context.
    pub fn ipc_config(&self) -> ServerConfig {
        let mut config = ServerConfig::new(
            self.live.clone(),
            self.cadence.clone(),
            self.settings.clone(),
            self.maintenance_now.clone(),
        );
        config.maintenance_log = self.maintenance_log.clone();
        config.write_buffer = Some(self.flush.clone());
        config.jobs = Some(self.jobs.clone());
        // A file that cannot be read must not replace the settings in force by the defaults.
        let (reader, current, fault) = (
            self.settings_reader.clone(),
            self.settings.clone(),
            self.settings_fault.clone(),
        );
        config.reload_settings = Arc::new(move || read_again(&*reader, &current, &fault));
        config
    }
}

/// Reads the settings file again. The settings of the file when its retention can be trusted
/// (stored in `current`, then the fault is cleared), those in force otherwise (the fault is kept,
/// or set): the defaults of an unreadable file are not settings.
fn read_again(
    reader: &(dyn Fn() -> SettingsRead + Send + Sync),
    current: &RwLock<Settings>,
    fault: &RwLock<Option<SettingsFault>>,
) -> Settings {
    let read = reader();
    match read.fault.filter(SettingsFault::retention_unknown) {
        Some(unknown) => {
            *fault.write().unwrap_or_else(PoisonError::into_inner) = Some(unknown);
            read_lock(current).clone()
        }
        None => {
            // The settings of the file are in force before the fault goes: a maintenance that
            // finds no fault must not find the defaults of the failed read either.
            *current.write().unwrap_or_else(PoisonError::into_inner) = read.settings.clone();
            *fault.write().unwrap_or_else(PoisonError::into_inner) = None;
            read.settings
        }
    }
}

/// The IPC server reads the waiting rows of the buffer (`Request::Pending`) under its lock: the
/// server copies at most a bounded number of them and lets go (see `ipc::server`).
impl PendingSource for FlushHandle {
    fn visit_rows(&self, visit: &mut dyn FnMut(&PendingRow) -> bool) {
        let buffer = self.buffer();
        for row in buffer.iter() {
            if !visit(row) {
                break;
            }
        }
    }
}

/// Shortest and longest interval the loop accepts (ms): a typo in the settings must neither
/// spin the CPU nor freeze the collector.
const MIN_INTERVAL_MS: u32 = 500;
const MAX_INTERVAL_MS: u32 = 3_600_000;
/// CPU usage is a delta between two refreshes: wait a little before the first sample.
const FIRST_SAMPLE_DELAY: Duration = Duration::from_millis(500);
/// The loop sleeps in slices so that it notices a shutdown or a new cadence quickly.
const SLEEP_SLICE: Duration = Duration::from_millis(250);
/// First maintenance this long after the start (not during the startup burst), then periodically,
/// right after a write, every [`maintenance_every_secs`]: a periodic maintenance never forces a
/// write of its own.
const FIRST_MAINTENANCE_DELAY_SECS: f64 = 60.0;
/// The roll-ups and the purge work by the minute and the hour, and the views read every tier,
/// so running them more often only spreads the same writes over more transactions.
const MAINTENANCE_EVERY_SECS: f64 = 3_600.0;
/// A database that could not be opened is tried again this often.
const STORE_RETRY_SECS: f64 = 60.0;
/// A maintenance held back because the settings file cannot be read is tried again this often.
const SETTINGS_RETRY_SECS: f64 = 300.0;

fn clamp_interval_ms(ms: impl TryInto<u32>) -> u32 {
    ms.try_into()
        .unwrap_or(MAX_INTERVAL_MS)
        .clamp(MIN_INTERVAL_MS, MAX_INTERVAL_MS)
}

fn read_lock<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(PoisonError::into_inner)
}

/// Aggregate of one process over the current write window.
struct ProcAgg {
    pid: Pid,
    name: String,
    samples: u32,
    cpu_sum: f64,
    mem_max: u64,
    read_sum: f64,
    write_sum: f64,
}

/// Accumulates per-process measures in memory until they are written.
#[derive(Default)]
struct ProcessAggregator {
    procs: HashMap<(Pid, u64), ProcAgg>,
    first_ts: Option<f64>,
    last_ts: f64,
}

impl ProcessAggregator {
    fn is_empty(&self) -> bool {
        self.procs.is_empty()
    }

    /// True when `ts` does not continue the window: the machine slept in between.
    fn is_stale(&self, ts: f64, max_step: f64) -> bool {
        self.first_ts.is_some() && !(0.0..=max_step).contains(&(ts - self.last_ts))
    }

    fn add(&mut self, snap: &Snapshot) {
        let ts = snap.system.ts;
        self.first_ts.get_or_insert(ts);
        self.last_ts = ts;
        for p in &snap.processes {
            let agg = self
                .procs
                .entry((p.pid, p.start_time))
                .or_insert_with(|| ProcAgg {
                    pid: p.pid,
                    name: p.name.clone(),
                    samples: 0,
                    cpu_sum: 0.0,
                    mem_max: 0,
                    read_sum: 0.0,
                    write_sum: 0.0,
                });
            agg.samples += 1;
            agg.cpu_sum += f64::from(p.cpu);
            agg.mem_max = agg.mem_max.max(p.mem);
            agg.read_sum += p.read_bps;
            agg.write_sum += p.write_bps;
        }
    }

    /// Time covered by the window: each sample stands for one `interval`.
    fn covered_secs(&self, interval: f64) -> f64 {
        self.first_ts
            .map_or(0.0, |first| self.last_ts - first + interval)
    }

    /// Empties the window and returns its timestamp and the rows to write: the union of the
    /// `top_n` processes by mean CPU and the `top_n` by peak memory.
    fn take(&mut self, top_n: usize) -> (f64, Vec<ProcessRow>) {
        let ts = self.last_ts;
        self.first_ts = None;
        let rows: Vec<ProcessRow> = self
            .procs
            .drain()
            .map(|(_, a)| {
                let n = f64::from(a.samples.max(1));
                ProcessRow {
                    pid: a.pid,
                    name: a.name,
                    cpu: (a.cpu_sum / n) as f32,
                    mem: a.mem_max,
                    read_bps: a.read_sum / n,
                    write_bps: a.write_sum / n,
                }
            })
            .collect();
        let mut keep: HashSet<usize> = HashSet::new();
        let mut order: Vec<usize> = (0..rows.len()).collect();
        order.sort_by(|&a, &b| rows[b].cpu.total_cmp(&rows[a].cpu));
        keep.extend(order.iter().take(top_n));
        order.sort_by_key(|&i| std::cmp::Reverse(rows[i].mem));
        keep.extend(order.iter().take(top_n));
        let rows = rows
            .into_iter()
            .enumerate()
            .filter_map(|(i, r)| keep.contains(&i).then_some(r))
            .collect();
        (ts, rows)
    }
}

/// The values of the settings that one cycle needs.
struct Tuning {
    persist_every_secs: f64,
    persist_process_secs: f64,
    top_n: usize,
    window_secs: f64,
    flush_interval_secs: u32,
    flush_max_rows: u32,
}

/// Where a cycle gets its snapshot from. The real source is the [`Sampler`]; tests inject a
/// fixed one so that they never depend on the processes of the machine they run on.
pub trait SnapshotSource {
    fn sample(&mut self) -> Snapshot;
}

impl SnapshotSource for Sampler {
    fn sample(&mut self) -> Snapshot {
        Sampler::sample(self)
    }
}

/// The collector: one instance owns the sampler, the history, the analyzer and the database.
pub struct Collector {
    ctx: RunContext,
    source: Box<dyn SnapshotSource>,
    history: History,
    analyzer: Analyzer,
    /// The usual ranges the analyzer compares the alerts with: the task of the job host that
    /// rebuilds them replaces the set when it is done.
    baseline: SharedBaseline,
    /// When the host creates that task.
    baseline_task: Recurring,
    exe_watcher: ExeWatcher,
    watch_executables_enabled: bool,
    notifications: Notifications,
    db_path: PathBuf,
    store: Option<Store>,
    /// Published storage error: the open, write and maintenance failures and the dropped rows,
    /// in that order.
    store_error: Option<String>,
    open_error: Option<String>,
    /// Cleared only by a maintenance that succeeds.
    maintenance_error: Option<String>,
    /// The write buffer: decides the writes and keeps the write failure until a write works.
    flusher: Flusher,
    /// Wall time of the next attempt to open the database, while it is closed.
    next_store_retry: Option<f64>,
    agg: ProcessAggregator,
    last_system_write: Option<f64>,
    next_maintenance: Option<f64>,
    /// True once a maintenance was started (the first one forces a write before it).
    maintenance_started: bool,
    last_maintenance_ts: Option<f64>,
    /// Read when the database opens and after each write or maintenance, not at every cycle.
    store_bytes: u64,
    /// Whether this run is marked in the history (see [`Collector::track_run`]).
    run_tracked: bool,
    /// The held-back maintenance was said in the log (once per episode).
    fault_logged: bool,
    /// Runs the background tasks, a step at a time, between two sleeps of the loop.
    jobs: JobDriver,
    pid: u32,
}

impl Collector {
    /// Builds a collector writing to the database at `db_path`. A database that cannot be opened
    /// is not fatal: the error is published in the status and the opening is retried later.
    pub fn new(ctx: RunContext, db_path: PathBuf, source: impl SnapshotSource + 'static) -> Self {
        let window = read_lock(&ctx.settings).memory_window_secs;
        let flusher = Flusher::new(ctx.flush.clone());
        let mut jobs = JobDriver::new(ctx.jobs.clone());
        let baseline = SharedBaseline::default();
        jobs.register(
            JobKind::BaselineRefresh,
            baseline_work_factory(db_path.clone(), baseline.clone()),
        );
        let mut collector = Self {
            ctx,
            source: Box::new(source),
            history: History::new(window),
            analyzer: Analyzer::new(),
            baseline,
            baseline_task: baseline_schedule(),
            exe_watcher: ExeWatcher::system(),
            watch_executables_enabled: true,
            notifications: Notifications::system(),
            db_path,
            store: None,
            store_error: None,
            open_error: None,
            maintenance_error: None,
            flusher,
            next_store_retry: None,
            agg: ProcessAggregator::default(),
            last_system_write: None,
            next_maintenance: None,
            maintenance_started: false,
            last_maintenance_ts: None,
            store_bytes: 0,
            run_tracked: false,
            fault_logged: false,
            jobs,
            pid: std::process::id(),
        };
        collector.open_store();
        collector
    }

    /// The tasks of the collector, shared with its IPC server.
    pub fn jobs(&self) -> Arc<JobHost> {
        self.ctx.jobs.clone()
    }

    /// Sets the work that runs a kind of task.
    pub fn register_job_work(&mut self, kind: JobKind, factory: WorkFactory) {
        self.jobs.register(kind, factory);
    }

    /// Replaces where the tasks read the machine from (tests inject theirs).
    pub fn set_job_environment(&mut self, source: impl Fn() -> Environment + Send + 'static) {
        self.jobs.set_environment(source);
    }

    /// Keeps the tasks in `jobs.json` next to the database, and puts back in the plan those
    /// that were running when the last collector stopped. Only for the collector that stays:
    /// a `--once` run next to it must not read, let alone write, its file.
    pub fn start_jobs(&mut self) {
        let path = self
            .db_path
            .with_file_name(kernelpulse_core::jobs::store::FILE_NAME);
        self.ctx.jobs.attach(path, now_ts());
    }

    /// Advances the task that runs by one step of at most [`crate::jobs::JOB_STEP_BUDGET`];
    /// true when a step ran. The loop calls it between two sleeps. Nothing runs, and what was
    /// running goes back in the plan, while `Settings.insights.enabled` is false.
    pub fn advance_jobs(&mut self) -> bool {
        let enabled = read_lock(&self.ctx.settings).insights.enabled;
        self.jobs.advance(enabled)
    }

    /// Stops the new-application and impersonation checks (tests that need a quiet database:
    /// processes of the machine start and stop while they run).
    pub fn disable_executable_watch(&mut self) {
        self.watch_executables_enabled = false;
    }

    /// Replaces the desktop notification back-end (tests observe what would be shown).
    pub fn set_notifier(&mut self, notifier: Box<dyn Notifier>) {
        self.notifications = Notifications::new(notifier);
    }

    /// Marks this run in the history until [`Collector::finish`], so that the next collector can
    /// tell that this one was killed; the log says so when the previous one was. Only for the
    /// collector that stays: `--once` may run next to it.
    pub fn track_run(&mut self) {
        self.run_tracked = true;
        self.mark_run();
    }

    /// Does nothing without a database: the mark is set when it opens.
    fn mark_run(&self) {
        let Some(store) = self.store.as_ref().filter(|_| self.run_tracked) else {
            return;
        };
        match store.begin_run(now_ts()) {
            Ok(false) => {}
            Ok(true) => {
                let last = store
                    .last_record_ts()
                    .ok()
                    .flatten()
                    .and_then(|ts| store.utc_text(ts).ok());
                log::warn!(
                    "the previous collector did not stop cleanly (killed, crash or power loss); \
                     last record in the history: {}",
                    last.as_deref().unwrap_or("none")
                );
            }
            Err(e) => log::warn!("cannot mark the run in the history: {e:#}"),
        }
    }

    fn open_store(&mut self) {
        match Store::open(&self.db_path) {
            Ok(store) => {
                self.store_bytes = store.size_bytes().unwrap_or(0);
                self.store = Some(store);
                self.open_error = None;
                self.mark_run();
            }
            Err(e) => self.open_error = Some(format!("{e:#}")),
        }
        self.refresh_store_error();
    }

    /// Publishes the storage errors (open, write, maintenance, dropped rows: every one that
    /// holds, in that order), logging only when they change.
    fn refresh_store_error(&mut self) {
        let parts: Vec<String> = [
            self.open_error.clone(),
            self.flusher.error().map(str::to_string),
            self.maintenance_error.clone(),
            self.flusher.drop_notice(),
        ]
        .into_iter()
        .flatten()
        .collect();
        let error = (!parts.is_empty()).then(|| parts.join("; "));
        if error != self.store_error {
            match &error {
                Some(e) => log::warn!("history storage problem: {e}"),
                None => log::info!("history storage is working again"),
            }
            self.store_error = error;
        }
    }

    fn tuning(&self) -> Tuning {
        let s = read_lock(&self.ctx.settings);
        Tuning {
            persist_every_secs: s.persist_every_secs,
            persist_process_secs: s.persist_process_secs as f64,
            top_n: s.persist_top_n,
            window_secs: s.memory_window_secs,
            flush_interval_secs: s.flush_interval_secs,
            flush_max_rows: s.flush_max_rows,
        }
    }

    /// One iteration: sample, analyze, persist what is due, run the maintenance if due, then
    /// publish the live state. Never fails: problems go to the status.
    pub fn cycle(&mut self) {
        let snap = self.source.sample();
        let ts = snap.system.ts;
        let interval_ms = clamp_interval_ms(self.ctx.cadence.load(Ordering::Relaxed));
        let interval = f64::from(interval_ms) / 1000.0;
        let tuning = self.tuning();

        self.history.window_secs = tuning.window_secs;
        self.history.set_expected_interval(interval);
        let events = self.history.push(&snap);
        let settings = self.ctx.settings.clone();
        let fresh = {
            let cfg = read_lock(&settings);
            let mut fresh = self
                .analyzer
                .run(&self.history, &events, snap.system.mem_total, &cfg);
            fresh.extend(self.watch_executables(&snap, ts, &cfg));
            fresh
        };

        // Notifications first: they never wait for the write buffer.
        self.notify(&fresh, ts);
        self.persist(&snap, &events, &fresh, &tuning, interval);
        let maintenance_requested = self.ctx.maintenance_now.swap(false, Ordering::SeqCst);
        let write_point = self.flush_if_due(ts, interval, maintenance_requested);
        self.maintain(ts, interval, maintenance_requested, write_point);
        self.refresh_usual(ts);
        self.flusher.publish(ts);
        self.refresh_store_error();
        self.publish(snap, events, interval_ms);
    }

    /// New applications and impersonations (T29): looks at the executables of the processes and
    /// advances the deferred hashing. Needs the database; without it nothing is checked.
    fn watch_executables(&mut self, snap: &Snapshot, now: f64, cfg: &Settings) -> Vec<Anomaly> {
        let Some(store) = self
            .store
            .as_ref()
            .filter(|_| self.watch_executables_enabled)
        else {
            return Vec::new();
        };
        let mut found = Vec::new();
        match self.exe_watcher.observe(store, &snap.processes, now) {
            Ok(v) => found.extend(v),
            Err(e) => log::warn!("executable check failed: {e:#}"),
        }
        match self.exe_watcher.hash_step(store, now) {
            Ok(v) => found.extend(v),
            Err(e) => log::warn!("executable hashing failed: {e:#}"),
        }
        self.analyzer.admit(&self.history, cfg, found)
    }

    /// Desktop notifications: the startup warnings (once) and the new critical anomalies, under
    /// the policy of [`Notifications`]. The delays it keeps are read from the database before the
    /// first decision and written back when they change.
    fn notify(&mut self, fresh: &[Anomaly], now: f64) {
        // The settings are read at every cycle: a reload (or a snooze) applies without a restart.
        let (enabled, lang) = {
            let s = read_lock(&self.ctx.settings);
            self.notifications.apply_settings(&s, now);
            (s.notifications, s.language)
        };
        let lang = resolve_lang(lang);
        let interval = f64::from(clamp_interval_ms(self.ctx.cadence.load(Ordering::Relaxed)));
        self.notifications.set_expected_interval(interval / 1000.0);
        if let Some(store) = &self.store {
            self.notifications.load_from(store, now);
        }
        self.notifications
            .on_startup(&self.ctx.startup_warnings, enabled, lang);
        // An anomaly put aside during a grace period is notified only if its episode is still
        // detected (listed and not merely held) when the grace period ends.
        let analyzer = &self.analyzer;
        let still_active = |a: &Anomaly| {
            !analyzer.is_held(a)
                && analyzer
                    .active
                    .iter()
                    .any(|x| x.pid == a.pid && x.kind == a.kind && x.since == a.since)
        };
        self.notifications
            .on_anomalies(fresh, &still_active, now, enabled, lang);
        if let Some(store) = &self.store {
            self.notifications.save_to(store, now);
        }
    }

    /// Puts the rows of the cycle in the write buffer: events and anomalies at once, system
    /// rows every `persist_every_secs`, per-process windows every `persist_process_secs`. After
    /// a time gap (the machine slept), what was gathered before it is written first.
    fn persist(
        &mut self,
        snap: &Snapshot,
        events: &[ProcEvent],
        fresh: &[Anomaly],
        tuning: &Tuning,
        interval: f64,
    ) {
        let ts = snap.system.ts;
        if self.store.is_none() {
            match self.next_store_retry {
                None => self.next_store_retry = Some(ts + STORE_RETRY_SECS),
                Some(at) if ts >= at => {
                    self.next_store_retry = Some(ts + STORE_RETRY_SECS);
                    self.open_store();
                }
                Some(_) => {}
            }
        }
        self.flusher
            .configure(tuning.flush_interval_secs, tuning.flush_max_rows);

        // The flusher checks every cycle; the aggregator's own check holds while it has a
        // window. Both use the same rule.
        let max_step = gap_threshold(interval);
        let resumed = self.flusher.resumes_after_gap(ts, max_step);
        if resumed || self.agg.is_stale(ts, max_step) {
            self.take_process_window(tuning.top_n);
            self.flush(ts, FlushReason::TimeGap);
        }

        let mut rows: Vec<PendingRow> = Vec::with_capacity(events.len() + fresh.len() + 1);
        rows.extend(events.iter().cloned().map(PendingRow::Event));
        rows.extend(fresh.iter().cloned().map(PendingRow::Anomaly));
        let system_due = self
            .last_system_write
            .is_none_or(|last| cadence_reached(ts - last, tuning.persist_every_secs, interval));
        if system_due {
            self.last_system_write = Some(ts);
            rows.push(PendingRow::System(snap.system.clone()));
        }
        self.flusher.push(rows);

        self.agg.add(snap);
        if cadence_reached(
            self.agg.covered_secs(interval),
            tuning.persist_process_secs,
            interval,
        ) {
            self.take_process_window(tuning.top_n);
        }
    }

    /// Moves the current per-process window, if any, to the write buffer.
    fn take_process_window(&mut self, top_n: usize) {
        if self.agg.is_empty() {
            return;
        }
        let (ts, rows) = self.agg.take(top_n);
        self.flusher.push([PendingRow::Processes { ts, rows }]);
    }

    /// Writes the buffer, after the hashes of executables computed since the last write (their
    /// own transaction: a failure keeps them for the next write and does not hold the buffer
    /// back). The size of the database is read again after a write.
    fn flush(&mut self, ts: f64, reason: FlushReason) -> FlushStep {
        if let Some(store) = &self.store
            && let Err(e) = self.exe_watcher.write_hashes(store)
        {
            log::warn!("cannot write the hashes of executables, kept for the next write: {e:#}");
        }
        let step = self.flusher.flush(self.store.as_mut(), ts, reason);
        if matches!(step, FlushStep::Done { .. })
            && let Some(bytes) = self.store.as_ref().and_then(|s| s.size_bytes().ok())
        {
            self.store_bytes = bytes;
        }
        step
    }

    /// Has the host create the task that rebuilds the usual ranges when it is due (about once
    /// an hour; the job host runs it, a step at a time), and hands the analyzer the set the last
    /// finished build left. Nothing is created while the local analysis is off.
    fn refresh_usual(&mut self, ts: f64) {
        if self.store.is_some() {
            let enabled = read_lock(&self.ctx.settings).insights.enabled;
            self.baseline_task.tick(&self.ctx.jobs, ts, enabled);
        }
        let set = self.baseline.get();
        if !Arc::ptr_eq(&set, self.analyzer.usual()) {
            self.analyzer.set_usual(set);
        }
    }

    /// The usual ranges the analyzer works with.
    pub fn usual(&self) -> Arc<BaselineSet> {
        self.analyzer.usual().clone()
    }

    /// Applies the write triggers of the end of a cycle ("Write now", maintenance about to
    /// run, nearly full buffer, interval elapsed, retry of a failed write). Returns true at a
    /// write point (a write was tried or the interval elapsed), which the periodic maintenance
    /// follows.
    fn flush_if_due(&mut self, ts: f64, interval: f64, maintenance_requested: bool) -> bool {
        let requested = self.ctx.flush.take_request();
        let first_maintenance = self.store.is_some()
            && !self.maintenance_started
            && ts
                >= *self
                    .next_maintenance
                    .get_or_insert(ts + FIRST_MAINTENANCE_DELAY_SECS);
        let interval_due = self.flusher.interval_elapsed(ts, interval);
        let reason = if requested {
            Some(FlushReason::Request)
        } else if maintenance_requested {
            Some(FlushReason::MaintenanceNow)
        } else if first_maintenance {
            Some(FlushReason::Maintenance)
        } else if self.flusher.is_full() {
            Some(FlushReason::Cap)
        } else if interval_due {
            Some(FlushReason::Interval)
        } else if self.flusher.retry_pending() {
            Some(FlushReason::Retry)
        } else {
            None
        };
        let step = reason.map(|reason| self.flush(ts, reason));
        if requested {
            let step = step.unwrap_or(FlushStep::Skipped);
            self.flusher.answer_request(step, ts, self.store.is_some());
        }
        interval_due || step.is_some_and(|step| step != FlushStep::Skipped)
    }

    /// Runs the maintenance when asked for, or when due at a write point (the first one 60 s
    /// after the start, then every [`maintenance_every_secs`]). The periodic one writes only
    /// what changed ([`Store::periodic_maintenance`]); the one asked for is the full one.
    ///
    /// A periodic one is due half a cycle (`interval`, s) early per write of its period: each
    /// write may fire up to half a cycle before its own interval is over, so after an hour of
    /// 5 min writes the write that should carry the maintenance can be that much early;
    /// otherwise it would push the maintenance to the next write. Writes are never closer than
    /// one cycle, and the allowance never exceeds half the time between two writes: past that,
    /// the next write is the nearer one (a slow cycle with the 30 s preset would otherwise run
    /// the maintenance at every write).
    fn maintain(&mut self, ts: f64, interval: f64, requested: bool, write_point: bool) {
        // A request is taken even when there is nothing to run it on, so that the interface
        // that asked is told instead of waiting.
        if self.store.is_none() {
            if requested {
                self.ctx
                    .maintenance_log
                    .record(Err("the history database is not available".to_string()));
            }
            return;
        }
        let due_at = *self
            .next_maintenance
            .get_or_insert(ts + FIRST_MAINTENANCE_DELAY_SECS);
        let flush_every = self.flusher.interval_secs();
        let every = maintenance_every_secs(flush_every);
        let periodic = if self.maintenance_started {
            let write_every = flush_every.max(interval);
            let writes = (every / write_every).round().max(1.0);
            let early = (writes * interval / 2.0).min(write_every / 2.0);
            write_point && ts >= due_at - early
        } else {
            ts >= due_at
        };
        if !requested && !periodic {
            return;
        }
        self.maintenance_started = true;
        self.next_maintenance = Some(ts + every);
        if let Some(reason) = self.retention_held_back() {
            // Nothing is deleted on the word of a guess; the collection goes on.
            self.next_maintenance = Some(ts + SETTINGS_RETRY_SECS);
            self.maintenance_error = Some(reason.clone());
            if requested {
                self.ctx.maintenance_log.record(Err(reason));
            }
            return;
        }
        let policy = read_lock(&self.ctx.settings).retention.clone();
        let Some(store) = self.store.as_mut() else {
            return;
        };
        let outcome = if requested {
            store.maintenance(ts, &policy)
        } else {
            store.periodic_maintenance(ts, &policy)
        };
        match &outcome {
            Ok(report) => {
                self.last_maintenance_ts = Some(ts);
                self.store_bytes = report.size_bytes;
                self.maintenance_error = None;
            }
            Err(e) => self.maintenance_error = Some(format!("maintenance failed: {e:#}")),
        }
        if requested {
            self.ctx
                .maintenance_log
                .record(outcome.map_err(|e| format!("maintenance failed: {e:#}")));
        }
    }

    /// Why no maintenance may run: the settings file could not be read, so the retention policy
    /// is the default, not the user's. The file is read again first, and the settings it holds
    /// replace those in force once it can be read.
    fn retention_held_back(&mut self) -> Option<String> {
        if read_lock(&self.ctx.settings_fault).is_none() {
            return None;
        }
        let old_background = read_lock(&self.ctx.settings).background_interval_ms;
        let fresh = read_again(
            &*self.ctx.settings_reader,
            &self.ctx.settings,
            &self.ctx.settings_fault,
        );
        let fault = read_lock(&self.ctx.settings_fault).clone();
        if let Some(fault) = fault {
            let reason = format!(
                "maintenance skipped, nothing is deleted: settings.json cannot be read ({fault})"
            );
            if !std::mem::replace(&mut self.fault_logged, true) {
                log::warn!("{reason}; the history is kept and read again later");
            }
            return Some(reason);
        }
        log::info!("settings.json can be read again, maintenance resumes");
        self.fault_logged = false;
        // The interval of the defaults was in force: follow the file, unless an interface asked
        // for a faster one.
        let cadence = &self.ctx.cadence;
        if cadence.load(Ordering::Relaxed) == clamp_interval_ms(old_background) {
            cadence.store(
                clamp_interval_ms(fresh.background_interval_ms),
                Ordering::Relaxed,
            );
        }
        *self
            .ctx
            .settings
            .write()
            .unwrap_or_else(PoisonError::into_inner) = fresh;
        None
    }

    /// Replaces the live state: the new snapshot, every active anomaly, the events detected by
    /// this cycle only, and the status.
    fn publish(&mut self, snap: Snapshot, events: Vec<ProcEvent>, interval_ms: u32) {
        let own = snap.processes.iter().find(|p| p.pid == self.pid);
        let status = CollectorStatus {
            pid: self.pid,
            interval_ms,
            last_sample_ts: snap.system.ts,
            store_error: self.store_error.clone(),
            self_cpu: own.map_or(0.0, |p| p.cpu),
            self_rss: own.map_or(0, |p| p.mem),
            store_bytes: self.store_bytes,
            last_maintenance_ts: self.last_maintenance_ts,
            warnings: self.ctx.startup_warnings.clone(),
        };
        let mut live = self
            .ctx
            .live
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        live.snapshot = snap;
        live.anomalies = self.analyzer.active.clone();
        live.events = events;
        live.status = status;
    }

    /// Writes what is still held in memory (the per-process window and the write buffer).
    /// Call it when the loop ends; `--once` calls it after its single cycle.
    pub fn finish(&mut self) {
        self.jobs.stop();
        let top_n = self.tuning().top_n;
        self.take_process_window(top_n);
        let ts = self.flusher.last_cycle().unwrap_or(0.0);
        self.flush(ts, FlushReason::Shutdown);
        let left = self.ctx.flush.buffer().len();
        if left > 0 {
            log::warn!("{left} history rows could not be written before stopping");
        }
        if let Some(store) = self.store.as_ref().filter(|_| self.run_tracked)
            && let Err(e) = store.end_run()
        {
            log::warn!("cannot mark the clean stop in the history: {e:#}");
        }
        self.refresh_store_error();
        self.ctx
            .live
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .status
            .store_error = self.store_error.clone();
    }
}

/// True when `elapsed` has reached `every`, give or take half a cycle. Sample timestamps are
/// taken after a variable sampling delay, so two cycles `interval` apart are a few milliseconds
/// short of an exact multiple; comparing exactly would push the write to the next cycle.
fn cadence_reached(elapsed: f64, every: f64, interval: f64) -> bool {
    elapsed >= every - interval / 2.0
}

/// Sleeps until `until`, in slices, returning early (false) when asked to shut down. The
/// deadline is recomputed from `due` each slice, so a cadence change takes effect at once.
/// `between` runs once per slice, before the sleep: the loop gives one step to the background
/// task there, which is why a task never holds the loop for more than its step budget.
fn wait_for(shutdown: &AtomicBool, due: impl Fn() -> Instant, mut between: impl FnMut()) -> bool {
    loop {
        if shutdown.load(Ordering::Acquire) {
            return false;
        }
        if Instant::now() >= due() {
            return true;
        }
        between();
        std::thread::sleep(
            due()
                .saturating_duration_since(Instant::now())
                .min(SLEEP_SLICE),
        );
    }
}

/// Where the history lives: the data directory, which `KERNELPULSE_DATA_DIR` can move.
fn resolved_db_path() -> PathBuf {
    let dir = data_dir_with_env(&|k| std::env::var(k).ok());
    let name = kernelpulse_core::history::store::default_db_path()
        .file_name()
        .map(Path::new)
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("history.sqlite3"));
    dir.join(name)
}

/// Runs the collector on the real clock and the default database until `ctx.shutdown` is set,
/// and serves the interface over local IPC. A collector that cannot listen (another one holds the
/// socket, no usable folder) still samples and records: only the live view is missing.
pub fn run(ctx: RunContext) -> Result<()> {
    let _ipc = match IpcServer::start(ctx.ipc_config()) {
        Ok(server) => Some(server),
        Err(e) => {
            log::warn!("the interface cannot connect to this collector: {e}");
            None
        }
    };
    run_with(ctx, resolved_db_path(), Sampler::new()?)
}

/// Like [`run`], with an explicit database and snapshot source, and no IPC server.
pub fn run_with(
    ctx: RunContext,
    db_path: PathBuf,
    source: impl SnapshotSource + 'static,
) -> Result<()> {
    let shutdown = ctx.shutdown.clone();
    let cadence = ctx.cadence.clone();
    let mut collector = Collector::new(ctx, db_path, source);
    collector.track_run();
    collector.start_jobs();
    let start = Instant::now();
    if wait_for(&shutdown, || start + FIRST_SAMPLE_DELAY, || {}) {
        loop {
            let started = Instant::now();
            collector.cycle();
            let interval = || {
                started
                    + Duration::from_millis(u64::from(clamp_interval_ms(
                        cadence.load(Ordering::Relaxed),
                    )))
            };
            if !wait_for(&shutdown, interval, || {
                collector.advance_jobs();
            }) {
                break;
            }
        }
    }
    // Before the last write, which the end of the session may cut short.
    log::info!("stopping: {}", stop_reason().unwrap_or(StopReason::Request));
    collector.finish();
    Ok(())
}

/// Time between two periodic maintenances: one hour, or the write interval when it is longer.
fn maintenance_every_secs(flush_interval_secs: f64) -> f64 {
    MAINTENANCE_EVERY_SECS.max(flush_interval_secs)
}

/// Takes one sample, writes it to the default database and returns (`--once`).
pub fn run_once(settings: Settings) -> Result<()> {
    let ctx = RunContext::new(settings, Vec::new());
    let live = ctx.live.clone();
    let mut collector = Collector::new(ctx, resolved_db_path(), Sampler::new()?);
    std::thread::sleep(FIRST_SAMPLE_DELAY);
    collector.cycle();
    collector.finish();
    let error = read_lock(&live).status.store_error.clone();
    if let Some(e) = error {
        bail!("the sample could not be stored: {e}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use kernelpulse_core::config::Os;
    use kernelpulse_core::history::known_exe::ExeProbe;
    use kernelpulse_core::identity::{AppIdentity, Signature};
    use kernelpulse_core::model::{ProcInfo, ProcState, SystemStats};

    use super::*;
    use crate::notify::Notifier;

    /// One program, sampled every 5 s.
    struct OneProgram {
        ts: f64,
        exe: String,
    }

    impl SnapshotSource for OneProgram {
        fn sample(&mut self) -> Snapshot {
            self.ts += 5.0;
            Snapshot {
                extras: Default::default(),
                system: SystemStats {
                    ts: self.ts,
                    mem_total: 8 << 30,
                    ..SystemStats::default()
                },
                processes: vec![ProcInfo {
                    pid: 4_242,
                    ppid: None,
                    name: "tool".into(),
                    exe: Some(self.exe.clone()),
                    cmd: Vec::new(),
                    user: None,
                    state: ProcState::Sleeping,
                    cpu: 0.0,
                    mem: 1 << 20,
                    vmem: 0,
                    threads: None,
                    read_bps: 0.0,
                    write_bps: 0.0,
                    start_time: 1,
                    run_time: 0,
                    nice: None,
                }],
            }
        }
    }

    struct FixedHash;

    impl ExeProbe for FixedHash {
        fn identify(&self, exe: &Path) -> AppIdentity {
            AppIdentity {
                display_name: exe.display().to_string(),
                publisher: None,
                signature: Signature::Packaged {
                    manager: "dpkg".into(),
                },
                description: None,
                icon_key: None,
                package: None,
                impersonation: None,
            }
        }

        fn sha256(&self, _exe: &Path) -> Result<String> {
            Ok("cafe".into())
        }
    }

    struct Silent;

    impl Notifier for Silent {
        fn send(&self, _title: &str, _body: &str) -> Result<()> {
            Ok(())
        }
    }

    /// W7: the periodic maintenance runs every hour, or at each write when they are rarer.
    #[test]
    fn maintenance_cadence_is_hourly_or_flush_interval() {
        for (flush, every) in [
            (30.0, 3_600.0),
            (300.0, 3_600.0),
            (900.0, 3_600.0),
            (3_600.0, 3_600.0),
            (7_200.0, 7_200.0),
        ] {
            assert_eq!(
                maintenance_every_secs(flush),
                every,
                "flush every {flush} s"
            );
        }
    }

    /// W7: a computed hash is not written on its own; it goes with the next write of the
    /// buffer (here the one the first maintenance forces, 60 s after the start).
    #[test]
    fn hashes_are_written_with_the_next_buffer_write() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("tool");
        std::fs::write(&exe, b"tool").unwrap();
        let db = dir.path().join("history.sqlite3");
        let source = OneProgram {
            ts: 1_700_000_000.0,
            exe: exe.to_string_lossy().into_owned(),
        };
        let mut collector = Collector::new(
            RunContext::new(Settings::default(), Vec::new()),
            db.clone(),
            source,
        );
        collector.exe_watcher = ExeWatcher::new(Arc::new(FixedHash), Os::Linux);
        collector.set_notifier(Box::new(Silent));
        let unhashed = || {
            Store::open_read_only(&db)
                .unwrap()
                .pending_hashes(10)
                .unwrap()
                .len()
        };
        // The first cycle sees the program and starts its hash; the hash is collected at the
        // same instant, however long the worker takes (bounded wait, no time passes for the
        // collector).
        collector.cycle();
        assert_eq!(collector.exe_watcher.hash_jobs_submitted(), 1);
        let now = 1_700_000_005.0;
        for _ in 0..2_000 {
            let store = collector.store.as_ref().unwrap();
            collector.exe_watcher.hash_step(store, now).unwrap();
            if !collector.exe_watcher.hashing_in_flight() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        // 40 s of cycles: no write of the buffer is due yet.
        for _ in 0..7 {
            collector.cycle();
        }
        assert_eq!(collector.exe_watcher.hash_jobs_submitted(), 1);
        assert!(!collector.exe_watcher.hashing_in_flight());
        assert_eq!(unhashed(), 1, "the hash waits for the next write");
        // The first maintenance writes the buffer, and the hash with it.
        for _ in 0..6 {
            collector.cycle();
        }
        assert_eq!(unhashed(), 0);
    }
}
