//! The live data source of the interface: the collector client, the in-process fallback, and the
//! banners that tell the user which one is in use.

mod common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use egui_kittest::kittest::Queryable;
use kernelpulse::ui::App;
use kernelpulse::ui::live::{
    FallbackReason, LiveLink, LiveSource, LiveView, SourceMode, refresh_interval,
};
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::config::Settings;
use kernelpulse_core::ipc::client::PeerPolicy;
use kernelpulse_core::ipc::server::{IpcServer, MaintenanceLog, ServerConfig};
use kernelpulse_core::ipc::transport::Endpoint;
use kernelpulse_core::ipc::{LiveState, MaintenanceReport};

/// A collector running inside the test process, publishing the fixture snapshot.
struct Collector {
    // Field order is drop order: the server goes first, its folder last.
    server: IpcServer,
    _dir: tempfile::TempDir,
    endpoint: Endpoint,
    maintenance_now: Arc<AtomicBool>,
    log: Arc<MaintenanceLog>,
}

fn endpoint_in(dir: &tempfile::TempDir) -> Endpoint {
    let name = format!(
        "kernelpulse-test-{}",
        dir.path().file_name().unwrap().to_string_lossy()
    );
    Endpoint::in_dir(dir.path(), &name)
}

fn collector() -> Collector {
    let dir = tempfile::tempdir().unwrap();
    let endpoint = endpoint_in(&dir);
    let mut state = LiveState::from_snapshot(common::fixture_snapshot());
    state.anomalies = vec![Anomaly {
        pid: 961,
        name: "rustc".into(),
        kind: AnomalyKind::SustainedCpu,
        severity: Severity::Critical,
        message: "250 % of one core".into(),
        since: common::FIXTURE_TS - 600.0,
    }];
    let maintenance_now = Arc::new(AtomicBool::new(false));
    let log = Arc::new(MaintenanceLog::default());
    let mut config = ServerConfig::new(
        Arc::new(RwLock::new(state)),
        Arc::new(AtomicU32::new(5000)),
        Arc::new(RwLock::new(Settings::default())),
        maintenance_now.clone(),
    );
    config.endpoint = endpoint.clone();
    config.maintenance_log = log.clone();
    let server = IpcServer::start(config).unwrap();
    Collector {
        _dir: dir,
        endpoint,
        maintenance_now,
        log,
        server,
    }
}

fn genuine_link(endpoint: &Endpoint) -> LiveLink {
    LiveLink {
        endpoint: endpoint.clone(),
        policy: PeerPolicy::path_only([std::env::current_exe().unwrap()]),
    }
}

fn foreign_link(endpoint: &Endpoint) -> LiveLink {
    LiveLink {
        endpoint: endpoint.clone(),
        policy: PeerPolicy::path_only([PathBuf::from("/definitely/not/the/collector")]),
    }
}

/// A real history database in its own folder, and a way to tell whether anything touched it.
struct GuardedDb {
    // Held for its drop (the folder goes away with it).
    dir: tempfile::TempDir,
    path: PathBuf,
}

impl GuardedDb {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.sqlite3");
        // Creates the schema, then closes (and checkpoints) the database.
        drop(kernelpulse_core::history::store::Store::open(&path).unwrap());
        Self { dir, path }
    }

    /// Name and content of every file in the folder that holds data (database, journal, WAL...).
    /// The interface reads the history: SQLite then leaves an index of shared memory and an empty
    /// WAL behind a read-only connection. A WAL with anything in it is a write.
    fn fingerprint(&self) -> Vec<(String, Vec<u8>)> {
        let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(self.dir.path())
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    std::fs::read(entry.path()).unwrap(),
                )
            })
            .collect();
        files.retain(|(name, content)| {
            !name.ends_with("-shm") && !(name.ends_with("-wal") && content.is_empty())
        });
        files.sort();
        files
    }
}

/// A link to an endpoint nobody listens on.
fn absent_link() -> LiveLink {
    let dir = tempfile::tempdir().unwrap();
    genuine_link(&endpoint_in(&dir))
}

