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
use kernelpulse::ui::diagnostic_source::{
    FactsReader, MachineFacts, READING_TIMEOUT, build_input, read_machine,
};
use kernelpulse::ui::diagnostic_view::{
    AiState, DbInfo, DiagnosticInput, NotifyInfo, Unread, build_report, read_db_info,
};
use kernelpulse::ui::live::{FallbackReason, Shared, SourceMode};
use kernelpulse::ui::{App, Tab};
use kernelpulse_core::access::{AccessSources, Source};
use kernelpulse_core::config::{Os, UiMode};
use kernelpulse_core::diag::capabilities::{CollectorState, PlatformEnv};
use kernelpulse_core::diag::{CpuInfo, Inventory};
use kernelpulse_core::gpu_usage::GpuSource;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::ipc::CollectorStatus;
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
        collector: CollectorState::Absent,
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
        platform: platform(),
        db: DbInfo::default(),
        notify: NotifyInfo::default(),
        read_at: common::FIXTURE_TS,
    }
}

/// The screen of a machine that was read, while the display is not paused.
fn input_of(facts: &MachineFacts, shared: &Shared) -> DiagnosticInput {
    build_input(Ok(facts), shared, false, common::FIXTURE_TS)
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
    wait_for(&mut h, "could not be completed");
    // The rest of the screen is there, and nothing unknown is given as a figure.
    assert!(has(&h, "Memory used: 9.0 GiB"));
    assert!(has(&h, "Not measured: this computer could not be read"));
    assert!(!has(&h, "no history file yet"));
    h.get_by_role_and_label(Role::Button, "Copy the diagnostic report");

    h.get_by_label_contains(READ_AGAIN).click();
    wait_for(&mut h, "Test CPU 2");
    assert!(!has(&h, "could not be completed"));
}

