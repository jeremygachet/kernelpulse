//! The History tab and the "Disk writes" section with the rows that wait in the collector's
//! write buffer (W5): curves extended to now, the delay note of the lists, the empty state, the
//! polling limits, the IPC write control and the banner of a collector of another version.

mod common;

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use kernelpulse::i18n;
use kernelpulse::ui::help::next_step::{ErrorKind, next_step};
use kernelpulse::ui::live::{FallbackReason, LiveLink, LiveSource, SourceMode};
use kernelpulse::ui::{App, Tab};
use kernelpulse_core::config::{Settings, UiMode};
use kernelpulse_core::history::SystemSample;
use kernelpulse_core::history::buffer::PendingRow;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::ipc::client::{IpcWriteControl, PeerPolicy};
use kernelpulse_core::ipc::server::{IpcServer, PendingSource, ServerConfig};
use kernelpulse_core::ipc::transport::{self, Endpoint, FrameReader, write_frame};
use kernelpulse_core::ipc::{
    FlushReport, LiveState, PROTO_VERSION, PendingInfo, PendingRows, Request, Response,
    WriteControl,
};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{SystemStats, now_ts};

// ---------------------------------------------------------------------------------------------
// Fixtures

fn system_row(ts: f64, cpu: f32) -> PendingRow {
    PendingRow::System(SystemStats {
        ts,
        cpu_total: cpu,
        mem_used: 1 << 30,
        ..SystemStats::default()
    })
}

fn info(rows: u64, since_ts: f64) -> PendingInfo {
    PendingInfo {
        rows,
        bytes: rows * 100,
        since_ts,
        next_flush_ts: since_ts + 300.0,
        dropped_total: 0,
        last_error: None,
    }
}

/// A collector simulated behind the write control: it counts its calls.
struct MockControl {
    answer: Mutex<Option<PendingRows>>,
    pending_calls: AtomicUsize,
    rows_calls: AtomicUsize,
}

impl MockControl {
    fn new(answer: Option<PendingRows>) -> Arc<Self> {
        Arc::new(Self {
            answer: Mutex::new(answer),
            pending_calls: AtomicUsize::new(0),
            rows_calls: AtomicUsize::new(0),
        })
    }

    fn rows_calls(&self) -> usize {
        self.rows_calls.load(Ordering::SeqCst)
    }

    fn calls(&self) -> usize {
        self.rows_calls() + self.pending_calls.load(Ordering::SeqCst)
    }
}

impl WriteControl for MockControl {
    fn pending(&self) -> anyhow::Result<PendingInfo> {
        self.pending_calls.fetch_add(1, Ordering::SeqCst);
        self.answer
            .lock()
            .unwrap()
            .as_ref()
            .map(|a| a.info.clone())
            .ok_or_else(|| anyhow::anyhow!("no collector"))
    }

    fn flush_now(&self) -> anyhow::Result<FlushReport> {
        anyhow::bail!("not used")
    }

    fn pending_rows(&self, _since_ts: f64) -> anyhow::Result<PendingRows> {
        self.rows_calls.fetch_add(1, Ordering::SeqCst);
        self.answer
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| anyhow::anyhow!("no collector"))
    }
}

fn app_on(db_path: &Path, tab: Tab, lang: Lang) -> App {
    let mut settings = common::test_settings(None);
    settings.language = Some(lang);
    settings.ui_mode = Some(UiMode::Advanced);
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), db_path.to_path_buf());
    app.tab = tab;
    app
}

/// A history database with a system sample every 10 s over the last 20 minutes.
fn recent_database() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.sqlite3");
    let mut store = Store::open(&path).unwrap();
    let now = now_ts();
    for i in 0..120 {
        store
            .record_system(&SystemStats {
                ts: now - 1200.0 + f64::from(i) * 10.0,
                cpu_total: 10.0,
                mem_used: 1 << 30,
                ..SystemStats::default()
            })
            .unwrap();
    }
    drop(store);
    (dir, path)
}

