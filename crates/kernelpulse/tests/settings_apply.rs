//! Settings tab: every control applies and saves its setting by itself, without another click;
//! the cards, their advanced settings and their levels.
//!
//! The confirmation of a shorter retention is tested in `retention_view.rs`.

mod common;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use eframe::egui::accesskit::{Role, Toggled};
use eframe::egui::{self, Key, Vec2, vec2};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::{Harness, Node};
use kernelpulse::ui::{App, Tab, icons};
use kernelpulse_core::config::{
    Sensitivity, Settings, SettingsFault, SettingsRead, ThemePref, UiMode,
};
use kernelpulse_core::ipc::{MaintenanceReport, MaintenanceRunner};
use kernelpulse_core::lang::Lang;

/// Counts how often the collector is told to read the settings again: once per saved change.
#[derive(Default)]
struct CountingRunner {
    reloads: AtomicUsize,
    fails: bool,
}

impl MaintenanceRunner for CountingRunner {
    fn run_now(&self) -> anyhow::Result<MaintenanceReport> {
        Ok(MaintenanceReport::default())
    }

    fn reload_settings(&self) -> anyhow::Result<()> {
        self.reloads.fetch_add(1, Ordering::SeqCst);
        if self.fails {
            anyhow::bail!("no answer");
        }
        Ok(())
    }
}

fn open_with(settings: Settings, size: Vec2) -> (Harness<'static, App>, Arc<CountingRunner>) {
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path());
    let runner = Arc::new(CountingRunner::default());
    app.maintenance = runner.clone();
    app.tab = Tab::Settings;
    let mut h = common::settings_harness(app);
    h.set_size(size);
    h.run();
    (h, runner)
}

fn open(mode: UiMode) -> (Harness<'static, App>, Arc<CountingRunner>) {
    let mut settings = common::test_settings(None);
    settings.ui_mode = Some(mode);
    open_with(settings, common::WINDOW_SIZE)
}

fn live(h: &Harness<'static, App>) -> Settings {
    h.state().settings.read().unwrap().clone()
}

fn is_on(node: &Node<'_>) -> bool {
    node.accesskit_node().toggled() == Some(Toggled::True)
}

