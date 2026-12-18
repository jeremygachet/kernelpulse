//! The Diagnostic tab of the advanced view: how it is reached, and how it is fed. The reader of
//! the machine is injected, except in the last test, which reads the hardware (read only) and a
//! temporary database.

mod common;

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{Key, accesskit::Role};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use kernelpulse::i18n;
use kernelpulse::ui::diagnostic_source::{FactsReader, MachineFacts, build_input, read_machine};
use kernelpulse::ui::diagnostic_view::{AiState, DbInfo, build_report, read_db_info};
use kernelpulse::ui::live::{FallbackReason, SourceMode};
use kernelpulse::ui::{App, Tab};
use kernelpulse_core::access::{AccessSources, Source};
use kernelpulse_core::config::{Os, UiMode};
use kernelpulse_core::diag::capabilities::PlatformEnv;
use kernelpulse_core::diag::{CapStatus, CpuInfo, Inventory};
use kernelpulse_core::gpu_usage::GpuSource;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{Snapshot, now_ts};

const READING: &str = "Reading this computer";
const READ_AGAIN: &str = "Read again";

fn platform() -> PlatformEnv {
    PlatformEnv {
        os: Os::Windows,
        is_admin: false,
        can_read_other_io: false,
        sensors_available: false,
        gpu_available: true,
        gpu_source: Some(GpuSource::EngineCounters),
        collector_running: false,
        access: AccessSources {
            connections: Source::Complete,
            camera: Source::Missing("no_access_records"),
            microphone: Source::Complete,
            location: Source::Complete,
        },
    }
}

fn facts(cpu: &str) -> MachineFacts {
    MachineFacts {
        inventory: Inventory {
            host_name: "testhost".into(),
            os_name: "TestOS 1.0".into(),
            cpu: CpuInfo {
                model: cpu.into(),
                physical_cores: 4,
                logical_cores: 8,
                ..CpuInfo::default()
            },
            mem_total: 16 << 30,
            ..Inventory::default()
        },
        platform: Some(platform()),
        read_at: Some(common::FIXTURE_TS),
        ..MachineFacts::default()
    }
}

/// An app whose machine is read by `reader`, on the Processes tab.
fn app_with(reader: FactsReader) -> App {
    let mut app = common::test_app(None);
    app.diagnostic.set_reader(reader);
    app
}

/// A reader that counts its calls and names the processor after the call number.
fn counting() -> (FactsReader, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let reader: FactsReader = Arc::new(move |_| {
        let n = seen.fetch_add(1, Ordering::SeqCst) + 1;
        facts(&format!("Test CPU {n}"))
    });
    (reader, calls)
}