/// Runs frames until `done` holds (the worker threads answer a moment after they start).
fn settle(harness: &mut Harness<'static, App>, done: impl Fn(&Harness<'static, App>) -> bool) {
    for _ in 0..300 {
        harness.run();
        if done(harness) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the interface did not reach the expected state");
}

fn has_label(h: &Harness<'static, App>, text: &str) -> bool {
    h.query_by_label_contains(text).is_some()
}

/// A new sample in the shared state, as the live source delivers every few seconds.
fn new_sample(harness: &mut Harness<'static, App>) {
    harness
        .state()
        .collector
        .shared
        .lock()
        .unwrap()
        .snapshot
        .system
        .ts += 5.0;
    harness.run();
    std::thread::sleep(Duration::from_millis(20));
    harness.run();
}

/// The write buffer of a collector running in this test process, behind a real IPC server.
struct FakeBuffer {
    info: PendingInfo,
    rows: Vec<PendingRow>,
    info_calls: AtomicUsize,
}

impl WriteControl for FakeBuffer {
    fn pending(&self) -> anyhow::Result<PendingInfo> {
        self.info_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.info.clone())
    }

    fn flush_now(&self) -> anyhow::Result<FlushReport> {
        anyhow::bail!("not used")
    }
}

impl PendingSource for FakeBuffer {
    fn visit_rows(&self, visit: &mut dyn FnMut(&PendingRow) -> bool) {
        for row in &self.rows {
            if !visit(row) {
                break;
            }
        }
    }
}

struct Served {
    // Field order is drop order: the server goes first, its folder last.
    _server: IpcServer,
    _dir: tempfile::TempDir,
    endpoint: Endpoint,
    buffer: Arc<FakeBuffer>,
}

fn private_endpoint(dir: &Path) -> Endpoint {
    let name = format!(
        "kernelpulse-test-{}",
        dir.file_name().unwrap().to_string_lossy()
    );
    Endpoint::in_dir(dir, &name)
}

fn serve(info: PendingInfo, rows: Vec<PendingRow>) -> Served {
    let dir = tempfile::tempdir().unwrap();
    let endpoint = private_endpoint(dir.path());
    let buffer = Arc::new(FakeBuffer {
        info,
        rows,
        info_calls: AtomicUsize::new(0),
    });
    let mut config = ServerConfig::new(
        Arc::new(RwLock::new(LiveState::from_snapshot(
            common::fixture_snapshot(),
        ))),
        Arc::new(AtomicU32::new(5000)),
        Arc::new(RwLock::new(Settings::default())),
        Arc::new(AtomicBool::new(false)),
    );
    config.endpoint = endpoint.clone();
    config.write_buffer = Some(buffer.clone());
    Served {
        _server: IpcServer::start(config).unwrap(),
        _dir: dir,
        endpoint,
        buffer,
    }
}

fn genuine() -> PeerPolicy {
    PeerPolicy::path_only([std::env::current_exe().unwrap()])
}

/// A collector of the previous version: it refuses the greeting of this interface.
fn old_collector(dir: &Path) -> Endpoint {
    let endpoint = private_endpoint(dir);
    let listener = transport::bind(&endpoint).unwrap();
    std::thread::spawn(move || {
        while let Ok(mut stream) = transport::accept(&listener) {
            let _ = stream.set_recv_timeout(Some(Duration::from_secs(2)));
            let _ = FrameReader::default().next::<Request, _>(&mut stream);
            let _ = write_frame(
                &mut stream,
                &Response::Refused {
                    reason: format!(
                        "unsupported protocol version {PROTO_VERSION} (this collector speaks 1)"
                    ),
                },
            );
        }
    });
    endpoint
}

// ---------------------------------------------------------------------------------------------
// Polling (R12)

#[test]
fn pending_poll_is_throttled() {
    let now = now_ts();
    let control = MockControl::new(Some(PendingRows {
        info: info(1, now - 30.0),
        rows: vec![system_row(now - 30.0, 50.0)],
        truncated: false,
    }));
    let (_dir, db) = recent_database();
    let mut app = app_on(&db, Tab::History, Lang::En);
    app.retention_ui.write_control = control.clone();
    let mut harness = common::harness(app);
    settle(&mut harness, |_| control.rows_calls() >= 1);

    // Samples arrive faster than every 10 s: no other request.
    for _ in 0..5 {
        new_sample(&mut harness);
    }
    assert_eq!(control.rows_calls(), 1, "the history poll is not throttled");

    // Once the delay has elapsed, the next sample brings one more request.
    harness
        .state_mut()
        .history
        .set_pending_poll_every(Duration::ZERO);
    new_sample(&mut harness);
    settle(&mut harness, |_| control.rows_calls() >= 2);
}

