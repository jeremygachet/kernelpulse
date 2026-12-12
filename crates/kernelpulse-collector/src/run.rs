//! Owned by T04 (the loop); T13 adds the IPC server and T20 the notifications.
//!
//! The collector loop: sample, update the in-memory history, analyze, persist, publish the live
//! state. One [`Collector::cycle`] is one iteration; [`run`] repeats it until asked to stop.
//!
//! Persistence cadence (what keeps the database small): system rows every
//! `persist_every_secs`; per-process rows are aggregated in memory (mean CPU, peak memory, mean
//! I/O rates) and written every `persist_process_secs`, not at every cycle.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use kernelpulse_core::analyzer::{Analyzer, Anomaly};
use kernelpulse_core::config::Settings;
use kernelpulse_core::history::known_exe::ExeWatcher;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::history::store::persist::ProcessRow;
use kernelpulse_core::history::{History, gap_threshold};
use kernelpulse_core::ipc::server::{IpcServer, MaintenanceLog, ServerConfig};
use kernelpulse_core::ipc::{CollectorStatus, LiveState};
use kernelpulse_core::model::{Pid, ProcEvent, Snapshot};
use kernelpulse_core::sampler::Sampler;

use crate::data_dir_with_env;
use crate::notify::{Notifications, resolve_lang};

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
    /// Stable warning keys found at startup (for example `autostart_hash_changed`).
    pub startup_warnings: Vec<String>,
}

impl RunContext {
    /// A context for `settings`, with the cadence set to the background interval.
    pub fn new(settings: Settings, startup_warnings: Vec<String>) -> Self {
        let cadence = clamp_interval_ms(settings.background_interval_ms);
        Self {
            settings: Arc::new(RwLock::new(settings)),
            shutdown: Arc::new(AtomicBool::new(false)),
            cadence: Arc::new(AtomicU32::new(cadence)),
            live: Arc::new(RwLock::new(LiveState::default())),
            maintenance_now: Arc::new(AtomicBool::new(false)),
            maintenance_log: Arc::new(MaintenanceLog::default()),
            startup_warnings,
        }
    }

    /// The configuration of the IPC server that serves this collector: it shares the live
    /// state, the cadence, the settings and the maintenance request of the context.
    pub fn ipc_config(&self) -> ServerConfig {
        let mut config = ServerConfig::new(
            self.live.clone(),
            self.cadence.clone(),
            self.settings.clone(),
            self.maintenance_now.clone(),
        );
        config.maintenance_log = self.maintenance_log.clone();
        config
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
/// First maintenance this long after the start (not during the startup burst), then periodically.
const FIRST_MAINTENANCE_DELAY_SECS: f64 = 60.0;
const MAINTENANCE_EVERY_SECS: f64 = 600.0;
/// A database that could not be opened is tried again this often.
const STORE_RETRY_SECS: f64 = 60.0;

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
}

/// The kinds of rows the collector writes; each keeps its own failure state.
#[derive(Clone, Copy)]
enum WriteKind {
    Events,
    Anomalies,
    System,
    Processes,
}

const WRITE_KINDS: usize = 4;

/// What the writes of one cycle did, per kind: `None` when nothing was written (an empty batch
/// or a write that is not due proves nothing about the database), `Some(None)` when a write
/// succeeded, `Some(Some(error))` when it failed.
#[derive(Default)]
struct WriteOutcome {
    kinds: [Option<Option<String>>; WRITE_KINDS],
}

/// Records the result of a write. `attempted` is false for an empty batch, which only counts
/// when it fails. A failure stays recorded even if a later write of the same kind succeeds.
fn note<T>(outcome: &mut WriteOutcome, kind: WriteKind, attempted: bool, result: Result<T>) {
    let slot = &mut outcome.kinds[kind as usize];
    match result {
        Err(e) => {
            if !matches!(slot, Some(Some(_))) {
                *slot = Some(Some(format!("{e:#}")));
            }
        }
        Ok(_) if attempted => {
            if slot.is_none() {
                *slot = Some(None);
            }
        }
        Ok(_) => {}
    }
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
    exe_watcher: ExeWatcher,
    watch_executables_enabled: bool,
    notifications: Notifications,
    db_path: PathBuf,
    store: Option<Store>,
    /// Published storage error: the open, write or maintenance failure, in that order.
    store_error: Option<String>,
    open_error: Option<String>,
    /// Per kind of rows; each is cleared only by a write of that kind that really succeeds, so a
    /// cycle that attempts no write (or writes another kind) does not hide a failure.
    write_errors: [Option<String>; WRITE_KINDS],
    /// Cleared only by a maintenance that succeeds.
    maintenance_error: Option<String>,
    /// Wall time of the next attempt to open the database, while it is closed.
    next_store_retry: Option<f64>,
    agg: ProcessAggregator,
    last_system_write: Option<f64>,
    next_maintenance: Option<f64>,
    last_maintenance_ts: Option<f64>,
    store_bytes: u64,
    pid: u32,
}

impl Collector {
    /// Builds a collector writing to the database at `db_path`. A database that cannot be opened
    /// is not fatal: the error is published in the status and the opening is retried later.
    pub fn new(ctx: RunContext, db_path: PathBuf, source: impl SnapshotSource + 'static) -> Self {
        let window = read_lock(&ctx.settings).memory_window_secs;
        let mut collector = Self {
            ctx,
            source: Box::new(source),
            history: History::new(window),
            analyzer: Analyzer::new(),
            exe_watcher: ExeWatcher::system(),
            watch_executables_enabled: true,
            notifications: Notifications::system(),
            db_path,
            store: None,
            store_error: None,
            open_error: None,
            write_errors: Default::default(),
            maintenance_error: None,
            next_store_retry: None,
            agg: ProcessAggregator::default(),
            last_system_write: None,
            next_maintenance: None,
            last_maintenance_ts: None,
            store_bytes: 0,
            pid: std::process::id(),
        };
        collector.open_store();
        collector
    }