fn latest_within(source: &mut LiveSource, limit: Duration) -> Option<LiveView> {
    let start = Instant::now();
    while start.elapsed() < limit {
        if let Some(view) = source.latest() {
            return Some(view);
        }
    }
    None
}

#[test]
fn new_for_test_uses_a_fixed_source() {
    let app = common::test_app(None);
    let shared = app.collector.shared.lock().unwrap();
    assert_eq!(shared.mode, SourceMode::Fixed);
    assert!(!shared.snapshot.processes.is_empty());
    assert!(
        shared.history.series(801).is_some(),
        "the fixed snapshot feeds the in-memory history"
    );
}

#[test]
fn gui_falls_back_when_no_collector() {
    let db = GuardedDb::new();
    let before = db.fingerprint();
    assert!(!before.is_empty(), "the guard watches a real database");
    let app = App::new_for_test_with_source(
        common::test_settings(None),
        common::fixture_snapshot(),
        db.path.clone(),
        LiveSource::connect(&absent_link(), 300),
    );
    assert!(
        matches!(
            app.collector.shared.lock().unwrap().mode,
            SourceMode::InProcess(FallbackReason::NoCollector)
        ),
        "no server: the interface samples by itself"
    );
    // The interface runs on its own for a while: the source samples and the app draws frames.
    let mut harness = common::harness(app);
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(1500) {
        harness.run();
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        db.fingerprint(),
        before,
        "the in-process source never writes the database"
    );
}

#[test]
fn refresh_interval_is_bounded() {
    // `Instant + Duration` overflows (and panics on Windows) for an astronomical interval, and
    // a settings file can hold any number: the interval the sources add is always bounded.
    assert_eq!(refresh_interval(u64::MAX), Duration::from_secs(60));
    assert_eq!(refresh_interval(0), Duration::from_millis(200));
    assert_eq!(refresh_interval(2500), Duration::from_millis(2500));
}

#[test]
fn connecting_source_does_not_block_its_creator() {
    let running = collector();
    let started = Instant::now();
    let mut source = LiveSource::connecting(genuine_link(&running.endpoint), 1000);
    assert!(
        started.elapsed() < Duration::from_millis(200),
        "creating the source must not talk to the collector"
    );
    assert_eq!(source.mode(), SourceMode::Connecting);
    // The thread that owns the source does the connection.
    let view = latest_within(&mut source, Duration::from_secs(5)).expect("a live state");
    assert_eq!(source.mode(), SourceMode::Collector);
    assert!(!view.snapshot.processes.is_empty());
}

#[cfg(unix)]
#[test]
fn stuck_collector_does_not_block_the_creator() {
    // Something accepts on the collector's socket but never says Hello.
    let dir = tempfile::tempdir().unwrap();
    let endpoint = endpoint_in(&dir);
    let listener = std::os::unix::net::UnixListener::bind(endpoint.socket_path().unwrap()).unwrap();
    let held = std::thread::spawn(move || {
        let accepted = listener.accept();
        std::thread::sleep(Duration::from_secs(5));
        drop(accepted);
    });
    let started = Instant::now();
    let mut source = LiveSource::connecting(genuine_link(&endpoint), 1000);
    assert!(
        started.elapsed() < Duration::from_millis(200),
        "a stuck collector must not freeze the creator (took {:?})",
        started.elapsed()
    );
    assert_eq!(source.mode(), SourceMode::Connecting);
    // The owning thread gives up on it and samples by itself.
    let _ = source.latest();
    assert!(matches!(source.mode(), SourceMode::InProcess(_)));
    drop(held);
}

#[test]
fn in_process_source_produces_a_snapshot_without_persisting() {
    let mut source = LiveSource::connect(&absent_link(), 500);
    let view = latest_within(&mut source, Duration::from_secs(5)).expect("a sample");
    assert!(!view.snapshot.processes.is_empty());
    assert!(view.status.is_none(), "no collector, no collector status");
    assert!(
        view.anomalies.is_none(),
        "the anomalies are analysed locally"
    );
}