fn has(h: &Harness<'static, App>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// Draws frames until `text` is shown (the readings end on their own threads).
fn wait_for(h: &mut Harness<'static, App>, text: &str) {
    for _ in 0..300 {
        h.step();
        if has(h, text) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for {text:?}");
}

fn on_tab(reader: FactsReader) -> Harness<'static, App> {
    let mut app = app_with(reader);
    app.tab = Tab::Diagnostic;
    common::harness(app)
}

// ---------------------------------------------------------------------------------------------
// Reaching the tab

#[test]
fn the_tab_opens_from_the_bar_and_shows_the_machine() {
    let mut h = common::harness(app_with(counting().0));
    h.run();
    h.get_by_label_contains("Diagnostic").click();
    wait_for(&mut h, "Test CPU 1");
    assert_eq!(h.state().tab, Tab::Diagnostic);
    // The sources of the GPU figures and of the accesses, with the reason of a missing one.
    assert!(has(&h, "Source: Windows GPU engine counters"));
    assert!(has(&h, "Windows keeps no record of it on this computer"));
    // Drawn in a panel like the other tabs, not against the edge of the window.
    assert!(h.get_by_label_contains(READ_AGAIN).rect().min.x > 4.0);
    // What is live comes from the running samples.
    assert!(has(&h, "Memory used: 9.0 GiB"));
}

#[test]
fn the_tab_sits_between_history_and_ai_and_is_reached_with_the_keyboard() {
    let mut h = common::harness(app_with(counting().0));
    h.run();
    let x = |label: &str| h.get_by_label_contains(label).rect().min.x;
    assert!(x("History") < x("Diagnostic") && x("Diagnostic") < x("AI analysis"));

    h.get_by_label_contains("Diagnostic").focus();
    h.run();
    h.key_press(Key::Enter);
    h.step();
    h.step();
    assert_eq!(h.state().tab, Tab::Diagnostic);
}

#[test]
fn the_bar_fits_the_window_as_it_opens_in_both_languages() {
    for (lang, last) in [(Lang::En, "Settings"), (Lang::Fr, "Paramètres")] {
        let mut app = app_with(counting().0);
        app.set_language(Some(lang));
        let mut h = common::harness(app);
        // The size `main.rs` gives the window.
        h.set_size(eframe::egui::vec2(1360.0, 860.0));
        h.run();
        let tabs_end = h.get_by_label(last).rect().max.x;
        let help = match lang {
            Lang::En => "Help",
            Lang::Fr => "Aide",
        };
        let menu = format!("{} {help}", kernelpulse::ui::icons::QUESTION);
        let right_start = h.get_by_role_and_label(Role::Button, &menu).rect().min.x;
        assert!(
            tabs_end <= right_start,
            "{lang:?}: the tabs end at {tabs_end}, the menus start at {right_start}"
        );
    }
}

#[test]
fn the_simple_mode_keeps_its_home() {
    let (reader, calls) = counting();
    let mut app = app_with(reader);
    app.set_ui_mode(UiMode::Simple);
    app.tab = Tab::Diagnostic;
    let mut h = common::harness(app);
    h.run();
    assert!(!has(&h, READ_AGAIN));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[derive(Default)]
struct MemStorage(HashMap<String, String>);

impl eframe::Storage for MemStorage {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.into(), value);
    }
    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }
    fn flush(&mut self) {}
}

#[test]
fn the_state_saved_by_an_older_version_still_loads() {
    let key = "kernelpulse.table_state";
    for (name, tab) in [
        ("Processes", Tab::Processes),
        ("Problems", Tab::Problems),
        ("History", Tab::History),
        ("Ai", Tab::Ai),
        ("Settings", Tab::Settings),
    ] {
        // As written before the Diagnostic tab existed.
        let old = format!(
            r#"{{"columns":{{"visible":["Name","Cpu"],"order":["Name","Cpu"]}},"sort":["Mem",false],"tab":"{name}","panel_width":333.0,"group_by_program":true}}"#
        );
        let mut storage = MemStorage::default();
        eframe::Storage::set_string(&mut storage, key, old);
        let mut app = common::test_app(None);
        app.restore_state(&storage);
        assert_eq!(app.tab, tab);
        assert_eq!(app.panel_width, 333.0, "{name}: the state was dropped");
    }

    let mut app = common::test_app(None);
    app.tab = Tab::Diagnostic;
    let mut storage = MemStorage::default();
    app.save_state(&mut storage);
    let mut restarted = common::test_app(None);
    restarted.restore_state(&storage);
    assert_eq!(restarted.tab, Tab::Diagnostic);
}

// ---------------------------------------------------------------------------------------------
// Reading the machine

/// A reader that waits for a message on the returned channel before each answer.
fn gated() -> (
    FactsReader,
    Sender<()>,
    Arc<Mutex<Vec<std::thread::ThreadId>>>,
) {
    let (open, gate) = channel::<()>();
    let gate = Mutex::new(gate);
    let threads = Arc::new(Mutex::new(Vec::new()));
    let seen = threads.clone();
    let reader: FactsReader = Arc::new(move |_| {
        seen.lock().unwrap().push(std::thread::current().id());
        let _ = gate.lock().unwrap().recv();
        facts("Test CPU 9000")
    });
    (reader, open, threads)
}

#[test]
fn reading_does_not_block_the_interface() {
    let (reader, open, threads) = gated();
    let mut h = on_tab(reader);
    // These frames end although the reading does not.
    for _ in 0..5 {
        h.step();
    }
    assert!(has(&h, READING));
    assert!(!has(&h, "Test CPU 9000"));

    open.send(()).unwrap();
    wait_for(&mut h, "Test CPU 9000");
    assert!(!has(&h, READING));
    let when = kernelpulse::ui::local_time::format_local(common::FIXTURE_TS, "%Y-%m-%d %H:%M:%S");
    assert!(has(&h, &when), "the date of the reading is shown");
    assert_ne!(threads.lock().unwrap()[0], std::thread::current().id());
}