    /// Stops the new-application and impersonation checks (tests that need a quiet database:
    /// processes of the machine start and stop while they run).
    pub fn disable_executable_watch(&mut self) {
        self.watch_executables_enabled = false;
    }

    fn open_store(&mut self) {
        match Store::open(&self.db_path) {
            Ok(store) => {
                self.store_bytes = store.size_bytes().unwrap_or(0);
                self.store = Some(store);
                self.open_error = None;
            }
            Err(e) => self.open_error = Some(format!("{e:#}")),
        }
        self.refresh_store_error();
    }

    /// Publishes the most relevant storage error, logging only when it changes.
    fn refresh_store_error(&mut self) {
        let error = self
            .open_error
            .clone()
            .or_else(|| self.write_errors.iter().flatten().next().cloned())
            .or_else(|| self.maintenance_error.clone());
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

        self.notify(&fresh, ts);
        self.persist(&snap, &events, &fresh, &tuning, interval);
        self.maintain(ts);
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

    /// Desktop notifications: the startup warnings (once) and the new critical anomalies.
    fn notify(&mut self, fresh: &[Anomaly], now: f64) {
        let (enabled, lang) = {
            let s = read_lock(&self.ctx.settings);
            (s.notifications, s.language)
        };
        let lang = resolve_lang(lang);
        self.notifications
            .on_startup(&self.ctx.startup_warnings, enabled, lang);
        self.notifications.on_anomalies(fresh, now, enabled, lang);
    }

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
            self.agg = ProcessAggregator::default();
            match self.next_store_retry {
                None => self.next_store_retry = Some(ts + STORE_RETRY_SECS),
                Some(at) if ts >= at => {
                    self.next_store_retry = Some(ts + STORE_RETRY_SECS);
                    self.open_store();
                }
                Some(_) => {}
            }
        }
        let Some(store) = self.store.as_mut() else {
            return;
        };
        let mut out = WriteOutcome::default();
        note(
            &mut out,
            WriteKind::Events,
            !events.is_empty(),
            store.record_events(events),
        );
        note(
            &mut out,
            WriteKind::Anomalies,
            !fresh.is_empty(),
            store.record_anomalies(fresh),
        );

