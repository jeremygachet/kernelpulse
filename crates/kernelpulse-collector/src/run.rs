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
use kernelpulse_core::history::store::Store;
use kernelpulse_core::history::store::persist::ProcessRow;
use kernelpulse_core::history::{History, gap_threshold};
use kernelpulse_core::ipc::{CollectorStatus, LiveState};
use kernelpulse_core::model::{Pid, ProcEvent, Snapshot};
use kernelpulse_core::sampler::Sampler;

use crate::data_dir_with_env;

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
            startup_warnings,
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

/// Remembers the first error of a series of writes.
fn note<T>(slot: &mut Option<String>, result: Result<T>) {
    if let Err(e) = result {
        slot.get_or_insert_with(|| format!("{e:#}"));
    }
}

/// The collector: one instance owns the sampler, the history, the analyzer and the database.
pub struct Collector {
    ctx: RunContext,
    sampler: Sampler,
    history: History,
    analyzer: Analyzer,
    db_path: PathBuf,
    store: Option<Store>,
    store_error: Option<String>,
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
    pub fn new(ctx: RunContext, db_path: PathBuf, sampler: Sampler) -> Self {
        let window = read_lock(&ctx.settings).memory_window_secs;
        let mut collector = Self {
            ctx,
            sampler,
            history: History::new(window),
            analyzer: Analyzer::new(),
            db_path,
            store: None,
            store_error: None,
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

    fn open_store(&mut self) {
        match Store::open(&self.db_path) {
            Ok(store) => {
                self.store_bytes = store.size_bytes().unwrap_or(0);
                self.store = Some(store);
                self.set_store_error(None);
            }
            Err(e) => self.set_store_error(Some(format!("{e:#}"))),
        }
    }

    /// Updates the published storage error, logging only when it changes.
    fn set_store_error(&mut self, error: Option<String>) {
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
        let snap = self.sampler.sample();
        let ts = snap.system.ts;
        let interval_ms = clamp_interval_ms(self.ctx.cadence.load(Ordering::Relaxed));
        let interval = f64::from(interval_ms) / 1000.0;
        let tuning = self.tuning();

        self.history.window_secs = tuning.window_secs;
        self.history.set_expected_interval(interval);
        let events = self.history.push(&snap);
        let fresh = {
            let cfg = read_lock(&self.ctx.settings);
            self.analyzer
                .run(&self.history, &events, snap.system.mem_total, &cfg)
        };

        self.persist(&snap, &events, &fresh, &tuning, interval);
        self.maintain(ts);
        self.publish(snap, events, interval_ms);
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
        let mut error = None;
        note(&mut error, store.record_events(events));
        note(&mut error, store.record_anomalies(fresh));

        let system_due = self
            .last_system_write
            .is_none_or(|last| ts - last >= tuning.persist_every_secs);
        if system_due {
            self.last_system_write = Some(ts);
            note(&mut error, store.record_system(&snap.system));
            if let Ok(bytes) = store.size_bytes() {
                self.store_bytes = bytes;
            }
        }

        // A window cut by a gap is written before the new samples join it.
        if self.agg.is_stale(ts, gap_threshold(interval)) {
            flush_processes(store, &mut self.agg, tuning.top_n, &mut error);
        }
        self.agg.add(snap);
        if self.agg.covered_secs(interval) >= tuning.persist_process_secs {
            flush_processes(store, &mut self.agg, tuning.top_n, &mut error);
        }
        self.set_store_error(error);
    }

    fn maintain(&mut self, ts: f64) {
        if self.store.is_none() {
            return;
        }
        let requested = self.ctx.maintenance_now.swap(false, Ordering::SeqCst);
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
        match store.maintenance(ts, &policy) {
            Ok(report) => {
                self.last_maintenance_ts = Some(ts);
                self.store_bytes = report.size_bytes;
            }
            Err(e) => self.set_store_error(Some(format!("maintenance failed: {e:#}"))),
        }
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
        let mut error = None;
        flush_processes(store, &mut self.agg, top_n, &mut error);
        if let Some(e) = error {
            log::warn!("final write failed: {e}");
        }
    }
}

/// Writes the current window of the aggregator, if it holds anything.
fn flush_processes(
    store: &mut Store,
    agg: &mut ProcessAggregator,
    top_n: usize,
    error: &mut Option<String>,
) {
    if agg.is_empty() {
        return;
    }
    let (ts, rows) = agg.take(top_n);
    note(error, store.record_process_rows(ts, &rows));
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

/// Runs the collector on the real clock and the default database until `ctx.shutdown` is set.
pub fn run(ctx: RunContext) -> Result<()> {
    run_with(ctx, resolved_db_path(), Sampler::new()?)
}

/// Like [`run`], with an explicit database and sampler.
pub fn run_with(ctx: RunContext, db_path: PathBuf, sampler: Sampler) -> Result<()> {
    let shutdown = ctx.shutdown.clone();
    let cadence = ctx.cadence.clone();
    let mut collector = Collector::new(ctx, db_path, sampler);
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