#[test]
fn the_machine_is_read_on_opening_and_on_request_only() {
    let (reader, calls) = counting();
    let mut h = on_tab(reader);
    wait_for(&mut h, "Test CPU 1");
    for _ in 0..30 {
        h.step();
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1, "not on every frame");

    h.get_by_label_contains(READ_AGAIN).click();
    wait_for(&mut h, "Test CPU 2");
    assert_eq!(calls.load(Ordering::SeqCst), 2);

    h.state_mut().tab = Tab::Processes;
    h.run();
    h.state_mut().tab = Tab::Diagnostic;
    wait_for(&mut h, "Test CPU 3");
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

/// A reader whose calls fail (the thread stops) when `fails` says so.
fn failing(fails: fn(usize) -> bool) -> FactsReader {
    let calls = AtomicUsize::new(0);
    Arc::new(move |_| {
        let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
        assert!(!fails(n), "simulated failure of the reading");
        facts(&format!("Test CPU {n}"))
    })
}

#[test]
fn a_reading_that_fails_leaves_the_screen_usable() {
    let mut h = on_tab(failing(|n| n == 1));
    wait_for(&mut h, "The reading stopped");
    // The rest of the screen is there, and nothing unknown is given as a figure.
    assert!(has(&h, "Memory used: 9.0 GiB"));
    assert!(has(&h, "Processor: not measured"));
    assert!(!has(&h, "no history file yet"));
    h.get_by_role_and_label(Role::Button, "Copy the diagnostic report");

    h.get_by_label_contains(READ_AGAIN).click();
    wait_for(&mut h, "Test CPU 2");
    assert!(!has(&h, "The reading stopped"));
}

#[test]
fn a_failed_refresh_keeps_the_last_reading() {
    let mut h = on_tab(failing(|n| n == 2));
    wait_for(&mut h, "Test CPU 1");
    h.get_by_label_contains(READ_AGAIN).click();
    wait_for(&mut h, "The reading stopped");
    assert!(has(&h, "Test CPU 1"));
}

// ---------------------------------------------------------------------------------------------
// What the screen is given

#[test]
fn nothing_unknown_is_given_as_zero() {
    i18n::set_lang(Lang::En);
    let app = App::new_for_test(
        common::test_settings(None),
        Snapshot::default(),
        common::temp_db_path(),
    );
    let shared = app.collector.shared.lock().unwrap();
    let input = build_input(&MachineFacts::default(), &shared, common::FIXTURE_TS);
    let report = build_report(&input, &AiState::NotConfigured);
    for needle in [
        "Processor: not measured",
        "Cores: not measured",
        "Memory: not measured",
        "Not measured yet: no sample has arrived",
    ] {
        assert!(report.contains(needle), "missing {needle:?} in:\n{report}");
    }
    for zero in ["0 B", "0 physical", "0.0"] {
        assert!(!report.contains(zero), "{zero:?} in:\n{report}");
    }
}

#[test]
fn the_history_line_follows_the_source() {
    let app = common::test_app(None);
    let mut shared = app.collector.shared.lock().unwrap();
    let mut history = |mode| {
        shared.mode = mode;
        build_input(&facts("x"), &shared, common::FIXTURE_TS)
            .capabilities
            .iter()
            .find(|c| c.metric == "collector.history")
            .map(|c| c.status)
    };
    use FallbackReason::{NoCollector, PeerRejected, VersionMismatch};
    let yes = Some(CapStatus::Available);
    let no = Some(CapStatus::Unavailable);
    assert_eq!(history(SourceMode::Collector), yes);
    // It records the history, but this interface cannot talk to it.
    assert_eq!(history(SourceMode::InProcess(VersionMismatch)), yes);
    assert_eq!(history(SourceMode::InProcess(NoCollector)), no);
    assert_eq!(history(SourceMode::InProcess(PeerRejected)), no);
    // Not known yet: not said to be stopped.
    assert_eq!(history(SourceMode::Connecting), None);
}

#[test]
fn a_collector_without_a_status_has_no_invented_pid() {
    i18n::set_lang(Lang::En);
    let app = common::test_app(None);
    let mut shared = app.collector.shared.lock().unwrap();
    shared.mode = SourceMode::Collector;
    shared.status = None;
    let input = build_input(&facts("x"), &shared, common::FIXTURE_TS);
    let report = build_report(&input, &AiState::NotConfigured);
    assert!(!report.contains("PID 0"), "{report}");
    assert!(report.contains("its state has not arrived yet"), "{report}");
}

#[test]
fn a_database_that_cannot_be_read_is_not_called_absent() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        read_db_info(&dir.path().join("none.sqlite3")),
        DbInfo::default()
    );

    let damaged = dir.path().join("damaged.sqlite3");
    std::fs::write(&damaged, [0x55; 8192]).unwrap();
    let db = read_db_info(&damaged);
    assert!(db.error.is_some());

    i18n::set_lang(Lang::En);
    let app = common::test_app(None);
    let shared = app.collector.shared.lock().unwrap();
    let broken = MachineFacts { db, ..facts("x") };
    let report = build_report(
        &build_input(&broken, &shared, common::FIXTURE_TS),
        &AiState::NotConfigured,
    );
    assert!(
        report.contains("the database could not be read"),
        "{report}"
    );
    assert!(!report.contains("no history file yet"), "{report}");
    // The counters live in the same file: their absence has the same cause.
    assert!(
        !report.contains("No notification statistics yet"),
        "{report}"
    );
}