#[test]
fn a_failed_refresh_keeps_the_last_reading() {
    let mut h = on_tab(failing(|n| n == 2));
    wait_for(&mut h, "Test CPU 1");
    h.get_by_label_contains(READ_AGAIN).click();
    wait_for(&mut h, "could not be completed");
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
    let input = input_of(
        &MachineFacts {
            inventory: Inventory::default(),
            ..facts("")
        },
        &shared,
    );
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
fn the_history_line_follows_the_collector() {
    let app = common::test_app(None);
    let mut shared = app.collector.shared.lock().unwrap();
    let mut reason = |mode, status: Option<CollectorStatus>| {
        shared.mode = mode;
        shared.status = status;
        input_of(&facts("x"), &shared)
            .capabilities
            .into_iter()
            .find(|c| c.metric == "collector.history")
            .and_then(|c| c.reason)
            .unwrap_or_default()
    };
    let working = CollectorStatus::default();
    let failing = CollectorStatus {
        store_error: Some("disk full".into()),
        ..CollectorStatus::default()
    };
    use FallbackReason::{NoCollector, PeerRejected, VersionMismatch};
    use SourceMode::{Collector, Connecting, InProcess};
    assert_eq!(reason(Collector, Some(working)), "");
    assert_eq!(reason(Collector, Some(failing)), "history_write_failed");
    assert_eq!(reason(Collector, None), "collector_state_pending");
    assert_eq!(reason(Connecting, None), "collector_state_pending");
    assert_eq!(
        reason(InProcess(NoCollector), None),
        "collector_not_running"
    );
    assert_eq!(reason(InProcess(PeerRejected), None), "collector_refused");
    assert_eq!(
        reason(InProcess(VersionMismatch), None),
        "collector_other_version"
    );
}

#[test]
fn a_collector_without_a_status_has_no_invented_pid() {
    i18n::set_lang(Lang::En);
    let app = common::test_app(None);
    let mut shared = app.collector.shared.lock().unwrap();
    shared.mode = SourceMode::Collector;
    shared.status = None;
    let input = input_of(&facts("x"), &shared);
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
    let report = build_report(&input_of(&broken, &shared), &AiState::NotConfigured);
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
    let advice = "Normal use does not need administrator rights";
    let mut h = on_tab(Arc::new(|_| facts("Test CPU 1")));
    wait_for(&mut h, "Test CPU 1");
    assert!(has(&h, advice));

    // As administrator, what is left has no source on this system.
    let mut h = on_tab(Arc::new(|_| MachineFacts {
        platform: PlatformEnv {
            is_admin: true,
            can_read_other_io: true,
            ..platform()
        },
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
        input_of(&facts("Test CPU 1"), &shared)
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

#[test]
fn the_advice_is_not_given_while_the_collector_measures() {
    let mut app = app_with(Arc::new(|_| facts("Test CPU 1")));
    app.tab = Tab::Diagnostic;
    app.collector.shared.lock().unwrap().mode = SourceMode::Collector;
    let mut h = common::harness(app);
    wait_for(&mut h, "Test CPU 1");
    assert!(!has(&h, "administrator rights"));
    assert!(has(&h, "Measured by the collector, with its own rights"));
}

#[test]
fn a_paused_display_is_not_called_live() {
    let mut app = app_with(Arc::new(|_| facts("Test CPU 1")));
    app.tab = Tab::Diagnostic;
    {
        let mut shared = app.collector.shared.lock().unwrap();
        shared.mode = SourceMode::Collector;
        shared.status = Some(CollectorStatus {
            pid: 4242,
            last_sample_ts: common::FIXTURE_TS,
            ..CollectorStatus::default()
        });
    }
    let mut h = common::harness(app);
    wait_for(&mut h, "Test CPU 1");
    assert!(has(&h, "Activity and collector: live"));
    assert!(has(&h, "Last sample:"));

    h.state().collector.paused.store(true, Ordering::Relaxed);
    h.run();
    assert!(!has(&h, "Activity and collector: live"));
    assert!(has(&h, "the display is paused"));
    // Its age would grow although the collector goes on.
    assert!(!has(&h, "Last sample:"));
}

/// The history line comes from the state of the collector, which is frozen with the display: a
/// write error that was seen before the pause is not told as the present one.
#[test]
fn a_paused_display_does_not_judge_the_history() {
    let app = common::test_app(None);
    let mut shared = app.collector.shared.lock().unwrap();
    shared.mode = SourceMode::Collector;
    shared.status = Some(CollectorStatus {
        store_error: Some("disk full".into()),
        ..CollectorStatus::default()
    });
    let history = |paused| {
        let input = build_input(
            Ok(&facts("Test CPU 1")),
            &shared,
            paused,
            common::FIXTURE_TS,
        );
        let c = input
            .capabilities
            .into_iter()
            .find(|c| c.metric == "collector.history")
            .unwrap();
        (c.status, c.reason)
    };
    assert_eq!(history(false).1.as_deref(), Some("history_write_failed"));
    let (status, reason) = history(true);
    assert_eq!(status, kernelpulse_core::diag::CapStatus::Unknown);
    assert_eq!(reason.as_deref(), Some("collector_state_pending"));
}

/// The texts that say who measures also say what is not known, and do not send to an
/// administrator session a computer that may have no sensor.
#[test]
fn the_capability_texts_say_what_is_not_known() {
    for (lang, key, words) in [
        (
            Lang::En,
            "diagnostic.reason.collector_own_rights",
            "completeness not known",
        ),
        (
            Lang::Fr,
            "diagnostic.reason.collector_own_rights",
            "exhaustivité inconnue",
        ),
        (
            Lang::En,
            "diagnostic.reason.sensors_need_admin",
            "If this computer has",
        ),
        (
            Lang::Fr,
            "diagnostic.reason.sensors_need_admin",
            "Si cet ordinateur a",
        ),
    ] {
        let text = i18n::lookup(lang, key).unwrap();
        assert!(text.contains(words), "{lang:?} {key}: {text}");
    }
}

// ---------------------------------------------------------------------------------------------
// A reading that does not end

/// Draws frames until `cond` holds.
fn wait_until(h: &mut Harness<'static, App>, what: &str, cond: impl Fn(&App) -> bool) {
    for _ in 0..300 {
        h.step();
        if cond(h.state()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for: {what}");
}

#[test]
fn what_is_in_memory_is_shown_during_the_reading() {
    let (reader, _open, _) = gated();
    let mut h = on_tab(reader);
    h.step();
    h.step();
    assert!(has(&h, READING));
    assert!(has(&h, "Memory used: 9.0 GiB"));
    assert!(has(&h, "Fixed data"));
    assert!(!has(&h, "no history file yet"), "not read yet, not absent");
    h.get_by_role_and_label(Role::Button, "Copy the diagnostic report");
}

#[test]
fn a_reading_that_hangs_gives_the_button_back_twice_at_most() {
    assert_eq!(READING_TIMEOUT, Duration::from_secs(20));
    let (reader, open, threads) = gated();
    let mut app = app_with(reader);
    app.diagnostic
        .set_reading_timeout(Duration::from_millis(50));
    app.tab = Tab::Diagnostic;
    let mut h = common::harness(app);
    let started = |threads: &Mutex<Vec<_>>| threads.lock().unwrap().len();

    // A thread pushes its id a moment after the timeout has run out on a loaded machine.
    wait_for(&mut h, "could not be completed");
    wait_until(&mut h, "the first reading", |_| started(&threads) == 1);
    h.get_by_label_contains(READ_AGAIN).click();
    h.step();
    wait_for(&mut h, "Restart KernelPulse");
    wait_until(&mut h, "the second reading", |_| started(&threads) == 2);

    // No third one: neither by the button nor by opening the tab again.
    h.get_by_label_contains(READ_AGAIN).click();
    h.run();
    h.state_mut().tab = Tab::Processes;
    h.run();
    h.state_mut().tab = Tab::Diagnostic;
    h.run();
    assert_eq!(started(&threads), 2);
    assert!(has(&h, "Memory used: 9.0 GiB"));

    // A late answer is still an answer, and frees its place.
    open.send(()).unwrap();
    wait_for(&mut h, "Test CPU 9000");
    assert!(!has(&h, "Restart KernelPulse"));
    assert!(!has(&h, "could not be completed"));
}

#[test]
fn a_failure_is_told_in_the_language_of_the_moment() {
    let mut h = on_tab(failing(|_| true));
    wait_for(&mut h, "could not be completed");
    h.state_mut().set_language(Some(Lang::Fr));
    wait_until(&mut h, "French", |app| app.current_lang() == Lang::Fr);
    h.run();
    assert!(has(&h, "Non mesuré : cet ordinateur n'a pas pu être lu"));
    assert!(!has(&h, "could not be"));
}

#[test]
fn an_unread_machine_is_told_in_the_report_too() {
    i18n::set_lang(Lang::En);
    let app = common::test_app(None);
    let shared = app.collector.shared.lock().unwrap();
    for (unread, words) in [
        (Unread::Running, READING),
        (Unread::Failed, "this computer could not be read"),
    ] {
        let input = build_input(Err(unread), &shared, false, common::FIXTURE_TS);
        let report = build_report(&input, &AiState::NotConfigured);
        assert!(report.contains(words), "{report}");
        assert!(!report.contains("no history file yet"), "{report}");
    }
}

// ---------------------------------------------------------------------------------------------
// Going back to an older version

#[test]
fn an_older_version_can_read_what_this_one_saves() {
    /// The saved state as it was before the Diagnostic tab.
    #[derive(serde::Deserialize)]
    struct Old {
        columns: kernelpulse::ui::columns::ColumnConfig,
        sort: (String, bool),
        tab: OldTab,
        panel_width: f32,
        group_by_program: bool,
    }
    #[derive(Debug, PartialEq, serde::Deserialize)]
    enum OldTab {
        Processes,
        Problems,
        History,
        Ai,
        Settings,
    }
    let mut app = common::test_app(None);
    app.tab = Tab::Diagnostic;
    app.panel_width = 333.0;
    app.group_by_program = true;
    let mut storage = MemStorage::default();
    app.save_state(&mut storage);
    let old: Old = serde_json::from_str(&storage.0["kernelpulse.table_state"])
        .expect("an older version drops the whole state otherwise");
    assert_eq!(old.columns, app.columns);
    assert_eq!(old.sort, ("Cpu".to_string(), true));
    assert_eq!((old.panel_width, old.group_by_program), (333.0, true));
    assert!(
        [
            OldTab::Processes,
            OldTab::Problems,
            OldTab::History,
            OldTab::Ai,
            OldTab::Settings
        ]
        .contains(&old.tab)
    );

    // Another tab is not taken for this one.
    app.tab = Tab::Ai;
    app.save_state(&mut storage);
    let mut restarted = common::test_app(None);
    restarted.restore_state(&storage);
    assert_eq!(restarted.tab, Tab::Ai);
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
    assert!(facts.read_at >= before);
    assert!(facts.db.size_bytes.is_some_and(|b| b > 0));
    let env = facts.platform;
    assert_eq!(env.os, Os::current());
    assert_eq!(env.gpu_available, facts.inventory.gpu.is_some());
    for suffix in ["", "-wal", "-shm"] {
        let mut name = db_path.clone().into_os_string();
        name.push(suffix);
        let _ = std::fs::remove_file(name);
    }
}

/// Two abandoned readings that answer between two frames: the one that was read last is kept,
/// whichever of them was started first.
#[test]
fn of_two_late_answers_the_newer_reading_is_kept() {
    let (open, gate) = channel::<()>();
    let gate = Mutex::new(gate);
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = calls.clone();
    let reader: FactsReader = Arc::new(move |_| {
        let n = seen.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = gate.lock().unwrap().recv();
        // The first reading to start is the last one to end.
        if n == 1 {
            MachineFacts {
                read_at: common::FIXTURE_TS + 100.0,
                ..facts("Test CPU new")
            }
        } else {
            facts("Test CPU old")
        }
    });
    let mut app = app_with(reader);
    app.diagnostic
        .set_reading_timeout(Duration::from_millis(50));
    app.tab = Tab::Diagnostic;
    let mut h = common::harness(app);
    wait_for(&mut h, "could not be completed");
    wait_until(&mut h, "the first reading", |_| {
        calls.load(Ordering::SeqCst) == 1
    });
    h.get_by_label_contains(READ_AGAIN).click();
    h.step();
    wait_for(&mut h, "Restart KernelPulse");
    wait_until(&mut h, "the second reading", |_| {
        calls.load(Ordering::SeqCst) == 2
    });
    open.send(()).unwrap();
    open.send(()).unwrap();
    // Both answers wait for the next frame.
    std::thread::sleep(Duration::from_millis(300));
    h.step();
    assert!(has(&h, "Test CPU new"));
    assert!(!has(&h, "Test CPU old"));
}
