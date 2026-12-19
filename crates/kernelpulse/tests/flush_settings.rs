//! Write delay settings and the "Disk writes" section of the Retention screen (W3): presets,
//! the minutes field, help and estimate texts, the status line, "Write now", the states without a
//! collector or with a failing disk, and the settings file bounds. The collector is simulated by
//! a counting `WriteControl`.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::ThreadId;
use std::time::Duration;

use eframe::egui::{Pos2, Rect, Vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::{Harness, SnapshotOptions};
use kernelpulse::i18n;
use kernelpulse::ui::local_time::format_local;
use kernelpulse::ui::{App, Tab, icons};
use kernelpulse_core::config::{
    FlushPreset, MAX_FLUSH_INTERVAL_SECS, MAX_FLUSH_MAX_ROWS, MIN_FLUSH_INTERVAL_SECS,
    MIN_FLUSH_MAX_ROWS, Settings, UiMode, config_path_with,
};
use kernelpulse_core::ipc::{
    FlushReport, MaintenanceReport, MaintenanceRunner, PendingInfo, WriteControl,
};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::retention::{RetentionPolicy, estimate_write_bytes_per_day};

/// Every snapshot builds its own wgpu device: the rendering is serialised (see `ui_snapshots`).
static RENDER_LOCK: Mutex<()> = Mutex::new(());

const NEXT_FLUSH_TS: f64 = common::FIXTURE_TS + 120.0;
const FLUSHED_AT_TS: f64 = common::FIXTURE_TS + 30.0;

fn pending_info(rows: u64) -> PendingInfo {
    PendingInfo {
        rows,
        bytes: rows * 100,
        since_ts: common::FIXTURE_TS - 180.0,
        next_flush_ts: NEXT_FLUSH_TS,
        dropped_total: 0,
        last_error: None,
    }
}

fn failing_info() -> PendingInfo {
    PendingInfo {
        dropped_total: 40,
        last_error: Some("disk full".to_string()),
        ..pending_info(40)
    }
}

/// A collector that counts its calls, remembers the threads they ran on, and can be held.
struct MockControl {
    /// `None` = no collector (the call fails).
    info: Mutex<Option<PendingInfo>>,
    flush_error: Mutex<Option<String>>,
    pending_calls: AtomicUsize,
    flush_calls: AtomicUsize,
    threads: Mutex<Vec<ThreadId>>,
    /// While set, `flush_now` waits for a message before returning.
    gate: Mutex<Option<Receiver<()>>>,
}

impl MockControl {
    fn new(info: Option<PendingInfo>) -> Arc<Self> {
        Arc::new(Self {
            info: Mutex::new(info),
            flush_error: Mutex::new(None),
            pending_calls: AtomicUsize::new(0),
            flush_calls: AtomicUsize::new(0),
            threads: Mutex::new(Vec::new()),
            gate: Mutex::new(None),
        })
    }

    fn hold_flush(&self) -> Sender<()> {
        let (tx, rx) = channel();
        *self.gate.lock().unwrap() = Some(rx);
        tx
    }

    fn pending_calls(&self) -> usize {
        self.pending_calls.load(Ordering::SeqCst)
    }

    fn flush_calls(&self) -> usize {
        self.flush_calls.load(Ordering::SeqCst)
    }

    fn threads(&self) -> MutexGuard<'_, Vec<ThreadId>> {
        self.threads.lock().unwrap()
    }
}

impl WriteControl for MockControl {
    fn pending(&self) -> anyhow::Result<PendingInfo> {
        self.pending_calls.fetch_add(1, Ordering::SeqCst);
        self.threads().push(std::thread::current().id());
        self.info
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| anyhow::anyhow!("no collector"))
    }

    fn flush_now(&self) -> anyhow::Result<FlushReport> {
        self.flush_calls.fetch_add(1, Ordering::SeqCst);
        self.threads().push(std::thread::current().id());
        let gate = self.gate.lock().unwrap().take();
        if let Some(rx) = gate {
            let _ = rx.recv();
        }
        if let Some(error) = self.flush_error.lock().unwrap().clone() {
            anyhow::bail!(error);
        }
        let mut info = self.info.lock().unwrap();
        let rows = info.as_ref().map_or(0, |i| i.rows);
        if let Some(info) = info.as_mut() {
            info.rows = 0;
            info.bytes = 0;
        }
        Ok(FlushReport {
            rows_written: rows,
            at_ts: FLUSHED_AT_TS,
        })
    }
}

