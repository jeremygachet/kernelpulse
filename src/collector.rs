//! Collector thread: queries the system at regular intervals, feeds the history,
//! runs the analysis and writes to the persistent database.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind, Users};

use crate::analyzer::Analyzer;
use crate::config::Settings;
use crate::history::History;
use crate::history::store::Store;
use crate::model::{ProcInfo, ProcState, Snapshot, SystemStats, now_ts};

/// State shared between the collector thread and the UI.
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

fn map_state(s: ProcessStatus) -> ProcState {
    match s {
        ProcessStatus::Run => ProcState::Running,
        ProcessStatus::Sleep => ProcState::Sleeping,
        ProcessStatus::UninterruptibleDiskSleep => ProcState::DiskSleep,
        ProcessStatus::Stop | ProcessStatus::Tracing => ProcState::Stopped,
        ProcessStatus::Zombie | ProcessStatus::Dead => ProcState::Zombie,
        ProcessStatus::Idle => ProcState::Idle,
        _ => ProcState::Other,
    }
}

fn refresh_kind() -> ProcessRefreshKind {
    ProcessRefreshKind::nothing()
        .with_cpu()
        .with_memory()
        .with_disk_usage()
        .with_tasks()
        .with_exe(UpdateKind::OnlyIfNotSet)
        .with_cmd(UpdateKind::OnlyIfNotSet)
        .with_user(UpdateKind::OnlyIfNotSet)
}

/// Collects a snapshot from an already refreshed `System`.
fn snapshot(sys: &System, users: Option<&Users>, elapsed: f64) -> Snapshot {
    let elapsed = elapsed.max(0.001);
    let mut processes = Vec::with_capacity(sys.processes().len());
    let mut thread_count = 0usize;
    let mut running = 0usize;
    for (pid, p) in sys.processes() {
        // On Linux, sysinfo also lists threads: keep only processes.
        if p.thread_kind().is_some() {
            continue;
        }
        let threads = p.tasks().map(|t| t.len().max(1));
        thread_count += threads.unwrap_or(1);
        let state = map_state(p.status());
        if state == ProcState::Running {
            running += 1;
        }
        let du = p.disk_usage();
        processes.push(ProcInfo {
            pid: pid.as_u32(),
            ppid: p.parent().map(|pp| pp.as_u32()),
            name: p.name().to_string_lossy().into_owned(),
            exe: p.exe().map(|e| e.display().to_string()),
            cmd: p
                .cmd()
                .iter()
                .map(|c| c.to_string_lossy().into_owned())
                .collect(),
            user: p
                .user_id()
                .and_then(|uid| users?.get_user_by_id(uid))
                .map(|u| u.name().to_string()),
            state,
            cpu: p.cpu_usage(),
            mem: p.memory(),
            vmem: p.virtual_memory(),
            threads,
            read_bps: du.read_bytes as f64 / elapsed,
            write_bps: du.written_bytes as f64 / elapsed,
            start_time: p.start_time(),
            run_time: p.run_time(),
            nice: crate::actions::get_priority(pid.as_u32()),
        });
    }

    let load = System::load_average().unwrap_or_default();
    let system = SystemStats {
        ts: now_ts(),
        cpu_total: sys.global_cpu_usage(),
        per_core: sys.cpus().iter().map(|c| c.usage()).collect(),
        mem_total: sys.total_memory(),
        mem_used: sys.used_memory(),
        swap_total: sys.total_swap(),
        swap_used: sys.used_swap(),
        load: [load.one, load.five, load.fifteen],
        uptime: System::uptime().unwrap_or(0),
        proc_count: processes.len(),
        thread_count,
        running_count: running,
        host_name: System::host_name().unwrap_or_default(),
        os_name: System::long_os_version().unwrap_or_default(),
    };
    Snapshot { system, processes }
}

impl Collector {
    /// Starts the collector thread, which persists the history in the database at `db_path`.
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
            log::error!("historique persistant indisponible : {e:#}");
            if let Ok(mut g) = shared.lock() {
                g.store_error = Some(format!("{e:#}"));
            }
            None
        }
    };

    let mut sys = match System::new() {
        Ok(s) => s,
        Err(e) => {
            log::error!("system collection failed: {e}");
            if let Ok(mut g) = shared.lock() {
                g.store_error = Some(format!("collecte système impossible : {e}"));
            }
            return;
        }
    };
    let mut users = Users::new_with_refreshed_list().ok();
    sys.refresh_cpu_usage();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind());
    let mut last_refresh = Instant::now();
    let mut last_persist = Instant::now() - Duration::from_secs(3600);
    let mut last_purge = Instant::now() - Duration::from_secs(86_400);
    // The account list rarely changes: refreshed only once a minute.
    let mut last_users = Instant::now();

    loop {
        let cfg = settings.read().map(|s| s.clone()).unwrap_or_default();
        std::thread::sleep(Duration::from_millis(cfg.refresh_ms.max(200)));
        if paused.load(Ordering::Relaxed) {
            continue;
        }

        sys.refresh_cpu_usage();
        sys.refresh_memory();
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind());
        if last_users.elapsed() > Duration::from_secs(60) {
            if let Some(u) = users.as_mut() {
                u.refresh();
            }
            last_users = Instant::now();
        }
        let elapsed = last_refresh.elapsed().as_secs_f64();
        last_refresh = Instant::now();
        let snap = snapshot(&sys, users.as_ref(), elapsed);

        let (events, fresh) = {
            let Ok(mut g) = shared.lock() else { return };
            g.history.window_secs = cfg.memory_window_secs;
            let events = g.history.push(&snap);
            let mem_total = snap.system.mem_total;
            let Shared {
                history, analyzer, ..
            } = &mut *g;
            let fresh = analyzer.run(history, &events, mem_total, &cfg.thresholds);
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
            if result.is_ok() && last_purge.elapsed() > Duration::from_secs(3600) {
                result = store.purge(snap.system.ts, cfg.retention_days).map(|_| ());
                last_purge = Instant::now();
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
