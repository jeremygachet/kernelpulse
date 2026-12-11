//! Live data source of the interface.
//!
//! Temporary in-process source: a thread samples the system, feeds the in-memory history, runs
//! the analyzer and writes the persistent history. T13 replaces it with the collector client
//! (IPC) and an in-process source that no longer persists. The sampling itself lives in
//! `kernelpulse_core::sampler`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use kernelpulse_core::analyzer::Analyzer;
use kernelpulse_core::config::Settings;
use kernelpulse_core::history::History;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::model::Snapshot;
use kernelpulse_core::sampler::Sampler;

/// State shared between the sampling thread and the UI.
pub struct Shared {
    pub snapshot: Snapshot,
    pub history: History,
    pub analyzer: Analyzer,
    pub store_error: Option<String>,
}

pub struct Collector {
    pub shared: Arc<Mutex<Shared>>,
    pub paused: Arc<AtomicBool>,
}

impl Collector {
    /// Starts the sampling thread, which persists the history in the database at `db_path`.
    pub fn spawn(
        settings: Arc<RwLock<Settings>>,
        ctx: eframe::egui::Context,
        db_path: PathBuf,
    ) -> Self {
        let window = settings
            .read()
            .map(|s| s.memory_window_secs)
            .unwrap_or(600.0);
        let shared = Arc::new(Mutex::new(Shared {
            snapshot: Snapshot::default(),
            history: History::new(window),
            analyzer: Analyzer::new(),
            store_error: None,
        }));
        let paused = Arc::new(AtomicBool::new(false));

        let (sh, pa, st) = (shared.clone(), paused.clone(), settings);
        std::thread::Builder::new()
            .name("collector".into())
            .spawn(move || run(sh, pa, st, ctx, db_path))
            .expect("failed to start the collector thread");

        Self { shared, paused }
    }

    /// Collector without a thread, frozen on `snapshot`: the data never changes and nothing
    /// touches the system or the disk. Used by the GUI tests.
    pub fn fixed(snapshot: Snapshot) -> Self {
        let mut history = History::new(600.0);
        history.push(&snapshot);
        let shared = Arc::new(Mutex::new(Shared {
            snapshot,
            history,
            analyzer: Analyzer::new(),
            store_error: None,
        }));
        Self {
            shared,
            paused: Arc::new(AtomicBool::new(false)),
        }
    }
}

fn run(
    shared: Arc<Mutex<Shared>>,
    paused: Arc<AtomicBool>,
    settings: Arc<RwLock<Settings>>,
    ctx: eframe::egui::Context,
    db_path: PathBuf,
) {
    let mut store = match Store::open(&db_path) {
        Ok(s) => Some(s),
        Err(e) => {
            log::error!("persistent history unavailable: {e:#}");
            if let Ok(mut g) = shared.lock() {
                g.store_error = Some(format!("{e:#}"));
            }
            None
        }
    };

    let mut sampler = match Sampler::new() {
        Ok(s) => s,
        Err(e) => {
            log::error!("system collection failed: {e:#}");
            if let Ok(mut g) = shared.lock() {
                g.store_error = Some(format!("system collection failed: {e:#}"));
            }
            return;
        }
    };
    let mut last_persist = Instant::now() - Duration::from_secs(3600);
    let mut last_maintenance = Instant::now() - Duration::from_secs(86_400);

    loop {
        let cfg = settings.read().map(|s| s.clone()).unwrap_or_default();
        std::thread::sleep(Duration::from_millis(cfg.refresh_ms.max(200)));
        if paused.load(Ordering::Relaxed) {
            continue;
        }

        let snap = sampler.sample();

        let (events, fresh) = {
            let Ok(mut g) = shared.lock() else { return };
            g.history.window_secs = cfg.memory_window_secs;
            let events = g.history.push(&snap);
            let mem_total = snap.system.mem_total;
            let Shared {
                history, analyzer, ..
            } = &mut *g;
            let fresh = analyzer.run(history, &events, mem_total, &cfg);
            g.snapshot = snap.clone();
            (events, fresh)
        };

        if let Some(store) = store.as_mut() {
            let mut result = store
                .record_events(&events)
                .and_then(|_| store.record_anomalies(&fresh));
            if result.is_ok() && last_persist.elapsed().as_secs_f64() >= cfg.persist_every_secs {
                result = store.record_snapshot(&snap, cfg.persist_top_n);
                last_persist = Instant::now();
            }
            if result.is_ok() && last_maintenance.elapsed() > Duration::from_secs(3600) {
                result = store
                    .maintenance(snap.system.ts, &cfg.retention)
                    .map(|_| ());
                last_maintenance = Instant::now();
            }
            if let Err(e) = result {
                log::warn!("history write failed: {e:#}");
                if let Ok(mut g) = shared.lock() {
                    g.store_error = Some(format!("{e:#}"));
                }
            }
        }

        ctx.request_repaint();
    }
}