#[derive(Default)]
struct MockRunner {
    reloads: AtomicUsize,
}

impl MaintenanceRunner for MockRunner {
    fn run_now(&self) -> anyhow::Result<MaintenanceReport> {
        Ok(MaintenanceReport::default())
    }

    fn reload_settings(&self) -> anyhow::Result<()> {
        self.reloads.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

fn app_for(control: Option<Arc<MockControl>>, lang: Lang, mode: UiMode) -> App {
    let mut settings = common::test_settings(None);
    settings.language = Some(lang);
    settings.ui_mode = Some(mode);
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path());
    if let Some(control) = control {
        app.retention_ui.write_control = control;
    }
    app.tab = Tab::Settings;
    app
}

/// The Settings tab scrolled to the "Disk writes" section.
fn open(app: App, title: &str) -> Harness<'static, App> {
    let mut harness = common::settings_harness(app);
    harness.run();
    harness.get_by_label(title).scroll_to_me();
    harness.run();
    harness
}

/// A harness on a mock collector with `info` pending, English, advanced mode.
fn open_with(info: Option<PendingInfo>) -> (Harness<'static, App>, Arc<MockControl>) {
    let control = MockControl::new(info);
    let app = app_for(Some(control.clone()), Lang::En, UiMode::Advanced);
    let mut harness = open(app, "Disk writes");
    wait_for_pending_answer(&mut harness, &control);
    (harness, control)
}