#[test]
fn rejected_collector_falls_back_in_process_with_warning() {
    let running = collector();
    let source = LiveSource::connect(&foreign_link(&running.endpoint), 1000);
    assert!(
        matches!(
            source,
            LiveSource::InProcess {
                fallback: FallbackReason::PeerRejected,
                ..
            }
        ),
        "a refused collector is not treated as an absent one"
    );
    let db = GuardedDb::new();
    let before = db.fingerprint();

    // The banner says so, in plain words.
    let app = App::new_for_test_with_source(
        common::test_settings(None),
        common::fixture_snapshot(),
        db.path.clone(),
        source,
    );
    let mut harness = common::harness(app);
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(1500) {
        harness.run();
        std::thread::sleep(Duration::from_millis(50));
    }
    harness.get_by_label_contains("unexpected program");
    assert_eq!(
        db.fingerprint(),
        before,
        "nothing is written to the database"
    );
    assert!(
        harness
            .query_by_label_contains("history is not being recorded")
            .is_none(),
        "the rejection banner replaces the absence banner"
    );
}

#[test]
fn absent_collector_shows_its_banner() {
    let app = App::new_for_test_with_source(
        common::test_settings(None),
        common::fixture_snapshot(),
        common::temp_db_path(),
        LiveSource::connect(&absent_link(), 1000),
    );
    let mut harness = common::harness(app);
    harness.run();
    harness.get_by_label_contains("history is not being recorded");
    assert!(
        harness
            .query_by_label_contains("unexpected program")
            .is_none()
    );
}

#[test]
fn banners_are_translated() {
    let mut settings = common::test_settings(None);
    settings.language = Some(kernelpulse_core::lang::Lang::Fr);
    let app = App::new_for_test_with_source(
        settings,
        common::fixture_snapshot(),
        common::temp_db_path(),
        LiveSource::connect(&absent_link(), 1000),
    );
    let mut harness = common::harness(app);
    harness.run();
    harness.get_by_label_contains("historique non enregistré");
}

#[test]
fn no_banner_with_a_fixed_source() {
    let mut harness = common::harness(common::test_app(None));
    harness.run();
    assert!(
        harness
            .query_by_label_contains("history is not being recorded")
            .is_none()
    );
    assert!(
        harness
            .query_by_label_contains("unexpected program")
            .is_none()
    );
}

#[test]
fn source_follows_a_genuine_collector() {
    let running = collector();
    let mut source = LiveSource::connect(&genuine_link(&running.endpoint), 1000);
    assert!(matches!(source, LiveSource::Collector { .. }));
    let view = latest_within(&mut source, Duration::from_secs(5)).expect("a live frame");
    assert_eq!(view.snapshot.system.ts, common::FIXTURE_TS);
    assert_eq!(view.anomalies.as_ref().map(Vec::len), Some(1));
    assert!(view.status.is_some());
    assert_eq!(running.server.client_count(), 1);
}

#[test]
fn source_falls_back_when_the_collector_goes_away() {
    let running = collector();
    let mut source = LiveSource::connect(&genuine_link(&running.endpoint), 1000);
    assert!(matches!(source, LiveSource::Collector { .. }));
    drop(running);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5)
        && !matches!(source, LiveSource::InProcess { .. })
    {
        let _ = source.latest();
    }
    assert!(
        matches!(
            source,
            LiveSource::InProcess {
                fallback: FallbackReason::NoCollector,
                ..
            }
        ),
        "the interface keeps working on its own"
    );
}

#[test]
fn maintenance_goes_through_ipc_when_a_collector_is_present() {
    let running = collector();
    // The collector loop, simulated.
    let worker = {
        let (flag, log) = (running.maintenance_now.clone(), running.log.clone());
        std::thread::spawn(move || {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(5) {
                if flag.swap(false, Ordering::SeqCst) {
                    log.record(Ok(MaintenanceReport {
                        purged_rows: 5,
                        size_bytes: 6,
                    }));
                    return true;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            false
        })
    };
    let source = LiveSource::connect(&genuine_link(&running.endpoint), 1000);
    let app = App::new_for_test_with_source(
        common::test_settings(None),
        common::fixture_snapshot(),
        common::temp_db_path(),
        source,
    );
    let report = app.maintenance.run_now().expect("the collector answers");
    assert_eq!(report.purged_rows, 5);
    assert!(worker.join().unwrap(), "the request reached the collector");
}