/// Runs frames until `done` holds (a worker thread tells the collector).
fn settle(
    h: &mut Harness<'static, App>,
    what: &str,
    done: impl Fn(&Harness<'static, App>) -> bool,
) {
    for _ in 0..300 {
        // Whatever comes up asks for a frame or two more.
        let _ = h.run_ok();
        if done(h) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for: {what}");
}

/// The bug this page was reworked for: "Dark" did nothing until a button at the very bottom of
/// the page was clicked.
#[test]
fn choosing_the_dark_theme_applies_at_once() {
    let mut app = common::test_app(Some(ThemePref::Light));
    app.tab = Tab::Settings;
    let mut h = common::settings_harness(app);
    h.run();
    assert!(!h.ctx.global_style().visuals.dark_mode);

    h.get_by_label("Dark").click();
    h.run();

    assert_eq!(h.state().settings.read().unwrap().theme, ThemePref::Dark);
    assert!(
        h.ctx.global_style().visuals.dark_mode,
        "the window still shows the light theme"
    );
}

// ---------------------------------------------------------------------------------------------
// Every setting of the page

/// What the user does to a control.
enum Do {
    /// Clicks the text.
    Click(&'static str),
    /// Moves the n-th slider of this name by one step.
    Slide(&'static str, usize),
    /// Types a higher number in the n-th number field of this name, validates.
    Raise(&'static str, usize),
    /// Types in the field, validates.
    Type(&'static str, &'static str),
    /// Opens the list, picks a value.
    Pick(&'static str, &'static str),
}

/// The value at every path of the settings file (`thresholds.io_bps`); a list is one value.
fn leaves(s: &Settings) -> BTreeMap<String, serde_json::Value> {
    fn walk(path: String, v: serde_json::Value, out: &mut BTreeMap<String, serde_json::Value>) {
        match v {
            serde_json::Value::Object(fields) => {
                for (key, v) in fields {
                    let path = if path.is_empty() {
                        key
                    } else {
                        format!("{path}.{key}")
                    };
                    walk(path, v, out);
                }
            }
            v => {
                out.insert(path, v);
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(String::new(), serde_json::to_value(s).unwrap(), &mut out);
    out
}

fn perform(h: &mut Harness<'static, App>, action: &Do) {
    let nth = |h: &Harness<'static, App>,
               role: Role,
               label: &'static str,
               n: usize,
               act: fn(&Node<'_>)| {
        let node = h
            .get_all_by_role_and_label(role, label)
            .nth(n)
            .unwrap_or_else(|| panic!("no {role:?} number {n} named {label:?}"));
        act(&node);
    };
    match *action {
        Do::Click(label) => {
            h.get_by_label(label).scroll_to_me();
            h.run();
            h.get_by_label(label).click();
        }
        Do::Slide(label, n) => nth(h, Role::Slider, label, n, |s| s.increment_accesskit()),
        Do::Raise(label, n) => {
            nth(h, Role::SpinButton, label, n, |f| f.focus());
            h.run();
            nth(h, Role::SpinButton, label, n, |f| f.type_text("900"));
            h.run();
            h.key_press(Key::Enter);
        }
        Do::Type(label, text) => {
            h.get_by_label(label).focus();
            h.run();
            h.get_by_label(label).type_text(text);
            h.run();
            h.key_press(Key::Enter);
        }
        Do::Pick(label, value) => {
            h.get_by_role_and_label(Role::ComboBox, label)
                .scroll_to_me();
            h.run();
            h.get_by_role_and_label(Role::ComboBox, label).click();
            h.run();
            h.get_by_label(value).click();
        }
    }
    h.run();
}

/// The general rule of the page. A setting added to the settings file must be added either to the
/// controls below or to the list of those the page does not show.
#[test]
fn every_setting_of_the_page_applies_without_another_click() {
    const CONTROLS: &[(&str, Do)] = &[
        ("theme", Do::Click("Light")),
        ("text_scale", Do::Slide("Text size", 0)),
        (
            "refresh_ms",
            Do::Slide("Refresh of the window every (s)", 0),
        ),
        (
            "memory_window_secs",
            Do::Slide("Length of the live graphs (s)", 0),
        ),
        (
            "persist_every_secs",
            Do::Slide("One measurement recorded every (s)", 0),
        ),
        (
            "persist_top_n",
            Do::Slide("Processes per measurement (top CPU + top memory)", 0),
        ),
        (
            "retention.system.raw_hours",
            Do::Raise("System measures", 0),
        ),
        (
            "retention.system.minute_days",
            Do::Raise("System measures", 1),
        ),
        (
            "retention.system.hour_days",
            Do::Raise("System measures", 2),
        ),
        (
            "retention.process.raw_hours",
            Do::Raise("Per-process measures", 0),
        ),
        (
            "retention.process.minute_days",
            Do::Raise("Per-process measures", 1),
        ),
        (
            "retention.process.hour_days",
            Do::Raise("Per-process measures", 2),
        ),
        ("retention.events_days", Do::Raise("Events (days)", 0)),
        ("retention.anomalies_days", Do::Raise("Anomalies (days)", 0)),
        ("retention.max_db_mb", Do::Raise("Size ceiling (MB)", 0)),
        ("flush_interval_secs", Do::Click("Disk saver")),
        (
            "thresholds.cpu_sustained_pct",
            Do::Slide("Sustained CPU (% of a core)", 0),
        ),
        (
            "thresholds.cpu_sustained_secs",
            Do::Slide("… for at least (s)", 0),
        ),
        (
            "thresholds.mem_share_warn",
            Do::Slide("Memory: warning (share of the RAM)", 0),
        ),
        (
            "thresholds.mem_share_crit",
            Do::Slide("Memory: critical (share of the RAM)", 0),
        ),
        (
            "thresholds.leak_window_secs",
            Do::Slide("Memory leak: observation window (s)", 0),
        ),
        (
            "thresholds.leak_min_bytes_per_min",
            Do::Slide("Memory leak: minimum growth (MiB/min)", 0),
        ),
        (
            "thresholds.io_bps",
            Do::Slide("I/O storm: throughput (MiB/s)", 0),
        ),
        (
            "thresholds.io_sustained_secs",
            Do::Slide("… for at least (s)", 1),
        ),
        (
            "thresholds.stuck_secs",
            Do::Slide("Zombie / stuck I/O after (s)", 0),
        ),
        (
            "thresholds.crash_loop_count",
            Do::Slide("Crash loop: quick exits", 0),
        ),
        (
            "thresholds.crash_loop_window_secs",
            Do::Slide("… within a window of (s)", 0),
        ),
        (
            "thresholds.max_children",
            Do::Slide("Maximum direct children", 0),
        ),
        ("notification_policy.preset", Do::Click("Silent level")),
        (
            "notification_policy.muted_kinds",
            Do::Click("Probable memory leak"),
        ),
        (
            "notifications_snoozed_until",
            Do::Click("Snooze for 1 hour"),
        ),
        ("notifications", Do::Click("Show desktop notifications")),
        (
            "insights.triage",
            Do::Click("Lower alerts that stay within the usual range"),
        ),
        (
            "insights.enabled",
            Do::Click("Learn what is usual for each program"),
        ),
        ("ai_models.claude_api", Do::Type("Model", "-test")),
        ("ai_effort", Do::Pick("Reasoning effort", "max")),
        ("ai_provider", Do::Click("Gemini API")),
        // Last: the names above are in English.
        ("language", Do::Click("Automatic (system)")),
    ];
    // Chosen elsewhere, or not offered by the interface.
    const NOT_ON_THE_PAGE: &[&str] = &[
        // Lot 3b, task R7 adds these two controls: move them to CONTROLS then.
        "ai_history.enabled",
        "ai_history.max_rounds",
        "background_interval_ms",
        "flush_max_rows",
        "ignore",
        "not_antivirus_notice_seen",
        "persist_process_secs",
        "tutorial.offer",
        "tutorial.version_seen",
        "ui_mode",
    ];

    let (mut h, runner) = open(UiMode::Advanced);
    for (i, (path, action)) in CONTROLS.iter().enumerate() {
        let before = leaves(&live(&h));
        perform(&mut h, action);
        let after = live(&h);
        assert_eq!(h.state().settings_draft, after, "{path}: not applied");
        let after = leaves(&after);
        let changed: Vec<_> = after
            .iter()
            .filter(|(key, value)| before.get(*key) != Some(value))
            .map(|(key, _)| key.as_str())
            .collect();
        assert_eq!(changed, [*path], "{path}: unexpected effect");
        settle(&mut h, "the collector is told", |_| {
            runner.reloads.load(Ordering::SeqCst) > i
        });
        assert_eq!(
            runner.reloads.load(Ordering::SeqCst),
            i + 1,
            "{path}: saved more than once"
        );
    }

    let covered: BTreeSet<_> = CONTROLS
        .iter()
        .map(|(path, _)| path.to_string())
        .chain(NOT_ON_THE_PAGE.iter().map(|path| path.to_string()))
        .collect();
    let all: BTreeSet<_> = leaves(&common::test_settings(None)).into_keys().collect();
    assert_eq!(all, covered, "a setting is neither tested nor listed");
}

#[test]
fn opening_the_page_changes_nothing() {
    // Values a hand-edited file may hold, outside what the sliders offer.
    let mut settings = common::test_settings(None);
    settings.refresh_ms = 200;
    settings.thresholds.stuck_secs = 1000.0;
    let (mut h, runner) = open_with(settings.clone(), common::WINDOW_SIZE);
    for _ in 0..5 {
        h.run();
    }
    assert_eq!(live(&h), settings);
    assert_eq!(runner.reloads.load(Ordering::SeqCst), 0);
    assert!(h.query_by_label_contains("Settings saved").is_none());
}

#[test]
fn a_saved_change_is_confirmed_discreetly() {
    let (mut h, _) = open(UiMode::Simple);
    h.get_by_label("Light").click();
    h.run();
    // Once the file is written.
    settle(&mut h, "the change is confirmed", |h| {
        h.query_by_label_contains("Settings saved").is_some()
    });
}

#[test]
fn a_collector_that_cannot_be_told_is_reported() {
    let mut app = common::test_app(None);
    app.maintenance = Arc::new(CountingRunner {
        fails: true,
        ..Default::default()
    });
    app.tab = Tab::Settings;
    let mut h = common::settings_harness(app);
    h.run();
    h.get_by_label("Light").click();
    settle(&mut h, "the failure is shown", |h| {
        h.query_by_label_contains("no answer").is_some()
    });
    assert_eq!(live(&h).theme, ThemePref::Light);
}

// ---------------------------------------------------------------------------------------------
// Writing the file

/// What the writer of the settings file and the collector saw, in order.
#[derive(Default)]
struct Journal {
    lines: std::sync::Mutex<Vec<String>>,
    fail_writes: AtomicBool,
    /// The writer waits as long as this is set.
    hold_writes: AtomicBool,
}

impl Journal {
    fn lines(&self) -> Vec<String> {
        self.lines.lock().unwrap().clone()
    }
}

/// The collector of a [`Journal`].
struct JournalRunner(Arc<Journal>);

impl MaintenanceRunner for JournalRunner {
    fn run_now(&self) -> anyhow::Result<MaintenanceReport> {
        Ok(MaintenanceReport::default())
    }

    fn reload_settings(&self) -> anyhow::Result<()> {
        self.0.lines.lock().unwrap().push("reload".into());
        Ok(())
    }
}

/// The settings page with a writer that takes `write_time` and notes the theme it writes.
fn open_journaled(write_time: Duration) -> (Harness<'static, App>, Arc<Journal>) {
    let mut app = common::test_app(None);
    let journal = Arc::new(Journal::default());
    app.maintenance = Arc::new(JournalRunner(journal.clone()));
    let j = journal.clone();
    app.set_settings_writer(move |s: &Settings| {
        while j.hold_writes.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(write_time);
        if j.fail_writes.load(Ordering::SeqCst) {
            anyhow::bail!("disk full");
        }
        j.lines.lock().unwrap().push(format!("write {:?}", s.theme));
        Ok(())
    });
    app.tab = Tab::Settings;
    let mut h = common::settings_harness(app);
    h.run();
    (h, journal)
}

/// The file is written off the interface thread, the last value wins, and the collector is told
/// after the file holds it.
#[test]
fn writes_keep_their_order_and_the_collector_comes_after() {
    let (mut h, journal) = open_journaled(Duration::from_millis(50));
    journal.hold_writes.store(true, Ordering::SeqCst);
    h.get_by_label("Light").click();
    h.run();
    assert!(journal.lines().is_empty(), "the frame waited for the disk");
    h.get_by_label("Dark").click();
    h.run();
    journal.hold_writes.store(false, Ordering::SeqCst);
    settle(&mut h, "the last value is written and told", |_| {
        journal
            .lines()
            .ends_with(&["write Dark".into(), "reload".into()])
    });
    let lines = journal.lines();
    assert!(
        lines == ["write Light", "reload", "write Dark", "reload"]
            || lines == ["write Light", "write Dark", "reload"]
            || lines == ["write Dark", "reload"],
        "{lines:?}"
    );
    settle(&mut h, "the save is said", |h| {
        h.query_by_label_contains("Settings saved").is_some()
    });
}

#[test]
fn a_pending_write_is_finished_when_the_window_closes() {
    let (mut h, journal) = open_journaled(Duration::from_millis(300));
    h.get_by_label("Light").click();
    h.run();
    drop(h);
    assert_eq!(
        journal.lines().first().map(String::as_str),
        Some("write Light")
    );
}

/// The collector of a [`Journal`] that is slow to answer: it notes that it was told when the call
/// starts, and "told" when the call ends, which is `hold` later or when `release` is set.
struct SlowRunner {
    journal: Arc<Journal>,
    hold: Duration,
    release: Arc<AtomicBool>,
}

impl MaintenanceRunner for SlowRunner {
    fn run_now(&self) -> anyhow::Result<MaintenanceReport> {
        Ok(MaintenanceReport::default())
    }

    fn reload_settings(&self) -> anyhow::Result<()> {
        self.journal.lines.lock().unwrap().push("reload".into());
        let start = Instant::now();
        while start.elapsed() < self.hold && !self.release.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.journal.lines.lock().unwrap().push("told".into());
        Ok(())
    }
}

/// The settings page with an instant writer and a collector that answers after `hold`.
fn open_with_slow_collector(
    hold: Duration,
) -> (Harness<'static, App>, Arc<Journal>, Arc<AtomicBool>) {
    let mut app = common::test_app(None);
    let journal = Arc::new(Journal::default());
    let release = Arc::new(AtomicBool::new(false));
    app.maintenance = Arc::new(SlowRunner {
        journal: journal.clone(),
        hold,
        release: release.clone(),
    });
    let j = journal.clone();
    app.set_settings_writer(move |s: &Settings| {
        j.lines.lock().unwrap().push(format!("write {:?}", s.theme));
        Ok(())
    });
    app.tab = Tab::Settings;
    let mut h = common::settings_harness(app);
    h.run();
    (h, journal, release)
}

/// A collector that does not answer holds nothing back: the next change is written at once, and
/// closing the window does not wait for the collector (it gives it a second, not the ten
/// seconds of a write).
#[test]
fn a_collector_that_does_not_answer_does_not_hold_the_writes_back() {
    let (mut h, journal, release) = open_with_slow_collector(Duration::from_secs(30));
    h.get_by_label("Light").click();
    h.run();
    settle(&mut h, "the first change is written and told", |_| {
        journal.lines() == ["write Light", "reload"]
    });
    // The collector is still busy with the first change.
    h.get_by_label("Dark").click();
    h.run();
    settle(&mut h, "the second change is written", |_| {
        journal.lines().contains(&"write Dark".to_string())
    });
    let start = Instant::now();
    drop(h);
    let waited = start.elapsed();
    release.store(true, Ordering::SeqCst);
    assert!(
        waited < Duration::from_secs(4),
        "closing waited {waited:?} for the collector"
    );
    assert!(
        journal.lines().contains(&"write Dark".to_string()),
        "{:?}",
        journal.lines()
    );
}

/// The collector is told of a change made just before the window closes, when it answers soon.
#[test]
fn closing_the_window_lets_the_collector_hear_a_last_change() {
    let (mut h, journal, _release) = open_with_slow_collector(Duration::from_millis(500));
    h.get_by_label("Light").click();
    h.run();
    drop(h);
    assert_eq!(journal.lines(), ["write Light", "reload", "told"]);
}

/// A write that fails is said until it is done, and "Retry" does it again.
#[test]
fn a_failed_write_stays_said_and_can_be_retried() {
    let (mut h, journal) = open_journaled(Duration::ZERO);
    journal.fail_writes.store(true, Ordering::SeqCst);
    h.get_by_label("Light").click();
    // The new theme and the line that comes up take a few more frames.
    let _ = h.run_ok();
    settle(&mut h, "the failure is shown", |h| {
        h.query_by_label("Retry").is_some()
    });
    assert_eq!(live(&h).theme, ThemePref::Light, "the choice is kept");
    assert!(journal.lines().is_empty(), "the collector was told");
    h.get_by_label_contains("disk full");
    h.get_by_label_contains("not saved");

    journal.fail_writes.store(false, Ordering::SeqCst);
    h.get_by_label("Retry").click();
    h.run();
    settle(&mut h, "the retry is written and told", |_| {
        journal.lines() == ["write Light", "reload"]
    });
    settle(&mut h, "the failure is no longer said", |h| {
        h.query_by_label("Retry").is_none() && h.query_by_label_contains("not saved").is_none()
    });
    // Told once.
    for _ in 0..5 {
        h.run();
    }
    assert_eq!(journal.lines(), ["write Light", "reload"]);
}

/// A collector whose answer to "read the settings again" ends in a panic.
struct PanickingRunner;

impl MaintenanceRunner for PanickingRunner {
    fn run_now(&self) -> anyhow::Result<MaintenanceReport> {
        Ok(MaintenanceReport::default())
    }

    fn reload_settings(&self) -> anyhow::Result<()> {
        panic!("scripted failure");
    }
}

/// A panic while the collector is told is a collector that could not be told: it is said, and
/// the window does not wait for an answer that will never come.
#[test]
fn a_panic_while_telling_the_collector_is_a_failed_tell() {
    let mut app = common::test_app(None);
    app.maintenance = Arc::new(PanickingRunner);
    app.set_settings_writer(|_: &Settings| Ok(()));
    app.tab = Tab::Settings;
    let mut h = common::settings_harness(app);
    h.run();
    h.get_by_label("Light").click();
    settle(&mut h, "the failure is shown", |h| {
        h.query_by_label_contains("could not be told").is_some()
    });
    // A second change is told as well: the thread is still there.
    h.get_by_label("Dark").click();
    h.run();
    let start = Instant::now();
    drop(h);
    assert!(
        start.elapsed() < Duration::from_millis(800),
        "closing waited {:?}",
        start.elapsed()
    );
}

// ---------------------------------------------------------------------------------------------
// When an edit is over

/// The text would change its size under the mouse, and the file be written at every frame.
#[test]
fn a_slider_applies_when_it_is_released() {
    let (mut h, runner) = open(UiMode::Advanced);
    let start = h
        .get_by_role_and_label(Role::Slider, "Text size")
        .rect()
        .center();
    h.hover_at(start);
    h.drag_at(start);
    h.run();
    for dx in [4.0, 8.0, 12.0] {
        h.hover_at(start + vec2(dx, 0.0));
        h.run();
    }
    assert_ne!(h.state().settings_draft.text_scale, 1.0, "nothing moved");
    assert_eq!(live(&h).text_scale, 1.0, "applied during the drag");
    assert_eq!(runner.reloads.load(Ordering::SeqCst), 0);

    h.drop_at(start + vec2(12.0, 0.0));
    h.run();
    assert_eq!(live(&h).text_scale, h.state().settings_draft.text_scale);
    assert_ne!(live(&h).text_scale, 1.0);
    settle(&mut h, "the collector is told", |_| {
        runner.reloads.load(Ordering::SeqCst) == 1
    });
}

/// Types in the field without leaving it.
fn type_events_days(h: &mut Harness<'static, App>, days: &str) {
    h.get_by_label("Events (days)").focus();
    h.run();
    h.get_by_label("Events (days)").type_text(days);
    h.run();
}

#[test]
fn a_field_applies_when_it_is_left() {
    let (mut h, _) = open(UiMode::Advanced);
    type_events_days(&mut h, "90");
    assert_eq!(live(&h).retention.events_days, 30, "applied too early");
    // The next field takes the focus: it is another edit.
    h.key_press(Key::Tab);
    h.run();
    assert_eq!(live(&h).retention.events_days, 90);
}

/// A field that keeps the focus is no reason to wait for it: the edit is the drag.
#[test]
fn a_drag_applies_on_release_while_a_field_has_the_focus() {
    for (label, role) in [
        ("Text size", Role::Slider),
        ("Events (days)", Role::SpinButton),
    ] {
        let (mut h, _) = open(UiMode::Advanced);
        let before = live(&h);
        h.get_by_label("Model").focus();
        h.run();
        h.get_by_role_and_label(role, label).scroll_to_me();
        h.run();
        let start = h.get_by_role_and_label(role, label).rect().center();
        h.hover_at(start);
        h.drag_at(start);
        h.run();
        for dx in [10.0, 20.0, 30.0] {
            h.hover_at(start + vec2(dx, 0.0));
            h.run();
        }
        assert_eq!(live(&h), before, "{label}: applied during the drag");
        h.drop_at(start + vec2(30.0, 0.0));
        h.run();
        assert_ne!(live(&h), before, "{label}: not applied on release");
        assert_eq!(live(&h), h.state().settings_draft, "{label}");
    }
}

/// What was typed and not validated is applied with the drag that follows it.
#[test]
fn a_drag_after_typing_applies_both() {
    let (mut h, _) = open(UiMode::Advanced);
    type_events_days(&mut h, "90");
    let label = "Anomalies (days)";
    h.get_by_label(label).scroll_to_me();
    h.run();
    let start = h.get_by_label(label).rect().center();
    h.hover_at(start);
    h.drag_at(start);
    h.run();
    h.hover_at(start + vec2(30.0, 0.0));
    h.run();
    h.drop_at(start + vec2(30.0, 0.0));
    h.run();
    let retention = live(&h).retention;
    assert_eq!(retention.events_days, 90);
    assert!(retention.anomalies_days > 90, "the drag was not applied");
}

/// Types in the field and presses `key` in the same frame: a slow frame holds both. (With Tab
/// egui hands the text to the field that takes the focus: nothing to apply in this one.)
fn type_and_press_in_one_frame(h: &mut Harness<'static, App>, text: &str, key: Key) {
    h.get_by_label("Events (days)").focus();
    h.run();
    let events = &mut h.input_mut().events;
    events.push(egui::Event::Text(text.to_owned()));
    for pressed in [true, false] {
        events.push(egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.step();
    h.run();
}

/// The last key and the Enter that validates it can arrive in one frame.
#[test]
fn a_value_typed_and_validated_in_one_frame_is_applied() {
    let (mut h, _) = open(UiMode::Advanced);
    type_and_press_in_one_frame(&mut h, "90", Key::Enter);
    assert_eq!(live(&h).retention.events_days, 90);
}

#[test]
fn escape_gives_the_previous_value_back() {
    for (label, typed) in [
        ("Events (days)", "90"),
        ("Events (days)", "5"),
        ("Model", "-test"),
    ] {
        let (mut h, runner) = open(UiMode::Advanced);
        let before = live(&h);
        h.get_by_label(label).focus();
        h.run();
        h.get_by_label(label).type_text(typed);
        h.run();
        assert_ne!(h.state().settings_draft, before, "{label}: nothing typed");
        h.key_press(Key::Escape);
        h.run();
        assert!(h.query_by_label("Shorten").is_none());
        assert_eq!(live(&h), before, "{label}: applied");
        assert_eq!(h.state().settings_draft, before, "{label}: still shown");
        assert_eq!(runner.reloads.load(Ordering::SeqCst), 0);
    }
}

/// The fields show rounded numbers, and their range may be narrower than what the file holds:
/// going through them with the keyboard is not an edit.
#[test]
fn tab_through_the_page_changes_nothing() {
    let levels = [Sensitivity::Normal, Sensitivity::High, Sensitivity::Low].map(|level| Settings {
        thresholds: level.thresholds().unwrap(),
        ..common::test_settings(None)
    });
    let mut by_hand = common::test_settings(None);
    by_hand.refresh_ms = 4_700;
    by_hand.persist_every_secs = 12.345;
    by_hand.text_scale = 1.234;
    by_hand.flush_interval_secs = 100;
    by_hand.thresholds.stuck_secs = 1000.0;
    by_hand.thresholds.io_bps = 12_345_678.9;
    by_hand.retention.events_days = 5_000;
    by_hand.retention.max_db_mb = 200_000;
    for mode in [UiMode::Simple, UiMode::Advanced] {
        for settings in levels.iter().cloned().chain([by_hand.clone()]) {
            let settings = Settings {
                ui_mode: Some(mode),
                ..settings
            };
            let (mut h, runner) = open_with(settings.clone(), common::WINDOW_SIZE);
            let mut fields = BTreeSet::new();
            for _ in 0..130 {
                h.key_press(Key::Tab);
                h.run_ok();
                if let Some(node) = h
                    .get_all_by_role(Role::SpinButton)
                    .find(|n| n.accesskit_node().is_focused())
                {
                    fields.insert(node.accesskit_node().label().unwrap_or_default());
                }
                assert_eq!(live(&h), settings, "{mode:?}, after {:?}", fields.last());
            }
            if mode == UiMode::Advanced {
                assert!(
                    fields.len() >= 20,
                    "only {} fields were visited",
                    fields.len()
                );
            }
            assert_eq!(runner.reloads.load(Ordering::SeqCst), 0);
        }
    }
}

#[test]
fn arrow_keys_step_the_durations_by_one() {
    let (mut h, _) = open(UiMode::Advanced);
    h.get_by_label("Events (days)").focus();
    h.run();
    for _ in 0..3 {
        h.key_press(Key::ArrowUp);
        h.run();
    }
    h.key_press(Key::Enter);
    h.run();
    assert_eq!(live(&h).retention.events_days, 33);
}

#[test]
fn leaving_the_page_does_not_lose_the_edit() {
    let (mut h, _) = open(UiMode::Advanced);
    type_events_days(&mut h, "90");
    h.state_mut().tab = Tab::Processes;
    h.run();
    assert_eq!(live(&h).retention.events_days, 90);
}

#[test]
fn a_shorter_retention_is_not_applied_under_the_guided_tour() {
    let (mut h, _) = open(UiMode::Advanced);
    h.state_mut().start_guided_tour();
    h.run();
    h.state_mut().tab = Tab::Settings;
    h.run();
    h.get_by_label("Lightweight").click_accesskit();
    h.run();
    assert!(h.state().tour.is_active());
    assert!(h.query_by_label("Shorten").is_none(), "two windows at once");
    let standard = common::test_settings(None).retention;
    assert_eq!(live(&h).retention, standard);
    assert_eq!(h.state().settings_draft.retention, standard);
    h.get_by_label_contains("end the guided tour");
}

// ---------------------------------------------------------------------------------------------
// Levels

#[test]
fn responsiveness_sets_three_values_and_falls_back_to_custom() {
    let (mut h, _) = open(UiMode::Advanced);
    h.get_by_label("Economy").click();
    h.run();
    let s = live(&h);
    assert_eq!(
        (s.refresh_ms, s.persist_every_secs, s.memory_window_secs),
        (3000, 30.0, 300.0)
    );
    assert!(is_on(&h.get_by_label("Economy")));

    perform(&mut h, &Do::Slide("Refresh of the window every (s)", 0));
    assert!(!is_on(&h.get_by_label("Economy")));
    let custom = h.get_all_by_label("Custom").next().expect("Custom");
    assert!(is_on(&custom), "other values are not shown as Custom");
}

#[test]
fn sensitivity_sets_the_thresholds_and_falls_back_to_custom() {
    let (mut h, _) = open(UiMode::Advanced);
    assert!(is_on(&h.get_by_label("Normal")));
    for (label, level) in [("High", Sensitivity::High), ("Low", Sensitivity::Low)] {
        perform(&mut h, &Do::Click(label));
        assert_eq!(Some(live(&h).thresholds), level.thresholds());
        assert!(is_on(&h.get_by_label(label)));
    }
    perform(&mut h, &Do::Slide("Zombie / stuck I/O after (s)", 0));
    assert_eq!(Sensitivity::of(&live(&h).thresholds), Sensitivity::Custom);
    assert!(!is_on(&h.get_by_label("Low")));
}

#[test]
fn choosing_custom_opens_the_values_and_changes_nothing() {
    let (mut h, runner) = open(UiMode::Simple);
    let before = live(&h);
    let field = "Refresh of the window every (s)";
    assert!(h.query_by_role_and_label(Role::Slider, field).is_none());
    h.get_all_by_label("Custom").next().expect("Custom").click();
    h.run();
    h.get_by_role_and_label(Role::Slider, field);
    assert_eq!(live(&h), before);
    assert_eq!(runner.reloads.load(Ordering::SeqCst), 0);
}

// ---------------------------------------------------------------------------------------------
// Cards

const WITH_ADVANCED: [&str; 5] = [
    "Collection",
    "History",
    "Alerts",
    "Desktop notifications",
    "AI analysis",
];

fn advanced_is_open(h: &Harness<'static, App>, part: &str) -> bool {
    h.get_by_label(&format!("Advanced settings: {part}"))
        .accesskit_node()
        .data()
        .is_expanded()
        == Some(true)
}

#[test]
fn advanced_settings_follow_the_interface_mode() {
    let (h, _) = open(UiMode::Simple);
    for part in WITH_ADVANCED {
        assert!(!advanced_is_open(&h, part), "{part}");
    }
    assert!(h.query_by_label("Advanced settings: Appearance").is_none());
    let (h, _) = open(UiMode::Advanced);
    for part in WITH_ADVANCED {
        assert!(advanced_is_open(&h, part), "{part}");
    }
}

/// What eframe keeps between two launches.
#[derive(Default)]
struct MemoryStorage(HashMap<String, String>);

impl eframe::Storage for MemoryStorage {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.to_string(), value);
    }
    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }
    fn flush(&mut self) {}
}

#[test]
fn opened_advanced_settings_are_remembered() {
    let (mut h, _) = open(UiMode::Simple);
    h.get_by_label("Advanced settings: Collection").click();
    h.run();
    assert!(advanced_is_open(&h, "Collection"));
    let mut storage = MemoryStorage::default();
    h.state().save_state(&mut storage);

    let (mut h, _) = open(UiMode::Simple);
    h.state_mut().restore_state(&storage);
    h.state_mut().tab = Tab::Settings;
    h.run();
    assert!(advanced_is_open(&h, "Collection"));
    assert!(
        !advanced_is_open(&h, "History"),
        "the others follow the mode"
    );

    // A damaged value is ignored.
    for value in storage.0.values_mut() {
        *value = "{".into();
    }
    h.state_mut().restore_state(&storage);
    h.state_mut().tab = Tab::Settings;
    h.run();
    assert!(!advanced_is_open(&h, "Collection"));
}

#[test]
fn the_list_of_parts_brings_a_card_into_view() {
    // The last card never reaches the top of the page.
    for (part, icon, inside) in [
        ("Alerts", icons::WARNING, "Sensitivity"),
        ("AI analysis", icons::ROBOT, "Provider"),
    ] {
        let (mut h, _) = open(UiMode::Advanced);
        let shown = |h: &Harness<'static, App>| {
            let rect = h.get_by_label(inside).rect();
            rect.min.y >= 0.0 && rect.max.y <= common::WINDOW_SIZE.y
        };
        assert!(!shown(&h), "{part} is already on screen: nothing to test");
        let entry = format!("{icon} {part}");
        h.get_by_label(&entry).click();
        h.run();
        assert!(shown(&h), "{part}");
        assert!(is_on(&h.get_by_label(&entry)), "{part} is not highlighted");
        let first = format!("{} Appearance", icons::CIRCLE_HALF);
        assert!(
            !is_on(&h.get_by_label(&first)),
            "{part}: two entries are on"
        );
    }
}

/// Scrolling by hand moves the highlight along.
#[test]
fn the_list_of_parts_follows_the_scroll() {
    let (mut h, _) = open(UiMode::Advanced);
    let entry = |icon: &str, part: &str| format!("{icon} {part}");
    assert!(is_on(
        &h.get_by_label(&entry(icons::CIRCLE_HALF, "Appearance"))
    ));
    h.get_by_label("Sensitivity").scroll_to_me();
    h.run();
    // The list is one frame behind.
    h.step();
    assert!(!is_on(
        &h.get_by_label(&entry(icons::CIRCLE_HALF, "Appearance"))
    ));
}

#[test]
fn the_page_fits_a_900_px_window() {
    for (lang, width) in [
        (Lang::En, 900.0),
        (Lang::Fr, 900.0),
        // Below, the list of parts is above the cards.
        (Lang::Fr, 640.0),
    ] {
        let mut settings = common::test_settings(None);
        settings.language = Some(lang);
        let (h, _) = open_with(settings, vec2(width, 700.0));
        let mut seen = 0;
        for node in h.get_all_by(|n| {
            matches!(
                n.role(),
                Role::Button
                    | Role::Slider
                    | Role::SpinButton
                    | Role::CheckBox
                    | Role::ComboBox
                    | Role::TextInput
                    | Role::PasswordInput
                    | Role::Label
            )
        }) {
            let rect = node.rect();
            // The top bar is not part of the page.
            if rect.min.y < 40.0 && rect.min.y > 0.0 {
                continue;
            }
            seen += 1;
            assert!(
                rect.min.x >= 0.0 && rect.max.x <= width,
                "{lang:?}, {width} px: {:?} is cut: {rect:?}",
                node.accesskit_node().label()
            );
        }
        assert!(seen > 80, "only {seen} widgets were checked");
    }
}

// ---------------------------------------------------------------------------------------------
// A settings file that exists but could not be read

fn damaged() -> SettingsFault {
    SettingsFault::Damaged("expected value at line 1".into())
}

/// The settings page, started while `settings.json` could not be read: it holds the defaults.
fn open_with_unreadable_file() -> (Harness<'static, App>, Arc<Journal>) {
    let mut app = common::test_app(None);
    let journal = Arc::new(Journal::default());
    app.maintenance = Arc::new(JournalRunner(journal.clone()));
    let j = journal.clone();
    app.set_settings_writer(move |s: &Settings| {
        j.lines.lock().unwrap().push(format!("write {:?}", s.theme));
        Ok(())
    });
    app.set_settings_fault(Some(damaged()));
    // The file is still not readable when it is looked at again.
    app.set_settings_reader(Arc::new(|| SettingsRead {
        settings: Settings::default(),
        fault: Some(damaged()),
    }));
    app.tab = Tab::Settings;
    let mut h = common::settings_harness(app);
    h.run();
    (h, journal)
}

#[test]
fn the_page_says_the_file_could_not_be_read_and_offers_to_retry() {
    let (h, journal) = open_with_unreadable_file();
    h.get_by_label_contains("could not be read");
    h.get_by_label_contains("expected value at line 1");
    h.get_by_label("Retry");
    assert!(journal.lines().is_empty());
}

#[test]
fn nothing_is_saved_by_itself_while_the_file_could_not_be_read() {
    let (mut h, journal) = open_with_unreadable_file();
    h.state_mut().set_language(Some(Lang::Fr));
    for _ in 0..5 {
        h.run();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(journal.lines().is_empty(), "{:?}", journal.lines());
    assert_eq!(
        live(&h).language,
        Some(Lang::Fr),
        "the choice is still in force"
    );
}

#[test]
fn retrying_adopts_the_file_once_it_can_be_read() {
    let (mut h, journal) = open_with_unreadable_file();
    let fixed = Settings {
        theme: ThemePref::Dark,
        refresh_ms: 2_345,
        ..Settings::default()
    };
    let answer = fixed.clone();
    h.state_mut()
        .set_settings_reader(Arc::new(move || SettingsRead {
            settings: answer.clone(),
            fault: None,
        }));
    h.get_by_label("Retry").click();
    h.run();
    h.run();
    assert_eq!(live(&h), fixed);
    assert!(h.query_by_label_contains("could not be read").is_none());
    assert!(h.query_by_label("Retry").is_none());
    assert!(journal.lines().is_empty(), "reading is not writing");
}

#[test]
fn retrying_keeps_saying_it_while_the_file_cannot_be_read() {
    let (mut h, _journal) = open_with_unreadable_file();
    h.state_mut().set_settings_reader(Arc::new(|| SettingsRead {
        settings: Settings::default(),
        fault: Some(SettingsFault::Unreadable("used by another process".into())),
    }));
    h.get_by_label("Retry").click();
    h.run();
    h.run();
    h.get_by_label_contains("used by another process");
    h.get_by_label("Retry");
}

#[test]
fn a_change_made_on_the_page_is_saved_and_ends_the_warning() {
    let (mut h, journal) = open_with_unreadable_file();
    h.get_by_label("Light").click();
    h.run();
    settle(&mut h, "the choice is written", |_| {
        journal.lines().first().is_some_and(|l| l == "write Light")
    });
    settle(&mut h, "the warning is gone", |h| {
        h.query_by_label_contains("could not be read").is_none()
    });
}

/// With the real writer: the damaged file is never replaced by itself, and an explicit change
/// keeps it, byte for byte, next to the new one.
#[test]
fn a_damaged_file_survives_the_interface_until_the_user_saves() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let bytes = br#"{"refresh_ms": 500, "retention": {"system": "forever"}}"#;
    std::fs::write(&path, bytes).unwrap();
    let read = Settings::read_from(&path);
    let mut app = common::test_app(None);
    let target = path.clone();
    app.set_settings_writer(move |s: &Settings| s.save_to(&target));
    let source = path.clone();
    app.set_settings_reader(Arc::new(move || Settings::read_from(&source)));
    app.set_settings_fault(read.fault);
    app.tab = Tab::Settings;
    let mut h = common::settings_harness(app);
    h.run();

    h.state_mut().set_language(Some(Lang::En));
    for _ in 0..5 {
        h.run();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        std::fs::read(&path).unwrap(),
        bytes,
        "not touched by itself"
    );

    h.get_by_label("Light").click();
    h.run();
    settle(&mut h, "the choice is written", |_| {
        Settings::read_from(&path).settings.theme == ThemePref::Light
    });
    assert_eq!(
        std::fs::read(dir.path().join("settings.json.bad")).unwrap(),
        bytes,
        "the old file is kept"
    );
}

// The file was held by another program at the start and is free now: what is in it is the user's
// settings, not the defaults the interface started with.

/// The page started on the defaults, with the real writer and reader on a file that is fine now.
fn open_on_a_file_that_became_readable() -> (
    Harness<'static, App>,
    std::path::PathBuf,
    Vec<u8>,
    Settings,
    tempfile::TempDir,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let on_disk = Settings {
        refresh_ms: 2_345,
        retention: kernelpulse_core::retention::RetentionPolicy::preset(
            kernelpulse_core::retention::Preset::LongTerm,
        ),
        ..Settings::default()
    };
    on_disk.save_to(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let mut app = common::test_app(None);
    let (target, source) = (path.clone(), path.clone());
    app.set_settings_writer(move |s: &Settings| s.save_to(&target));
    app.set_settings_reader(Arc::new(move || Settings::read_from(&source)));
    app.set_settings_fault(Some(SettingsFault::Unreadable(
        "used by another process".into(),
    )));
    app.tab = Tab::Settings;
    let mut h = common::settings_harness(app);
    h.run();
    (h, path, bytes, on_disk, dir)
}

#[test]
fn applying_after_the_file_became_readable_does_not_overwrite_it() {
    let (mut h, path, bytes, on_disk, _dir) = open_on_a_file_that_became_readable();
    h.get_by_label("Light").click();
    h.run();
    settle(&mut h, "the file is adopted", |h| {
        h.state().settings_fault().is_none()
    });
    for _ in 0..5 {
        h.run();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        std::fs::read(&path).unwrap() == bytes,
        "the real file was overwritten"
    );
    let state = h.state();
    assert_eq!(*state.settings.read().unwrap(), on_disk);
    assert_eq!(state.settings_draft, on_disk);
    drop(h);
    assert!(std::fs::read(&path).unwrap() == bytes);
}

#[test]
fn the_user_is_told_that_the_change_was_not_applied() {
    let (mut h, _path, _bytes, _on_disk, _dir) = open_on_a_file_that_became_readable();
    h.get_by_label("Light").click();
    h.run();
    settle(&mut h, "the notice is shown", |h| {
        h.query_by_label_contains("was not applied").is_some()
    });
}

#[test]
fn a_change_made_on_the_way_goes_on_top_of_the_file_that_became_readable() {
    let (mut h, path, _bytes, on_disk, _dir) = open_on_a_file_that_became_readable();
    h.state_mut().set_language(Some(Lang::Fr));
    settle(&mut h, "the language is written", |_| {
        Settings::read_from(&path).settings.language == Some(Lang::Fr)
    });
    let written = Settings::read_from(&path);
    assert_eq!(written.fault, None);
    assert_eq!(
        written.settings.retention, on_disk.retention,
        "the file's settings are kept"
    );
    assert_eq!(written.settings.refresh_ms, 2_345);
    assert!(!path.with_file_name("settings.json.bad").exists());
}

/// The file looked held when the save was decided and is free when it is written: the writer
/// refuses (`SettingsFileReadable`), and "Retry" adopts the file instead of writing again.
#[test]
fn a_refused_save_is_resolved_by_retry_adopting_the_file() {
    use kernelpulse_core::config::SettingsFileReadable;
    use std::sync::Mutex;

    let on_disk = Settings {
        refresh_ms: 2_345,
        ..Settings::default()
    };
    let unreadable = || SettingsFault::Unreadable("used by another process".into());
    let file = Arc::new(Mutex::new(SettingsRead {
        settings: Settings::default(),
        fault: Some(unreadable()),
    }));
    let writes = Arc::new(AtomicUsize::new(0));
    let mut app = common::test_app(None);
    let counter = writes.clone();
    app.set_settings_writer(move |_: &Settings| {
        counter.fetch_add(1, Ordering::SeqCst);
        Err(anyhow::Error::new(SettingsFileReadable))
    });
    let source = file.clone();
    app.set_settings_reader(Arc::new(move || source.lock().unwrap().clone()));
    app.set_settings_fault(Some(unreadable()));
    app.tab = Tab::Settings;
    let mut h = common::settings_harness(app);
    h.run();

    h.get_by_label("Light").click();
    settle(&mut h, "the refusal is shown", |h| {
        writes.load(Ordering::SeqCst) == 1 && h.query_by_label_contains("Could not save").is_some()
    });

    // The file can be read for good now.
    *file.lock().unwrap() = SettingsRead {
        settings: on_disk.clone(),
        fault: None,
    };
    let retry = h
        .query_all_by_label("Retry")
        .next()
        .expect("a Retry button");
    retry.click();
    settle(&mut h, "the file is adopted", |h| {
        h.state().settings_fault().is_none()
    });
    assert_eq!(live(&h), on_disk);
    assert_eq!(
        writes.load(Ordering::SeqCst),
        1,
        "nothing was written again"
    );
}

/// While the window of a shorter retention is open, the file is not read at every frame.
#[test]
fn the_file_is_not_read_at_every_frame_while_a_confirmation_is_open() {
    let reads = Arc::new(AtomicUsize::new(0));
    let mut app = common::test_app(None);
    let counter = reads.clone();
    app.set_settings_reader(Arc::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
        SettingsRead {
            settings: Settings::default(),
            fault: Some(SettingsFault::Unreadable("used by another process".into())),
        }
    }));
    app.set_settings_fault(Some(SettingsFault::Unreadable("used".into())));
    app.tab = Tab::Settings;
    let mut h = common::settings_harness(app);
    h.run();
    h.get_by_label("Lightweight").click();
    h.run();
    h.get_by_label("Shorten");
    for _ in 0..30 {
        h.run();
    }
    assert!(
        reads.load(Ordering::SeqCst) <= 2,
        "{} reads",
        reads.load(Ordering::SeqCst)
    );
}

#[test]
fn the_triage_switch_is_greyed_out_and_explained_while_the_analysis_is_off() {
    let usual = "Learn what is usual for each program";
    let triage = "Lower alerts that stay within the usual range";
    let (mut h, runner) = open(UiMode::Advanced);
    assert!(is_on(&h.get_by_label(usual)) && is_on(&h.get_by_label(triage)));
    assert!(h.query_by_label_contains("Turn on \"Learn").is_none());
    perform(&mut h, &Do::Click(usual));
    h.run();
    assert!(!live(&h).insights.enabled);
    assert!(live(&h).insights.triage, "the triage choice is kept");
    h.get_by_label_contains("Turn on \"Learn");
    // Greyed out: a click does nothing.
    h.get_by_label(triage).click();
    h.run();
    assert!(live(&h).insights.triage);
    settle(&mut h, "the collector is told", |_| {
        runner.reloads.load(Ordering::SeqCst) >= 1
    });
    perform(&mut h, &Do::Click(usual));
    h.run();
    assert!(live(&h).insights.enabled);
    assert!(h.query_by_label_contains("Turn on \"Learn").is_none());
}

#[test]
fn simple_mode_offers_the_analysis_switch_only() {
    let (h, _) = open(UiMode::Simple);
    h.get_by_label("Learn what is usual for each program");
    assert!(
        h.query_by_label("Lower alerts that stay within the usual range")
            .is_none()
    );
    h.get_by_label_contains("nothing leaves your PC");
}

#[test]
fn the_switches_are_named_and_explained_in_french() {
    let mut settings = common::test_settings(None);
    settings.language = Some(Lang::Fr);
    let (h, _) = open_with(settings, common::WINDOW_SIZE);
    h.get_by_label("Apprendre ce qui est habituel pour chaque programme");
    h.get_by_label("Abaisser les alertes qui restent dans la plage habituelle");
    assert_eq!(
        h.query_all_by_label_contains("rien ne quitte votre PC")
            .count(),
        2
    );
}