        let system_due = self
            .last_system_write
            .is_none_or(|last| cadence_reached(ts - last, tuning.persist_every_secs, interval));
        if system_due {
            self.last_system_write = Some(ts);
            note(
                &mut out,
                WriteKind::System,
                true,
                store.record_system(&snap.system),
            );
            if let Ok(bytes) = store.size_bytes() {
                self.store_bytes = bytes;
            }
        }

        // A window cut by a gap is written before the new samples join it.
        if self.agg.is_stale(ts, gap_threshold(interval)) {
            flush_processes(store, &mut self.agg, tuning.top_n, &mut out);
        }
        self.agg.add(snap);
        if cadence_reached(
            self.agg.covered_secs(interval),
            tuning.persist_process_secs,
            interval,
        ) {
            flush_processes(store, &mut self.agg, tuning.top_n, &mut out);
        }
        // A cycle that wrote nothing says nothing about the database: keep the last verdict.
        for (slot, result) in self.write_errors.iter_mut().zip(out.kinds) {
            if let Some(result) = result {
                *slot = result;
            }
        }
        self.refresh_store_error();
    }

    fn maintain(&mut self, ts: f64) {
        // A request is taken even when there is nothing to run it on, so that the interface
        // that asked is told instead of waiting.
        let requested = self.ctx.maintenance_now.swap(false, Ordering::SeqCst);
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
        if !requested && ts < due_at {
            return;
        }
        self.next_maintenance = Some(ts + MAINTENANCE_EVERY_SECS);
        let policy = read_lock(&self.ctx.settings).retention.clone();
        let Some(store) = self.store.as_mut() else {
            return;
        };
        let outcome = store.maintenance(ts, &policy);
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
        self.refresh_store_error();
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

    /// Writes what is still held in memory. Call it when the loop ends.
    pub fn finish(&mut self) {
        let top_n = self.tuning().top_n;
        let Some(store) = self.store.as_mut() else {
            return;
        };
        let mut out = WriteOutcome::default();
        flush_processes(store, &mut self.agg, top_n, &mut out);
        if let Some(e) = out.kinds.into_iter().flatten().flatten().next() {
            log::warn!("final write failed: {e}");
        }
    }
}

/// True when `elapsed` has reached `every`, give or take half a cycle. Sample timestamps are
/// taken after a variable sampling delay, so two cycles `interval` apart are a few milliseconds
/// short of an exact multiple; comparing exactly would push the write to the next cycle.
fn cadence_reached(elapsed: f64, every: f64, interval: f64) -> bool {
    elapsed >= every - interval / 2.0
}

/// Writes the current window of the aggregator, if it holds anything.
fn flush_processes(
    store: &mut Store,
    agg: &mut ProcessAggregator,
    top_n: usize,
    out: &mut WriteOutcome,
) {
    if agg.is_empty() {
        return;
    }
    let (ts, rows) = agg.take(top_n);
    note(
        out,
        WriteKind::Processes,
        !rows.is_empty(),
        store.record_process_rows(ts, &rows),
    );
}

/// Sleeps until `until`, in slices, returning early (false) when asked to shut down. The
/// deadline is recomputed from `due` each slice, so a cadence change takes effect at once.
fn wait_for(shutdown: &AtomicBool, due: impl Fn() -> Instant) -> bool {
    loop {
        if shutdown.load(Ordering::Acquire) {
            return false;
        }
        let now = Instant::now();
        let due = due();
        if now >= due {
            return true;
        }
        std::thread::sleep((due - now).min(SLEEP_SLICE));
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
    let start = Instant::now();
    if wait_for(&shutdown, || start + FIRST_SAMPLE_DELAY) {
        loop {
            let started = Instant::now();
            collector.cycle();
            let interval = || {
                started
                    + Duration::from_millis(u64::from(clamp_interval_ms(
                        cadence.load(Ordering::Relaxed),
                    )))
            };
            if !wait_for(&shutdown, interval) {
                break;
            }
        }
    }
    collector.finish();
    Ok(())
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