/// Runs frames until `done` holds (the worker threads answer a moment after they start).
fn settle(harness: &mut Harness<'static, App>, done: impl Fn(&Harness<'static, App>) -> bool) {
    for _ in 0..300 {
        harness.run_ok();
        if done(harness) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the interface did not reach the expected state");
}

fn wait_for_pending_answer(harness: &mut Harness<'static, App>, control: &MockControl) {
    settle(harness, |_| control.pending_calls() >= 1);
    harness.run();
}

fn has_label_containing(h: &Harness<'static, App>, text: &str) -> bool {
    h.query_by_label_contains(text).is_some()
}

fn minutes_field<'a>(h: &'a Harness<'static, App>) -> egui_kittest::Node<'a> {
    h.get_by_label_contains("Write delay")
}

fn custom_pill<'a>(h: &'a Harness<'static, App>) -> egui_kittest::Node<'a> {
    // Other cards have a "Custom" pill too: the one of this section is under its title.
    let title = h.get_by_label("Disk writes").rect();
    h.get_all_by_label("Custom")
        .find(|pill| pill.rect().min.y > title.max.y)
        .expect("Custom pill")
}

fn balanced_pill<'a>(h: &'a Harness<'static, App>) -> egui_kittest::Node<'a> {
    // So does the collection card, above.
    h.get_all_by_label("Balanced")
        .last()
        .expect("Balanced pill")
}

fn draft_secs(h: &Harness<'static, App>) -> u32 {
    h.state().settings_draft.flush_interval_secs
}

fn live_secs(h: &Harness<'static, App>) -> u32 {
    h.state().settings.read().unwrap().flush_interval_secs
}

fn text_value(node: &egui_kittest::Node<'_>) -> String {
    node.accesskit_node().value().expect("text value")
}

fn write_settings_file(json: &str) -> Settings {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("settings.json");
    std::fs::write(&path, json).expect("write settings");
    Settings::load_from(&path)
}

// ---------------------------------------------------------------------------------------------
// Settings, bounds and helpers (no interface)

#[test]
fn old_settings_file_without_flush_keys_loads_with_defaults() {
    let s = write_settings_file(r#"{"refresh_ms": 1000, "persist_top_n": 40}"#);
    assert_eq!(s.flush_interval_secs, 300);
    assert_eq!(s.flush_max_rows, 9_000);
    assert_eq!(s.persist_top_n, 40, "the other fields are kept");
    assert_eq!(Settings::default().flush_interval_secs, 300);
    assert_eq!(Settings::default().flush_max_rows, 9_000);
}

/// W7: the row cap was not chosen by the user when it equals the former default (5 000, saved
/// with the rest of the settings): it follows the new default, so that the 15 min preset keeps
/// its margin. Any other value is the user's own and stays.
#[test]
fn saved_former_default_row_cap_follows_the_new_default() {
    let s = write_settings_file(r#"{"flush_interval_secs": 900, "flush_max_rows": 5000}"#);
    assert_eq!(s.flush_max_rows, 9_000);
    assert_eq!(s.flush_interval_secs, 900, "the other fields are kept");
    let s = write_settings_file(r#"{"flush_max_rows": 4000}"#);
    assert_eq!(s.flush_max_rows, 4_000, "a value of the user's own stays");
    let s = write_settings_file(r#"{"flush_max_rows": 12000}"#);
    assert_eq!(s.flush_max_rows, 12_000);
}

#[test]
fn interval_is_clamped_to_bounds() {
    assert_eq!(
        (MIN_FLUSH_INTERVAL_SECS, MAX_FLUSH_INTERVAL_SECS),
        (30, 3_600)
    );
    let low = write_settings_file(r#"{"flush_interval_secs": 5}"#);
    assert_eq!(low.flush_interval_secs, 30);
    let zero = write_settings_file(r#"{"flush_interval_secs": 0}"#);
    assert_eq!(zero.flush_interval_secs, 30);
    let high = write_settings_file(r#"{"flush_interval_secs": 4000000000}"#);
    assert_eq!(high.flush_interval_secs, 3_600);
    let ok = write_settings_file(r#"{"flush_interval_secs": 900}"#);
    assert_eq!(ok.flush_interval_secs, 900);
}

#[test]
fn flush_max_rows_is_clamped() {
    assert_eq!((MIN_FLUSH_MAX_ROWS, MAX_FLUSH_MAX_ROWS), (500, 50_000));
    let zero = write_settings_file(r#"{"flush_max_rows": 0}"#);
    assert_eq!(zero.flush_max_rows, 500, "0 must not drop everything");
    let huge = write_settings_file(r#"{"flush_max_rows": 4000000000}"#);
    assert_eq!(
        huge.flush_max_rows, 50_000,
        "4 billion must not lift the cap"
    );
    let ok = write_settings_file(r#"{"flush_max_rows": 8000}"#);
    assert_eq!(ok.flush_max_rows, 8_000);
}

#[test]
fn config_path_honours_config_dir_env() {
    let with = |dir: &'static str| {
        config_path_with(&move |k: &str| (k == "KERNELPULSE_CONFIG_DIR").then(|| dir.to_string()))
    };
    let path = with("/tmp/kp-test-config").expect("path");
    assert_eq!(
        path,
        std::path::PathBuf::from("/tmp/kp-test-config").join("settings.json")
    );
    // An empty value is ignored, like for `autostart.json`.
    assert_eq!(with(""), config_path_with(&|_| None));
}

#[test]
fn flush_preset_of_maps_seconds_to_presets() {
    assert_eq!(FlushPreset::of(30), FlushPreset::Realtime);
    assert_eq!(FlushPreset::of(300), FlushPreset::Balanced);
    assert_eq!(FlushPreset::of(900), FlushPreset::DiskSaver);
    assert_eq!(FlushPreset::of(31), FlushPreset::Custom);
    assert_eq!(FlushPreset::of(600), FlushPreset::Custom);
    assert_eq!(FlushPreset::of(3_600), FlushPreset::Custom);
}

#[test]
fn estimate_decreases_with_longer_delay() {
    let policy = RetentionPolicy::default();
    let at = |secs| estimate_write_bytes_per_day(&policy, secs, 10.0, 30.0, 30);
    let mut previous = at(30);
    for secs in [60, 120, 300, 600, 900, 1_800, 3_600] {
        let now = at(secs);
        assert!(now <= previous, "{secs} s writes more than a shorter delay");
        previous = now;
    }
    assert!(at(30) > at(3_600), "the delay must matter");
    let standard = at(300);
    assert!(
        (200_000_000..=600_000_000).contains(&standard),
        "the Standard estimate is out of the expected order of magnitude: {standard}"
    );
}

// ---------------------------------------------------------------------------------------------
// Presets, minutes field, texts

#[test]
fn preset_sets_interval() {
    let (mut harness, _) = open_with(Some(pending_info(10)));
    assert_eq!(draft_secs(&harness), 300);
    assert_eq!(
        harness.state().retention_ui.flush_preset(),
        FlushPreset::Balanced
    );

    harness.get_by_label("Real time").click();
    harness.run();
    assert_eq!(draft_secs(&harness), 30);
    assert_eq!(
        harness.state().retention_ui.flush_preset(),
        FlushPreset::Realtime
    );

    harness.get_by_label("Disk saver").click();
    harness.run();
    assert_eq!(draft_secs(&harness), 900);
    assert_eq!(
        harness.state().retention_ui.flush_preset(),
        FlushPreset::DiskSaver
    );

    balanced_pill(&harness).click();
    harness.run();
    assert_eq!(draft_secs(&harness), 300);
}

#[test]
fn editing_minutes_switches_to_custom() {
    let (mut harness, _) = open_with(Some(pending_info(10)));
    assert_eq!(
        harness.state().retention_ui.flush_preset(),
        FlushPreset::Balanced
    );

    // Nudge the value the way the keyboard does: focus the field, then arrow up.
    minutes_field(&harness).focus();
    harness.run();
    harness.key_press(eframe::egui::Key::ArrowUp);
    harness.run();

    assert_ne!(draft_secs(&harness), 300, "the field did not change");
    assert_eq!(live_secs(&harness), 300, "applied while still being edited");
    harness.key_press(eframe::egui::Key::Enter);
    harness.run();
    assert_eq!(live_secs(&harness), draft_secs(&harness));
    assert_eq!(
        harness.state().retention_ui.flush_preset(),
        FlushPreset::Custom
    );
    assert!(
        (MIN_FLUSH_INTERVAL_SECS..=MAX_FLUSH_INTERVAL_SECS).contains(&draft_secs(&harness)),
        "the edited value left the bounds"
    );
}

#[test]
fn clicking_custom_keeps_the_value_and_selects_custom() {
    let (mut harness, _) = open_with(Some(pending_info(10)));
    custom_pill(&harness).click();
    harness.run();
    assert_eq!(draft_secs(&harness), 300);
    assert_eq!(
        harness.state().retention_ui.flush_preset(),
        FlushPreset::Custom
    );
}

#[test]
fn help_text_states_the_data_loss_window() {
    let (mut harness, _) = open_with(Some(pending_info(10)));
    harness.get_by_label_contains("written to disk all at once every 5 min");
    harness.get_by_label_contains("up to 5 min of history can be lost");

    let set_live = |h: &Harness<'static, App>, secs| {
        h.state().settings.write().unwrap().flush_interval_secs = secs;
    };
    set_live(&harness, 600);
    harness.run();
    harness.get_by_label_contains("every 10 min");
    harness.get_by_label_contains("up to 10 min of history can be lost");

    set_live(&harness, 30);
    harness.run();
    harness.get_by_label_contains("every 30 s");
}

#[test]
fn estimate_label_updates_with_preset() {
    let (mut harness, _) = open_with(Some(pending_info(10)));
    let estimate =
        |h: &Harness<'static, App>| text_value(&h.get_by_label_contains("Estimated writes"));

    harness.get_by_label("Real time").click();
    harness.run();
    let realtime = estimate(&harness);
    harness.get_by_label("Disk saver").click();
    harness.run();
    let saver = estimate(&harness);
    assert_ne!(
        realtime, saver,
        "the estimate did not change with the preset"
    );
    assert!(saver.contains("/day"), "{saver}");
}

// ---------------------------------------------------------------------------------------------
// Status line and "Write now"

#[test]
fn status_line_shows_pending_and_next_write() {
    let (harness, _) = open_with(Some(pending_info(312)));
    let time = format_local(NEXT_FLUSH_TS, "%H:%M");
    harness.get_by_label_contains(&format!(
        "312 measurements pending, next write around {time}"
    ));
}

#[test]
fn status_is_never_colour_only() {
    let (harness, _) = open_with(Some(pending_info(312)));
    harness.get_by_label_contains(&format!("{} 312 measurements pending", icons::TIMER));

    let (harness, _) = open_with(Some(failing_info()));
    harness.get_by_label_contains(&format!("{} Writing to disk failed", icons::WARNING));
}

#[test]
fn write_now_calls_control_once() {
    let (mut harness, control) = open_with(Some(pending_info(312)));
    assert_eq!(control.flush_calls(), 0);

    harness.get_by_label("Write now").click();
    settle(&mut harness, |_| control.flush_calls() >= 1);
    let time = format_local(FLUSHED_AT_TS, "%H:%M");
    settle(&mut harness, |h| {
        has_label_containing(h, &format!("Written at {time} (312 measurements)"))
    });
    assert_eq!(control.flush_calls(), 1);
    // The state is read again after the write: nothing is pending any more.
    settle(&mut harness, |h| {
        h.get_by_label("Write now").accesskit_node().is_disabled()
    });
    assert_eq!(control.flush_calls(), 1);
}

#[test]
fn write_now_disabled_when_nothing_pending() {
    let (mut harness, control) = open_with(Some(pending_info(0)));
    let button = harness.get_by_label("Write now");
    assert!(button.accesskit_node().is_disabled());
    button.click();
    harness.run();
    assert_eq!(control.flush_calls(), 0);
}

#[test]
fn write_now_runs_off_the_ui_thread() {
    let (mut harness, control) = open_with(Some(pending_info(312)));
    let release = control.hold_flush();

    harness.get_by_label("Write now").click();
    // The collector is stuck: frames keep running and the button shows the work in progress.
    settle(&mut harness, |_| control.flush_calls() >= 1);
    harness.run();
    let writing = harness.get_by_label("Writing…");
    assert!(writing.accesskit_node().is_disabled());

    release.send(()).expect("release the flush");
    settle(&mut harness, |h| has_label_containing(h, "Written at"));

    let ui_thread = std::thread::current().id();
    let threads = control.threads();
    assert!(!threads.is_empty());
    assert!(
        threads.iter().all(|t| *t != ui_thread),
        "pending() or flush_now() ran on the interface thread"
    );
}

#[test]
fn error_state_shows_write_now_and_copy_path() {
    let (mut harness, control) = open_with(Some(failing_info()));
    harness.get_by_label_contains("Writing to disk failed: disk full");
    harness.get_by_label_contains("40 measurements dropped");
    assert!(
        !harness
            .get_by_label("Write now")
            .accesskit_node()
            .is_disabled()
    );

    harness.get_by_label_contains("Copy folder path").click();
    harness.run();
    harness.get_by_label_contains("Path copied");
    assert_eq!(control.flush_calls(), 0);
}

#[test]
fn flush_failed_message_states_what_to_do() {
    let (harness, _) = open_with(Some(failing_info()));
    harness.get_by_label_contains("Retrying automatically");
    harness.get_by_label_contains("press Write now");
    harness.get_by_label_contains("free up disk space");
    // French too.
    let control = MockControl::new(Some(failing_info()));
    let harness = open(
        app_for(Some(control), Lang::Fr, UiMode::Advanced),
        "Écriture sur disque",
    );
    harness.get_by_label_contains("Nouvel essai automatique");
    harness.get_by_label_contains("Vous pouvez aussi utiliser Écrire maintenant");
    harness.get_by_label_contains("libérez de l'espace disque");
}

#[test]
fn failed_write_now_shows_its_cause() {
    let (mut harness, control) = open_with(Some(pending_info(312)));
    *control.flush_error.lock().unwrap() = Some("permission denied".to_string());
    harness.get_by_label("Write now").click();
    settle(&mut harness, |h| {
        has_label_containing(h, "Write failed: permission denied")
    });
}

#[test]
fn no_collector_state_is_explained() {
    // The default control of the app is the one of "no collector".
    let app = app_for(None, Lang::En, UiMode::Advanced);
    let mut harness = open(app, "Disk writes");
    settle(&mut harness, |h| {
        has_label_containing(h, "The collector is not running: nothing is recorded")
    });
    assert!(harness.query_by_label("Write now").is_none());
}

#[test]
fn simple_mode_hides_the_flush_section() {
    let control = MockControl::new(Some(pending_info(10)));
    let app = app_for(Some(control.clone()), Lang::En, UiMode::Simple);
    let mut harness = common::settings_harness(app);
    harness.run();
    assert!(harness.query_by_label("Disk writes").is_none());
    assert!(harness.query_by_label("Real time").is_none());
    assert_eq!(
        control.pending_calls(),
        0,
        "nothing is asked in simple mode"
    );
    // It is folded, not missing: the advanced settings of the history show it.
    harness.get_by_label("Advanced settings: History").click();
    // The section asks the collector as soon as it shows: its answer may repaint at any time.
    harness.run_ok();
    harness.get_by_label("Disk writes");
}

#[test]
fn settings_link_leads_to_the_section() {
    let control = MockControl::new(Some(pending_info(10)));
    let app = app_for(Some(control), Lang::En, UiMode::Advanced);
    let mut harness = common::settings_harness(app);
    harness.run();
    harness.get_by_label_contains("Adjust how often").click();
    harness.run();
    harness.run();
    let heading = harness.get_by_label("Disk writes").rect();
    assert!(
        heading.min.y >= 0.0 && heading.max.y <= common::WINDOW_SIZE.y,
        "the section is not on screen after the link was used: {heading:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// Polling

#[test]
fn status_poll_is_throttled_on_retention_view() {
    let control = MockControl::new(Some(pending_info(10)));
    let app = app_for(Some(control.clone()), Lang::En, UiMode::Advanced);
    let mut harness = open(app, "Disk writes");
    wait_for_pending_answer(&mut harness, &control);
    assert_eq!(control.pending_calls(), 1);

    // Samples arrive faster than every 10 s: no additional call.
    for _ in 0..5 {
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
    assert_eq!(control.pending_calls(), 1, "the poll is not throttled");

    // Hidden section: not even a call once the throttle has elapsed.
    harness
        .state_mut()
        .retention_ui
        .set_flush_poll_every(Duration::ZERO);
    harness.state_mut().tab = Tab::Processes;
    harness.run();
    for _ in 0..3 {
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
    assert_eq!(
        control.pending_calls(),
        1,
        "polled while the section is hidden"
    );
}

#[test]
fn status_refreshes_on_new_sample_not_every_frame() {
    let control = MockControl::new(Some(pending_info(10)));
    let app = app_for(Some(control.clone()), Lang::En, UiMode::Advanced);
    let mut harness = open(app, "Disk writes");
    harness
        .state_mut()
        .retention_ui
        .set_flush_poll_every(Duration::ZERO);
    wait_for_pending_answer(&mut harness, &control);
    let after_first = control.pending_calls();

    // Many frames without a new sample: no new call, and the frames settle (no repaint loop:
    // `run` panics when the interface keeps asking for new frames).
    for _ in 0..30 {
        harness.run();
    }
    assert_eq!(control.pending_calls(), after_first);

    // A new sample refreshes the status once.
    *control.info.lock().unwrap() = Some(pending_info(77));
    harness
        .state()
        .collector
        .shared
        .lock()
        .unwrap()
        .snapshot
        .system
        .ts += 5.0;
    settle(&mut harness, |h| {
        has_label_containing(h, "77 measurements pending")
    });
    assert_eq!(control.pending_calls(), after_first + 1);
}

// ---------------------------------------------------------------------------------------------
// Applying the delay

#[test]
fn a_new_delay_is_applied_and_tells_the_collector_once() {
    let control = MockControl::new(Some(pending_info(10)));
    let mut app = app_for(Some(control), Lang::En, UiMode::Advanced);
    let runner = Arc::new(MockRunner::default());
    app.maintenance = runner.clone();
    let mut harness = open(app, "Disk writes");

    harness.get_by_label("Disk saver").click();
    harness.run();
    assert_eq!(live_secs(&harness), 900, "the delay was not applied");
    settle(&mut harness, |_| runner.reloads.load(Ordering::SeqCst) >= 1);
    harness.run();
    assert_eq!(runner.reloads.load(Ordering::SeqCst), 1);
}

// ---------------------------------------------------------------------------------------------
// Accessibility, layout, texts

#[test]
fn flush_controls_have_accessible_names_and_visual_tab_order() {
    let (mut harness, _) = open_with(Some(pending_info(312)));
    for name in ["Real time", "Disk saver"] {
        harness.get_by_label(name);
    }
    balanced_pill(&harness);
    custom_pill(&harness);
    minutes_field(&harness);
    harness.get_by_label("Write now");

    // Visual order: the rects of the controls in reading order (row by row, then left to right).
    let rect = |n: egui_kittest::Node<'_>| n.rect();
    let rects = [
        rect(harness.get_by_label("Real time")),
        rect(balanced_pill(&harness)),
        rect(harness.get_by_label("Disk saver")),
        rect(custom_pill(&harness)),
        rect(minutes_field(&harness)),
        rect(harness.get_by_label("Write now")),
    ];
    for pair in rects.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        assert!(
            b.min.y > a.max.y - 1.0 || (b.min.y >= a.min.y - 1.0 && b.min.x > a.min.x),
            "controls are not in reading order: {a:?} then {b:?}"
        );
    }

    // Tab order: starting on the first pill, Tab visits the controls in that same order.
    harness.get_by_label("Real time").focus();
    harness.run();
    let focused = |h: &Harness<'static, App>| -> Option<&'static str> {
        [
            ("Real time", h.query_by_label("Real time")),
            ("Balanced", h.get_all_by_label("Balanced").last()),
            ("Disk saver", h.query_by_label("Disk saver")),
            ("Custom", Some(custom_pill(h))),
            ("Write delay", h.query_by_label_contains("Write delay")),
            ("Write now", h.query_by_label("Write now")),
        ]
        .into_iter()
        .find(|(_, node)| node.as_ref().is_some_and(|n| n.is_focused()))
        .map(|(name, _)| name)
    };
    assert_eq!(focused(&harness), Some("Real time"));
    for expected in [
        "Balanced",
        "Disk saver",
        "Custom",
        "Write delay",
        "Write now",
    ] {
        harness.key_press(eframe::egui::Key::Tab);
        harness.run();
        assert_eq!(focused(&harness), Some(expected), "Tab order");
    }
}

#[test]
fn french_flush_section_fits_without_clipping() {
    let control = MockControl::new(Some(pending_info(312)));
    let app = app_for(Some(control.clone()), Lang::Fr, UiMode::Advanced);
    let mut harness = common::settings_harness(app);
    // A narrow window: the longer French texts must wrap, not overflow.
    let width = 640.0;
    harness.set_size(Vec2::new(width, 900.0));
    harness.run();
    harness.get_by_label("Écriture sur disque").scroll_to_me();
    harness.run();
    wait_for_pending_answer(&mut harness, &control);

    let texts = [
        "Les mesures sont gardées en mémoire",
        "Écritures estimées",
        "mesures en attente",
        "Temps réel",
        "Économe disque",
        "Écrire maintenant",
    ];
    for text in texts {
        let rect = harness.get_by_label_contains(text).rect();
        assert!(
            rect.min.x >= 0.0 && rect.max.x <= width,
            "{text:?} is clipped by the window: {rect:?}"
        );
    }
    // The help text wraps over several lines instead of growing wide.
    let help = harness
        .get_by_label_contains("Les mesures sont gardées en mémoire")
        .rect();
    assert!(help.height() > 20.0, "the help text did not wrap: {help:?}");
}

#[test]
fn flush_texts_exist_in_both_languages() {
    let keys = [
        "retention.flush.title",
        "retention.flush.intro",
        "retention.flush.help",
        "retention.flush.minutes",
        "retention.flush.unit.min",
        "retention.flush.preset.realtime",
        "retention.flush.preset.balanced",
        "retention.flush.preset.saver",
        "retention.flush.preset.custom",
        "retention.flush.estimate",
        "retention.flush.pending",
        "retention.flush.failed",
        "retention.flush.write_now",
        "retention.flush.writing",
        "retention.flush.written",
        "retention.flush.write_error",
        "retention.flush.nothing",
        "retention.flush.copy_path",
        "retention.flush.path_copied",
        "retention.flush.no_collector",
        "retention.flush.link",
    ];
    for lang in [Lang::En, Lang::Fr] {
        for key in keys {
            let text =
                i18n::lookup(lang, key).unwrap_or_else(|| panic!("{key} is missing in {lang:?}"));
            assert!(!text.trim().is_empty(), "{key} is empty in {lang:?}");
        }
    }
    // The placeholders the interface fills in are present in both languages.
    for (key, placeholders) in [
        ("retention.flush.help", &["{delay}"][..]),
        ("retention.flush.pending", &["{count}", "{time}"][..]),
        ("retention.flush.failed", &["{error}", "{dropped}"][..]),
        ("retention.flush.written", &["{count}", "{time}"][..]),
        ("retention.flush.estimate", &["{size}"][..]),
    ] {
        for lang in [Lang::En, Lang::Fr] {
            let text = i18n::lookup(lang, key).expect("key");
            for p in placeholders {
                assert!(text.contains(p), "{key} ({lang:?}) lacks {p}");
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Reference captures

fn capture(name: &str, lang: Lang, theme: kernelpulse_core::config::ThemePref) {
    let _render = RENDER_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let control = MockControl::new(Some(pending_info(312)));
    let mut settings = common::test_settings(Some(theme));
    settings.language = Some(lang);
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path());
    app.retention_ui.write_control = control.clone();
    app.tab = Tab::Settings;
    let title = if lang == Lang::Fr {
        "Écriture sur disque"
    } else {
        "Disk writes"
    };
    let mut harness = open(app, title);
    wait_for_pending_answer(&mut harness, &control);
    harness.run();
    // The time of the next write depends on the time zone of the machine: masked.
    let masked = if lang == Lang::Fr {
        "mesures en attente"
    } else {
        "measurements pending"
    };
    let rect = harness.get_by_label_contains(masked).rect();
    harness.mask(Rect::from_min_max(
        Pos2::new(rect.min.x, rect.min.y),
        Pos2::new(common::WINDOW_SIZE.x, rect.max.y),
    ));
    let options = SnapshotOptions::new().output_path(common::snapshot_dir());
    harness.snapshot_options(name, &options);
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn flush_dark() {
    capture(
        "flush_dark",
        Lang::En,
        kernelpulse_core::config::ThemePref::Dark,
    );
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn flush_light() {
    capture(
        "flush_light",
        Lang::En,
        kernelpulse_core::config::ThemePref::Light,
    );
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn flush_fr_dark() {
    capture(
        "flush_fr_dark",
        Lang::Fr,
        kernelpulse_core::config::ThemePref::Dark,
    );
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn flush_fr_light() {
    capture(
        "flush_fr_light",
        Lang::Fr,
        kernelpulse_core::config::ThemePref::Light,
    );
}