#[test]
fn no_pending_request_when_history_and_flush_section_are_hidden() {
    let control = MockControl::new(Some(PendingRows::default()));
    let (_dir, db) = recent_database();
    let mut app = app_on(&db, Tab::Processes, Lang::En);
    app.retention_ui.write_control = control.clone();
    app.history.set_pending_poll_every(Duration::ZERO);
    // The samples in memory go back further than the write delay: the curves of the Processes
    // tab need nothing from the buffer.
    {
        let mut shared = app.collector.shared.lock().unwrap();
        shared.history.system = (0..=60)
            .map(|i| SystemSample {
                ts: common::FIXTURE_TS - 600.0 + f64::from(i) * 10.0,
                cpu: 10.0,
                mem_used: 1 << 30,
                gpu: None,
            })
            .collect();
    }
    let mut harness = common::harness(app);
    for _ in 0..10 {
        new_sample(&mut harness);
    }
    // The Problems and AI tabs do not ask either.
    for tab in [Tab::Problems, Tab::Ai] {
        harness.state_mut().tab = tab;
        for _ in 0..3 {
            new_sample(&mut harness);
        }
    }
    assert_eq!(control.calls(), 0, "asked while nobody looks at it");
}

#[test]
fn status_poll_is_throttled_on_retention_view() {
    // Over the real IPC: the requests are counted where the collector receives them.
    let served = serve(info(10, now_ts() - 60.0), Vec::new());
    let mut app = app_on(&common::temp_db_path(), Tab::Settings, Lang::En);
    app.retention_ui.write_control =
        Arc::new(IpcWriteControl::new(served.endpoint.clone(), genuine()));
    let mut harness = common::harness(app);
    harness.run();
    harness.get_by_label("Disk writes").scroll_to_me();
    settle(&mut harness, |h| has_label(h, "10 measurements pending"));
    assert_eq!(served.buffer.info_calls.load(Ordering::SeqCst), 1);

    for _ in 0..5 {
        new_sample(&mut harness);
    }
    assert_eq!(
        served.buffer.info_calls.load(Ordering::SeqCst),
        1,
        "asked more often than every 10 s"
    );

    // Hidden section: no request, even once the delay has elapsed (the Processes tab has requests
    // of its own, for its curves).
    harness
        .state_mut()
        .retention_ui
        .set_flush_poll_every(Duration::ZERO);
    harness.state_mut().tab = Tab::Problems;
    for _ in 0..3 {
        new_sample(&mut harness);
    }
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(served.buffer.info_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn status_line_uses_pending_info_over_ipc() {
    let served = serve(info(312, now_ts() - 120.0), Vec::new());
    let mut app = app_on(&common::temp_db_path(), Tab::Settings, Lang::En);
    app.retention_ui.write_control =
        Arc::new(IpcWriteControl::new(served.endpoint.clone(), genuine()));
    let mut harness = common::harness(app);
    harness.run();
    harness.get_by_label("Disk writes").scroll_to_me();
    settle(&mut harness, |h| has_label(h, "312 measurements pending"));
}

// ---------------------------------------------------------------------------------------------
// Curves and notes

#[test]
fn history_tab_uses_the_rows_of_the_collector_over_ipc() {
    let now = now_ts();
    let rows: Vec<PendingRow> = (0..10)
        .map(|i| system_row(now - 100.0 + f64::from(i) * 10.0, 50.0))
        .collect();
    let served = serve(info(10, now - 100.0), rows);
    let (_dir, db) = recent_database();
    let mut app = app_on(&db, Tab::History, Lang::En);
    app.retention_ui.write_control =
        Arc::new(IpcWriteControl::new(served.endpoint.clone(), genuine()));
    let mut harness = common::harness(app);
    settle(&mut harness, |h| {
        has_label(h, "The last 2 min are not written")
    });
    assert!(!has_label(&harness, "database only"));
}

#[test]
fn history_lists_show_pending_delay_note() {
    let now = now_ts();
    let control = MockControl::new(Some(PendingRows {
        info: info(40, now - 270.0),
        rows: vec![system_row(now - 270.0, 50.0), system_row(now - 10.0, 50.0)],
        truncated: false,
    }));
    let (_dir, db) = recent_database();
    let mut app = app_on(&db, Tab::History, Lang::En);
    app.retention_ui.write_control = control.clone();
    let mut harness = common::harness(app);
    settle(&mut harness, |h| {
        has_label(h, "The last 5 min are not written to the database yet")
    });

    // In French as well.
    let control = MockControl::new(Some(PendingRows {
        info: info(40, now - 270.0),
        rows: Vec::new(),
        truncated: false,
    }));
    let mut app = app_on(&db, Tab::History, Lang::Fr);
    app.retention_ui.write_control = control;
    let mut harness = common::harness(app);
    settle(&mut harness, |h| {
        has_label(h, "Les 5 dernières minutes ne sont pas encore écrites")
    });
}

#[test]
fn history_shows_why_the_rows_are_not_written() {
    let now = now_ts();
    let mut failing = info(40, now - 120.0);
    failing.last_error = Some("database or disk is full".into());
    let control = MockControl::new(Some(PendingRows {
        info: failing,
        rows: Vec::new(),
        truncated: false,
    }));
    let (_dir, db) = recent_database();
    let mut app = app_on(&db, Tab::History, Lang::En);
    app.retention_ui.write_control = control;
    let mut harness = common::harness(app);
    i18n::set_lang(Lang::En);
    let step = next_step(ErrorKind::DiskFull);
    settle(&mut harness, |h| has_label(h, "database or disk is full"));
    assert!(has_label(&harness, &step), "the next step is given: {step}");
}

#[test]
fn curves_work_without_collector() {
    let (_dir, db) = recent_database();
    // No collector: the write control of a test app answers nothing.
    let mut harness = common::harness(app_on(&db, Tab::History, Lang::En));
    harness.run();
    harness.get_by_label_contains("Curves from the database only");
    assert!(!has_label(&harness, "No history yet"));
    assert!(!has_label(&harness, "not written to the database yet"));
}

#[test]
fn empty_history_offers_the_command_to_copy() {
    let mut harness = common::harness(app_on(&common::temp_db_path(), Tab::History, Lang::En));
    harness.run();
    harness.get_by_label_contains("No history yet");
    harness.get_by_label("kernelpulse-collector --install-autostart");
    harness.get_by_label("Copy the command").click();
    harness.run();

    let mut harness = common::harness(app_on(&common::temp_db_path(), Tab::History, Lang::Fr));
    harness.run();
    harness.get_by_label_contains("Pas encore d'historique");
}

// ---------------------------------------------------------------------------------------------
// Versions (R13) and errors

#[test]
fn new_client_against_old_collector_shows_version_banner() {
    let dir = tempfile::tempdir().unwrap();
    let endpoint = old_collector(dir.path());
    let link = LiveLink {
        endpoint,
        policy: genuine(),
    };
    let source = LiveSource::connect(&link, 1000);
    assert_eq!(
        source.mode(),
        SourceMode::InProcess(FallbackReason::VersionMismatch),
        "a collector of another version is neither absent nor foreign"
    );

    let (_db_dir, db) = recent_database();
    let mut settings = common::test_settings(None);
    settings.ui_mode = Some(UiMode::Advanced);
    let mut app = App::new_for_test_with_source(settings, common::fixture_snapshot(), db, source);
    app.tab = Tab::History;
    let mut harness = common::harness(app);
    harness.run();
    i18n::set_lang(Lang::En);
    harness.get_by_label_contains("another version of KernelPulse");
    // The banner says what to do.
    harness.get_by_label_contains(&next_step(ErrorKind::CollectorVersion));
    assert!(!has_label(&harness, "history is not being recorded"));
    assert!(!has_label(&harness, "unexpected program"));
    // The curves come from the database alone, and say so.
    harness.get_by_label_contains("Curves from the database only");
}

/// Environment variable that turns [`replaced_collector_helper_process`] into a collector stand-in:
/// the folder of its socket.
const HELPER_SOCKET_DIR: &str = "KERNELPULSE_TEST_REPLACED_COLLECTOR_DIR";

/// Not a test on its own: run as a separate process by
/// `collector_replaced_while_running_shows_version_banner`, it listens on the socket like the
/// collector, writes `ready` once it does, then `received` with the number of bytes the
/// interface sent it. Without the variable it returns at once.
#[test]
fn replaced_collector_helper_process() {
    let Some(dir) = std::env::var_os(HELPER_SOCKET_DIR) else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let listener = transport::bind(&private_endpoint(&dir)).unwrap();
    std::fs::write(dir.join("ready"), "").unwrap();
    let mut stream = transport::accept(&listener).unwrap();
    stream
        .set_recv_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut received = 0usize;
    let mut buf = [0u8; 256];
    while let Ok(n) = std::io::Read::read(&mut stream, &mut buf) {
        if n == 0 {
            break;
        }
        received += n;
    }
    std::fs::write(dir.join("received"), received.to_string()).unwrap();
}

/// Kills the helper process when the test ends, whatever happens.
#[cfg(target_os = "linux")]
struct KillOnDrop(std::process::Child);

#[cfg(target_os = "linux")]
impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(target_os = "linux")]
fn wait_for_file(path: &Path, limit: Duration) -> bool {
    let start = std::time::Instant::now();
    while start.elapsed() < limit {
        if path.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    path.exists()
}

#[cfg(target_os = "linux")]
#[test]
fn collector_replaced_while_running_shows_version_banner() {
    // The usual case of R13: an update replaced the collector's file while the old collector
    // kept running. Linux then reads "<path> (deleted)" as its program. The interface sends it
    // nothing (R6), but says what happened and what to do, instead of "unexpected program".
    let this_test = std::env::current_exe().unwrap();
    // The program is installed next to the test binary (a hard link: same file system, no copy).
    let install = tempfile::tempdir_in(this_test.parent().unwrap()).unwrap();
    let collector = install.path().join("kernelpulse-collector");
    std::fs::hard_link(&this_test, &collector).unwrap();
    let socket_dir = tempfile::tempdir().unwrap();
    let helper = KillOnDrop(
        std::process::Command::new(&collector)
            .args([
                "--exact",
                "replaced_collector_helper_process",
                "--test-threads=1",
                "--quiet",
            ])
            .env(HELPER_SOCKET_DIR, socket_dir.path())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    assert!(
        wait_for_file(&socket_dir.path().join("ready"), Duration::from_secs(30)),
        "the stand-in collector did not start"
    );
    // The update replaces the file of the running collector.
    std::fs::remove_file(&collector).unwrap();
    let running = std::fs::read_link(format!("/proc/{}/exe", helper.0.id())).unwrap();
    assert!(
        running.to_string_lossy().ends_with(" (deleted)"),
        "{}",
        running.display()
    );

    let link = LiveLink {
        endpoint: private_endpoint(socket_dir.path()),
        policy: PeerPolicy::path_only([&collector]),
    };
    let source = LiveSource::connect(&link, 1000);
    assert_eq!(
        source.mode(),
        SourceMode::InProcess(FallbackReason::VersionMismatch),
        "a collector replaced while it runs is the old version, not a foreign program"
    );
    let received = socket_dir.path().join("received");
    assert!(wait_for_file(&received, Duration::from_secs(10)));
    assert_eq!(
        std::fs::read_to_string(&received).unwrap(),
        "0",
        "nothing is sent to a program that cannot be checked"
    );
    drop(helper);

    let (_db_dir, db) = recent_database();
    let mut settings = common::test_settings(None);
    settings.ui_mode = Some(UiMode::Advanced);
    let mut app = App::new_for_test_with_source(settings, common::fixture_snapshot(), db, source);
    app.tab = Tab::History;
    let mut harness = common::harness(app);
    harness.run();
    i18n::set_lang(Lang::En);
    harness.get_by_label_contains("another version of KernelPulse");
    harness.get_by_label_contains(&next_step(ErrorKind::CollectorVersion));
    assert!(!has_label(&harness, "unexpected program"));
}

#[test]
fn new_errors_have_a_next_step() {
    for kind in [
        ErrorKind::FlushFailed,
        ErrorKind::CollectorVersion,
        ErrorKind::DiskFull,
    ] {
        assert!(ErrorKind::ALL.contains(&kind), "{kind:?} is not listed");
        i18n::set_lang(Lang::En);
        let en = next_step(kind);
        i18n::set_lang(Lang::Fr);
        let fr = next_step(kind);
        assert!(!en.trim().is_empty() && en != kind.key(), "{kind:?} EN");
        assert!(!fr.trim().is_empty() && fr != kind.key(), "{kind:?} FR");
        assert_ne!(en, fr, "{kind:?}");
    }
    // The cause of a failed write picks the sentence.
    assert_eq!(
        ErrorKind::from_write_error("database or disk is full"),
        ErrorKind::DiskFull
    );
    assert_eq!(
        ErrorKind::from_write_error("No space left on device (os error 28)"),
        ErrorKind::DiskFull
    );
    assert_eq!(
        ErrorKind::from_write_error("database is locked"),
        ErrorKind::FlushFailed
    );
    // The restart of the collector is spelled out.
    i18n::set_lang(Lang::En);
    assert!(next_step(ErrorKind::CollectorVersion).contains("kernelpulse-collector"));
}