#[test]
fn administrator_rights_are_advised_only_when_they_would_help() {
    let advice = "start KernelPulse with administrator rights";
    let mut h = on_tab(Arc::new(|_| facts("Test CPU 1")));
    wait_for(&mut h, "Test CPU 1");
    assert!(has(&h, advice));

    // As administrator, what is left has no source on this system.
    let mut h = on_tab(Arc::new(|_| MachineFacts {
        platform: Some(PlatformEnv {
            is_admin: true,
            can_read_other_io: true,
            ..platform()
        }),
        ..facts("Test CPU 1")
    }));
    wait_for(&mut h, "Test CPU 1");
    assert!(!has(&h, advice));
}

/// Every line of the report, taken apart where the screen uses several cells.
#[test]
fn the_report_holds_nothing_the_screen_does_not_show() {
    let mut app = app_with(Arc::new(|_| facts("Test CPU 1")));
    app.tab = Tab::Diagnostic;
    let mut h = common::harness(app);
    h.set_size(eframe::egui::vec2(1440.0, 3200.0));
    wait_for(&mut h, "Test CPU 1");
    wait_for(&mut h, "Not configured");
    let input = {
        let shared = h.state().collector.shared.lock().unwrap();
        build_input(&facts("Test CPU 1"), &shared, now_ts())
    };
    let report = build_report(&input, &AiState::NotConfigured);
    let mut checked = 0;
    for line in report.lines().skip(1).filter(|l| !l.is_empty()) {
        if let Some(title) = line.strip_prefix("== ") {
            assert!(has(&h, title.trim_end_matches(" ==")), "{line:?}");
            continue;
        }
        // A capability is drawn as three cells: "metric: status (reason)".
        let shown = has(&h, line)
            || line.split_once(": ").is_some_and(|(metric, rest)| {
                let (status, reason) = rest.split_once(" (").unwrap_or((rest, ""));
                has(&h, metric) && has(&h, status) && has(&h, reason.trim_end_matches(')'))
            });
        assert!(shown, "in the report, not on the screen: {line:?}");
        checked += 1;
    }
    assert!(checked > 15, "only {checked} lines in:\n{report}");
}

// ---------------------------------------------------------------------------------------------
// The real reader

#[test]
fn the_system_reader_gathers_real_facts() {
    let db_path = common::temp_db_path();
    drop(Store::open(&db_path).expect("temporary database"));
    let before = now_ts();
    let facts = read_machine(&db_path);
    assert!(facts.inventory.cpu.logical_cores > 0);
    assert!(facts.inventory.mem_total > 0);
    assert!(facts.read_at.is_some_and(|t| t >= before));
    assert!(facts.db.size_bytes.is_some_and(|b| b > 0));
    let env = facts.platform.expect("the platform was read");
    assert_eq!(env.os, Os::current());
    assert_eq!(env.gpu_available, facts.inventory.gpu.is_some());
    for suffix in ["", "-wal", "-shm"] {
        let mut name = db_path.clone().into_os_string();
        name.push(suffix);
        let _ = std::fs::remove_file(name);
    }
}
