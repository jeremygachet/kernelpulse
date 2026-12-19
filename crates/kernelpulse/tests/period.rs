//! The displayed period, common to the simple mode, the Processes tab and the History tab (E10):
//! list, overview band (mouse and keyboard), source of the curves, retention, holes in the
//! recording, rows that wait in the collector's buffer, reading off the interface thread.

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Key, Pos2, Rect};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use kernelpulse::ui::period::{
    CurveQuery, Env, Load, MAX_POINTS, Period, SETTLE, Shown, Source, Window, band_labels,
    drawable, live_samples, overview_range, programs_kept_days, segments, source, window_text,
    with_holes,
};
use kernelpulse::ui::{App, Tab};
use kernelpulse_core::config::{Settings, UiMode};
use kernelpulse_core::history::SystemSample;
use kernelpulse_core::history::buffer::PendingRow;
use kernelpulse_core::history::curve::{CurvePoint, Sample};
use kernelpulse_core::history::store::Store;
use kernelpulse_core::ipc::{FlushReport, PendingInfo, PendingRows, WriteControl};
use kernelpulse_core::model::SystemStats;
use kernelpulse_core::retention::{Preset, RetentionPolicy, Tiers};

const NOW: f64 = common::FIXTURE_TS;
const HOUR: f64 = 3_600.0;
const DAY: f64 = 86_400.0;
const STANDARD: Tiers = Tiers {
    raw_hours: 24,
    minute_days: 30,
    hour_days: 365,
};

// ---------------------------------------------------------------------------------------------
// Fixtures

fn stats(ts: f64, cpu: f32) -> SystemStats {
    SystemStats {
        ts,
        cpu_total: cpu,
        mem_used: 1 << 30,
        mem_total: 16 << 30,
        ..SystemStats::default()
    }
}

/// A database with a system sample every 10 s over each of `parts` (ages in seconds).
fn database(parts: &[(f64, f64)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.sqlite3");
    let mut store = Store::open(&path).unwrap();
    for &(from, to) in parts {
        let mut age = from;
        while age > to {
            store.record_system(&stats(NOW - age, 10.0)).unwrap();
            age -= 10.0;
        }
    }
    (dir, path)
}

fn app(db: &Path, mode: UiMode, tab: Tab, change: impl FnOnce(&mut Settings)) -> App {
    let mut settings = common::test_settings(None);
    settings.ui_mode = Some(mode);
    change(&mut settings);
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), db.to_path_buf());
    app.tab = tab;
    app
}

fn advanced(db: &Path) -> App {
    app(db, UiMode::Advanced, Tab::Processes, |_| {})
}

fn env(app: &App, default: Period) -> Env {
    Env::new(app, default, NOW, 16 << 30)
}

fn window(app: &App, default: Period) -> Window {
    app.period.window(&env(app, default))
}

/// Samples in memory every 5 s over the last `secs` seconds.
fn fill_memory(app: &App, secs: f64) {
    let mut shared = app.collector.shared.lock().unwrap();
    shared.history.system.clear();
    for i in 0..=(secs / 5.0) as u32 {
        shared.history.system.push_back(SystemSample {
            ts: NOW - secs + f64::from(i) * 5.0,
            cpu: 70.0,
            mem_used: 1 << 30,
            gpu: None,
        });
    }
}

fn open_list(h: &mut Harness<'static, App>) {
    h.get_by_label("Displayed period").click();
    h.run();
}

fn band_rect(h: &Harness<'static, App>) -> Rect {
    h.get_by_label_contains("Displayed window:").rect()
}

fn at(rect: Rect, share: f32) -> Pos2 {
    egui::pos2(rect.min.x + rect.width() * share, rect.center().y)
}

fn drag(h: &mut Harness<'static, App>, from: Pos2, to: Pos2) {
    h.hover_at(from);
    h.run();
    h.drag_at(from);
    h.run();
    h.hover_at(from.lerp(to, 0.5));
    h.run();
    h.hover_at(to);
    h.run();
    h.drop_at(to);
    h.run();
}

/// Draws frames until `done` holds (the worker threads answer a moment after they start). One
/// frame at a time: an answer asks for another frame, which `run` takes for endless repainting.
fn settle(h: &mut Harness<'static, App>, done: impl Fn(&Harness<'static, App>) -> bool) {
    for _ in 0..300 {
        h.step();
        if done(h) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the interface did not reach the expected state");
}

fn has_label(h: &Harness<'static, App>, text: &str) -> bool {
    h.query_by_label_contains(text).is_some()
}

/// A collector whose buffer holds `rows`; it counts the requests.
struct Waiting {
    rows: Mutex<Vec<PendingRow>>,
    calls: AtomicUsize,
}

impl Waiting {
    fn new(rows: Vec<PendingRow>) -> Arc<Self> {
        Arc::new(Self {
            rows: Mutex::new(rows),
            calls: AtomicUsize::new(0),
        })
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl WriteControl for Waiting {
    fn pending(&self) -> anyhow::Result<PendingInfo> {
        Ok(PendingInfo::default())
    }

    fn flush_now(&self) -> anyhow::Result<FlushReport> {
        anyhow::bail!("not used")
    }

    fn pending_rows(&self, _since_ts: f64) -> anyhow::Result<PendingRows> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(PendingRows {
            rows: self.rows.lock().unwrap().clone(),
            ..PendingRows::default()
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Pure rules

#[test]
fn the_source_follows_the_age_of_the_window() {
    assert_eq!(source(300.0, 600.0, &STANDARD), Source::Memory);
    assert_eq!(source(300.0, 120.0, &STANDARD), Source::Raw);
    assert_eq!(source(DAY, 600.0, &STANDARD), Source::Raw);
    assert_eq!(source(3.0 * DAY, 600.0, &STANDARD), Source::Minute);
    assert_eq!(source(30.0 * DAY, 600.0, &STANDARD), Source::Minute);
    assert_eq!(source(31.0 * DAY, 600.0, &STANDARD), Source::Hour);
}

#[test]
fn the_overview_shows_more_than_the_window_and_always_contains_it() {
    let reach = 365.0 * DAY;
    // One hour now: the last day around it.
    assert_eq!(
        overview_range((NOW - HOUR, NOW), NOW, reach, None),
        (NOW - DAY, NOW)
    );
    // Nothing older than the first measure, but the whole window all the same.
    assert_eq!(
        overview_range((NOW - HOUR, NOW), NOW, reach, Some(NOW - 2.0 * HOUR)),
        (NOW - 2.0 * HOUR, NOW)
    );
    assert_eq!(
        overview_range((NOW - DAY, NOW), NOW, reach, Some(NOW - HOUR)),
        (NOW - DAY, NOW)
    );
    for age in [0.5, 1.0, 3.0, 20.0, 200.0] {
        for span in [60.0, HOUR, DAY, 30.0 * DAY] {
            let to = NOW - age * DAY;
            let (from, end) = overview_range((to - span, to), NOW, reach, None);
            assert!(from <= to - span && end >= to - 1e-3, "{age} d, {span} s");
            assert!(from >= NOW - reach - 1e-3 && end <= NOW + 1e-3);
        }
    }
}

#[test]
fn a_hole_in_a_curve_kept_in_memory_is_never_bridged() {
    // The GPU measured every 10 s, then not between 30 and 200 (no source for a while).
    let points = with_holes(
        &[
            [10.0, 5.0],
            [20.0, 6.0],
            [30.0, 7.0],
            [200.0, 8.0],
            [210.0, 9.0],
        ],
        10.0,
    );
    let parts: Vec<(f64, f64)> = segments(&points)
        .map(|part| (part[0][0], part[part.len() - 1][0]))
        .collect();
    assert_eq!(parts, [(10.0, 30.0), (200.0, 210.0)]);
    assert_eq!(segments(&with_holes(&[], 10.0)).count(), 0);
}

#[test]
fn a_hole_is_never_bridged() {
    let point = |ts: f64| CurvePoint {
        ts,
        first: ts - 5.0,
        last: ts + 5.0,
        values: [10.0, 0.0],
    };
    // Measures every 10 s, nothing between 30 and 200.
    let curve: Vec<CurvePoint> = [10.0, 20.0, 30.0, 200.0, 210.0].map(point).to_vec();
    let points = drawable(&curve, 0, 10.0);
    let parts: Vec<(f64, f64)> = segments(&points)
        .map(|part| (part[0][0], part[part.len() - 1][0]))
        .collect();
    assert_eq!(parts, [(10.0, 30.0), (200.0, 210.0)]);
    // The same instants at a slower pace are one series.
    assert_eq!(segments(&drawable(&curve, 0, 100.0)).count(), 1);
    // An hour alone is drawn over the hour it stands for.
    let hour = CurvePoint {
        ts: 1_800.0,
        first: 0.0,
        last: 3_600.0,
        values: [10.0, 0.0],
    };
    assert_eq!(drawable(&[hour], 0, 10.0), [[0.0, 10.0], [3_600.0, 10.0]]);
}

// ---------------------------------------------------------------------------------------------
// The choice

#[test]
fn each_view_has_its_default_until_the_user_chooses() {
    let mut app = advanced(&common::temp_db_path());
    assert_eq!(window(&app, Period::Hour).span(), HOUR);
    assert_eq!(window(&app, Period::FiveMinutes).span(), 300.0);
    app.period.choose(Period::ThreeDays);
    for default in [Period::Hour, Period::FiveMinutes] {
        assert_eq!(window(&app, default).range(), (NOW - 3.0 * DAY, NOW));
    }
}

#[test]
fn the_list_is_the_same_in_every_view() {
    let (_dir, db) = database(&[(2.0 * HOUR, 0.0)]);
    let mut h = common::harness(advanced(&db));
    h.run();
    open_list(&mut h);
    for label in [
        "5 min", "1 h", "3 h", "1 day", "3 days", "14 days", "30 days",
    ] {
        assert!(h.query_all_by_label(label).count() >= 1, "{label}");
    }
    h.get_by_label("3 h").click();
    h.run();
    assert_eq!(h.state().period.chosen(), Some(Period::ThreeHours));

    h.state_mut().tab = Tab::History;
    h.run();
    h.get_by_label("Displayed period");
    h.state_mut().set_ui_mode(UiMode::Simple);
    h.run();
    h.get_by_label("Displayed period");
    assert_eq!(
        h.state().simple.timeline_range(),
        Some((NOW - 3.0 * HOUR, NOW))
    );
}

#[test]
fn the_choice_is_remembered() {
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

    let db = common::temp_db_path();
    let mut storage = MemStorage::default();
    let mut first = advanced(&db);
    first.save_state(&mut storage);
    let mut second = advanced(&db);
    second.restore_state(&storage);
    assert_eq!(second.period.chosen(), None, "nothing chosen");

    first.period.choose(Period::FourteenDays);
    first.save_state(&mut storage);
    second.restore_state(&storage);
    assert_eq!(second.period.chosen(), Some(Period::FourteenDays));

    for text in storage.0.values_mut() {
        *text = "{not json".into();
    }
    second.restore_state(&storage);
    assert_eq!(second.period.chosen(), None, "damaged: the default again");
}

#[test]
fn a_period_longer_than_the_retention_is_greyed_with_its_reason() {
    let short = |s: &mut Settings| {
        s.retention.system = Tiers {
            raw_hours: 6,
            minute_days: 7,
            hour_days: 7,
        }
    };
    let mut app = app(
        &common::temp_db_path(),
        UiMode::Advanced,
        Tab::Processes,
        short,
    );
    // Chosen under a longer retention: the longest one still possible is shown.
    app.period.choose(Period::ThirtyDays);
    assert_eq!(window(&app, Period::Hour).span(), 3.0 * DAY);

    let mut h = common::harness(app);
    h.run();
    open_list(&mut h);
    let disabled = |h: &Harness<'static, App>, label: &str| {
        h.query_all_by_label(label)
            .any(|n| n.accesskit_node().is_disabled())
    };
    assert!(!disabled(&h, "3 days"));
    assert!(disabled(&h, "14 days") && disabled(&h, "30 days"));
    h.get_by_label_contains("Longer than the history kept (7 d");
    h.get_by_label("Open the settings").click();
    settle(&mut h, |h| h.state().tab == Tab::Settings);
}

#[test]
fn nothing_is_greyed_with_the_default_retention() {
    let mut h = common::harness(advanced(&common::temp_db_path()));
    h.run();
    open_list(&mut h);
    assert!(
        h.query_by_label_contains("Longer than the history")
            .is_none()
    );
}

// ---------------------------------------------------------------------------------------------
// The overview band

#[test]
fn the_window_is_dragged_and_resized_on_the_band() {
    let (_dir, db) = database(&[(DAY, 0.0)]);
    let mut app = advanced(&db);
    app.period.choose(Period::ThreeHours);
    let mut h = common::harness(app);
    h.run();
    // The band shows the last 24 h: 3 h are one eighth of it.
    let rect = band_rect(&h);
    let minute = 60.0 * 5.0;

    // Moved 12 h back.
    drag(&mut h, at(rect, 0.94), at(rect, 0.44));
    let moved = window(h.state(), Period::FiveMinutes);
    assert!(!moved.live);
    assert!((moved.span() - 3.0 * HOUR).abs() < 1.0, "{moved:?}");
    assert!((moved.to - (NOW - 12.0 * HOUR)).abs() < minute, "{moved:?}");

    // Its start dragged 6 h further back.
    let start = 1.0 - ((NOW - moved.from) / DAY) as f32;
    drag(&mut h, at(rect, start), at(rect, start - 0.25));
    let wider = window(h.state(), Period::FiveMinutes);
    assert!((wider.to - moved.to).abs() < 1.0, "the end does not move");
    assert!((wider.span() - 9.0 * HOUR).abs() < minute, "{wider:?}");
    h.get_by_label("Displayed period");

    // Back to now.
    h.get_by_label("Back to now").click();
    h.run();
    let back = window(h.state(), Period::FiveMinutes);
    assert!(back.live);
    assert_eq!(back.span(), 3.0 * HOUR);
}

#[test]
fn a_click_on_the_band_centres_the_window() {
    let (_dir, db) = database(&[(DAY, 0.0)]);
    let mut app = advanced(&db);
    app.period.choose(Period::ThreeHours);
    let mut h = common::harness(app);
    h.run();
    h.get_by_label_contains("Displayed window:").click();
    h.run();
    let w = window(h.state(), Period::FiveMinutes);
    let centre = (w.from + w.to) / 2.0;
    assert!((centre - (NOW - DAY / 2.0)).abs() < 300.0, "{w:?}");
    assert_eq!(h.state().period.chosen(), Some(Period::ThreeHours));
}

#[test]
fn the_band_works_with_the_keyboard() {
    let (_dir, db) = database(&[(DAY, 0.0)]);
    let mut h = common::harness(advanced(&db));
    h.run();
    h.get_by_label_contains("Displayed window:").focus();
    h.run();
    let press = |h: &mut Harness<'static, App>, key: Key| {
        h.key_press(key);
        h.run();
        window(h.state(), Period::FiveMinutes)
    };
    let close = |a: f64, b: f64| (a - b).abs() < 0.01;
    let w = press(&mut h, Key::PageUp);
    assert!(close(w.from, NOW - 600.0) && close(w.to, NOW - 300.0));
    let w = press(&mut h, Key::ArrowLeft);
    assert!(close(w.from, NOW - 675.0), "a quarter of the window: {w:?}");
    let w = press(&mut h, Key::ArrowUp);
    assert!(close(w.span(), 450.0) && close(w.to, NOW - 375.0));
    let w = press(&mut h, Key::ArrowDown);
    assert!(close(w.span(), 300.0));
    for _ in 0..8 {
        press(&mut h, Key::ArrowDown);
    }
    let w = window(h.state(), Period::FiveMinutes);
    assert!(close(w.span(), 60.0), "never under a minute: {w:?}");
    let w = press(&mut h, Key::End);
    assert!(w.live && close(w.to, NOW));

    // The band keeps the focus when the note about the averages appears before it.
    for _ in 0..12 {
        press(&mut h, Key::ArrowUp);
    }
    for _ in 0..12 {
        press(&mut h, Key::PageUp);
    }
    h.get_by_label("averages per minute");
    let before = window(h.state(), Period::FiveMinutes);
    let w = press(&mut h, Key::PageUp);
    assert!(close(w.to, before.from), "{before:?} then {w:?}");
}

// ---------------------------------------------------------------------------------------------
// The curves

#[test]
fn long_windows_read_the_recorded_history_with_a_bounded_number_of_points() {
    let (_dir, db) = database(&[(3.0 * HOUR, 0.0)]);
    let mut app = advanced(&db);
    fill_memory(&app, 100.0);
    app.period.choose(Period::ThreeHours);
    let env = env(&app, Period::FiveMinutes);
    let live = live_samples(&app.collector.shared.lock().unwrap().history);
    let ctx = egui::Context::default();
    let [cpu, memory] = app.period.system_curves(&ctx, &env, &live);
    for curve in [cpu, memory] {
        assert!(curve.len() <= MAX_POINTS && curve.len() > 400);
        assert!(curve[0][0] < NOW - 2.9 * HOUR);
        assert!(curve[curve.len() - 1][0] > NOW - 60.0);
    }
    assert!((memory[0][1] - 6.25).abs() < 1e-6, "% of the RAM");
}

#[test]
fn a_window_in_memory_reads_no_database() {
    let (_dir, db) = database(&[(HOUR, 0.0)]);
    let mut app = advanced(&db);
    fill_memory(&app, 600.0);
    let env = env(&app, Period::FiveMinutes);
    let live = live_samples(&app.collector.shared.lock().unwrap().history);
    let ctx = egui::Context::default();
    let [cpu, _] = app.period.system_curves(&ctx, &env, &live);
    // 70 % in memory, 10 % in the database.
    assert!(!cpu.is_empty());
    assert!(cpu.iter().all(|p| (p[1] - 70.0).abs() < 1e-3), "{cpu:?}");
}

#[test]
fn a_hole_in_the_recording_stays_a_hole_in_the_curves() {
    // Nothing recorded between 2 h and 1 h ago.
    let (_dir, db) = database(&[(3.0 * HOUR, 2.0 * HOUR), (HOUR, 0.0)]);
    let mut app = advanced(&db);
    app.period.choose(Period::ThreeHours);
    let env = env(&app, Period::Hour);
    let query = CurveQuery::new(&env, &app.period.window(&env), None, &[]);
    let store = Store::open_read_only(&db).unwrap();
    let [cpu, _] = query.system(Some(&store)).unwrap();
    let parts: Vec<&[[f64; 2]]> = segments(&cpu).collect();
    assert_eq!(parts.len(), 2);
    let hole = parts[1][0][0] - parts[0][parts[0].len() - 1][0];
    assert!((hole - HOUR).abs() < 60.0, "{hole}");
}

#[test]
fn waiting_rows_are_in_the_curves_of_the_processes_tab() {
    let (_dir, db) = database(&[(3.0 * HOUR, 300.0)]);
    let rows = (0..28)
        .map(|i| PendingRow::System(stats(NOW - 290.0 + f64::from(i) * 10.0, 50.0)))
        .collect();
    let control = Waiting::new(rows);
    let mut app = advanced(&db);
    app.retention_ui.write_control = control.clone();
    app.period.choose(Period::Hour);
    let mut h = common::harness(app);
    settle(&mut h, |h| h.state().period.waiting().is_some());
    h.run();
    let env = env(h.state(), Period::FiveMinutes);
    let live: Vec<Sample> = Vec::new();
    let ctx = egui::Context::default();
    let [cpu, _] = h.state_mut().period.system_curves(&ctx, &env, &live);
    let waiting = cpu.iter().filter(|p| (p[1] - 50.0).abs() < 1e-3).count();
    assert!(waiting >= 25, "{waiting} points from the waiting rows");
    assert_eq!(segments(cpu).count(), 1, "no hole before the waiting rows");
    assert_eq!(control.calls(), 1, "asked again at once");
}

#[test]
fn waiting_rows_are_asked_rarely_and_not_when_memory_covers_them() {
    let (_dir, db) = database(&[(HOUR, 0.0)]);
    let next_samples = |h: &mut Harness<'static, App>| {
        for _ in 0..5 {
            h.state()
                .collector
                .shared
                .lock()
                .unwrap()
                .snapshot
                .system
                .ts += 1.0;
            h.run();
        }
    };
    let control = Waiting::new(Vec::new());
    let mut app = advanced(&db);
    app.retention_ui.write_control = control.clone();
    let mut h = common::harness(app);
    settle(&mut h, |_| control.calls() >= 1);
    next_samples(&mut h);
    assert_eq!(control.calls(), 1, "at most every 30 s");

    // The samples in memory go back further than the write delay (5 min).
    let control = Waiting::new(Vec::new());
    let mut app = advanced(&db);
    app.retention_ui.write_control = control.clone();
    fill_memory(&app, 600.0);
    let mut h = common::harness(app);
    next_samples(&mut h);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(control.calls(), 0);
}

#[test]
fn the_interface_does_not_wait_for_the_history() {
    let mut app = app(
        &common::temp_db_path(),
        UiMode::Simple,
        Tab::Processes,
        |_| {},
    );
    app.period.read_inline = false;
    // A reading that lasts until the test lets it end.
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let env = env(&app, Period::Hour);
    let key = window(&app, Period::Hour).key("");
    let mut load = Load::default();
    load.start(&egui::Context::default(), &env, key.clone(), move |store| {
        let _ = wait.recv();
        Ok(store.is_none())
    });
    assert!(load.poll().is_none(), "the caller goes on");
    assert!(
        !load.is_due_at(
            Instant::now(),
            &window(&app, Period::Day).key("other"),
            Duration::ZERO,
            Duration::ZERO
        ),
        "one reading at a time"
    );
    release.send(()).unwrap();
    let answer = loop {
        if let Some(answer) = load.poll() {
            break answer;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(answer, Ok(true), "no database: nothing is created");
    let (now, zero) = (Instant::now(), Duration::ZERO);
    assert!(!load.is_due_at(now, &key, Duration::from_secs(60), zero));
    assert!(load.is_due_at(now, &key, zero, zero));

    // The same in the window: the answer comes in a later frame.
    let mut h = common::harness(app);
    settle(&mut h, |h| has_label(h, "No history yet"));
}

#[test]
fn the_simple_timeline_reads_its_zoom_in_detail() {
    let (_dir, db) = database(&[(DAY, 0.0)]);
    let mut app = app(&db, UiMode::Simple, Tab::Processes, |_| {});
    app.period.choose(Period::Day);
    let mut h = common::harness(app);
    h.run();
    h.state_mut().simple.timeline.zoom = Some((NOW - HOUR, NOW - HOUR / 2.0));
    h.run();
    assert!(h.state().simple.timeline.zoom.is_some());
    // Another period: the zoom and the selection of the former one are gone.
    h.state_mut().period.choose(Period::Hour);
    h.run();
    assert!(h.state().simple.timeline.zoom.is_none());
    assert_eq!(h.state().simple.timeline_range(), Some((NOW - HOUR, NOW)));
}

// ---------------------------------------------------------------------------------------------
// Daylight saving time

fn paris() -> TimeZone {
    TimeZone::get("Europe/Paris").expect("the time zone database")
}

fn utc(text: &str) -> f64 {
    text.parse::<Timestamp>().unwrap().as_second() as f64
}

#[test]
fn the_dates_of_a_window_follow_the_zone_of_each_instant() {
    // 2023-10-29 01:00 UTC: the clocks of Paris go back from 03:00 to 02:00. A window over the
    // change has one end in summer time and the other in winter time.
    let (from, to) = (utc("2023-10-28T12:00:00Z"), utc("2023-10-29T12:00:00Z"));
    let window = Window {
        from,
        to,
        live: false,
    };
    assert_eq!(window_text(&window, &paris()), "28/10 14:00 to 29/10 13:00");
    // Spring: 2024-03-31 01:00 UTC, from 02:00 to 03:00.
    let window = Window {
        from: utc("2024-03-30T12:00:00Z"),
        to: utc("2024-03-31T12:00:00Z"),
        live: false,
    };
    assert_eq!(window_text(&window, &paris()), "30/03 13:00 to 31/03 14:00");
}

#[test]
fn the_ends_of_the_band_follow_the_zone_of_each_instant() {
    let now = utc("2025-01-01T00:00:00Z");
    // Autumn, a band of two hours over the change: times of the day.
    let band = (utc("2023-10-29T00:15:00Z"), utc("2023-10-29T01:45:00Z"));
    assert_eq!(band_labels(band, now, &paris()), ["02:15", "02:45"]);
    // Spring.
    let band = (utc("2024-03-31T00:15:00Z"), utc("2024-03-31T01:45:00Z"));
    assert_eq!(band_labels(band, now, &paris()), ["01:15", "03:45"]);
    // A band of several days: dates, and the end is "now" when it reaches the present.
    let band = (utc("2023-10-20T00:00:00Z"), now);
    assert_eq!(band_labels(band, now, &paris()), ["20/10", "now"]);
}

#[test]
fn the_window_shown_across_a_change_is_in_the_zone_of_each_instant() {
    let (_dir, db) = database(&[(HOUR, 0.0)]);
    let mut app = advanced(&db);
    app.simple.zone = paris();
    // The clock of the fixture (2023-11-14) is in winter time: a fixed offset would show the
    // summer end of this window one hour late.
    let env = env(&app, Period::Hour);
    app.period.set_window(
        utc("2023-10-28T12:00:00Z"),
        utc("2023-10-29T12:00:00Z"),
        &env,
    );
    let mut h = common::harness(app);
    h.run();
    assert!(
        h.query_all_by_label_contains("28/10 14:00 to 29/10 13:00")
            .count()
            >= 1
    );
}

// ---------------------------------------------------------------------------------------------
// Reading while the window is dragged

/// A reading that has answered for `key`, so that the next one is for another window.
fn answered(app: &mut App, key: &kernelpulse::ui::period::LoadKey) -> Load<()> {
    app.period.read_inline = true;
    let env = env(app, Period::Hour);
    let mut load = Load::default();
    load.start(&egui::Context::default(), &env, key.clone(), |_| Ok(()));
    assert_eq!(load.poll(), Some(Ok(())));
    load
}

#[test]
fn a_window_that_keeps_changing_is_read_once_it_holds_still() {
    let (_dir, db) = database(&[(HOUR, 0.0)]);
    let mut app = advanced(&db);
    let key = |end: i64| (HOUR as i64 * 1000, Some(end), String::new());
    let mut load = answered(&mut app, &key(0));
    let (t0, never) = (Instant::now(), Duration::from_secs(3_600));
    let ms = |n: u64| t0 + Duration::from_millis(n);

    // The key of the last reading is not read again before `every`.
    assert!(!load.is_due_at(ms(0), &key(0), never, SETTLE));
    // Another one waits until it has not changed for `SETTLE`.
    assert!(!load.is_due_at(ms(0), &key(1), never, SETTLE));
    assert!(!load.is_due_at(ms(100), &key(1), never, SETTLE));
    // Changed again at 200 ms: the wait starts over.
    assert!(!load.is_due_at(ms(200), &key(2), never, SETTLE));
    assert!(!load.is_due_at(
        ms(200) + SETTLE - Duration::from_millis(1),
        &key(2),
        never,
        SETTLE
    ));
    assert!(load.is_due_at(ms(200) + SETTLE, &key(2), never, SETTLE));
}

#[test]
fn a_window_is_read_at_once_when_nothing_is_dragged_and_for_the_first_time() {
    let (_dir, db) = database(&[(HOUR, 0.0)]);
    let mut app = advanced(&db);
    let key = |end: i64| (HOUR as i64 * 1000, Some(end), String::new());
    let t0 = Instant::now();
    // Nothing was read yet: no wait, even with the delay of a drag.
    let mut load = Load::<()>::default();
    assert!(load.is_due_at(t0, &key(1), Duration::MAX, SETTLE));
    // A click, a key or the list change the window in one step: no delay.
    let mut load = answered(&mut app, &key(0));
    assert!(load.is_due_at(t0, &key(1), Duration::MAX, Duration::ZERO));
    // The refresh button reads again whatever the key.
    load.again();
    assert!(load.is_due_at(t0, &key(0), Duration::MAX, SETTLE));
}

#[test]
fn only_one_reading_runs_at_a_time_whatever_the_key() {
    let (_dir, db) = database(&[(HOUR, 0.0)]);
    let mut app = advanced(&db);
    app.period.read_inline = false;
    let env = env(&app, Period::Hour);
    let key = |end: i64| (HOUR as i64 * 1000, Some(end), String::new());
    let (release, wait) = std::sync::mpsc::channel::<()>();
    let mut load = Load::default();
    load.start(&egui::Context::default(), &env, key(0), move |_| {
        let _ = wait.recv();
        Ok(())
    });
    let later = Instant::now() + Duration::from_secs(60);
    for end in 0..4 {
        assert!(!load.is_due_at(later, &key(end), Duration::ZERO, Duration::ZERO));
    }
    release.send(()).unwrap();
}

#[test]
fn the_readings_wait_while_the_window_is_held_by_the_mouse() {
    let (_dir, db) = database(&[(DAY, 0.0)]);
    let mut app = advanced(&db);
    app.period.choose(Period::ThreeHours);
    let mut h = common::harness(app);
    h.run();
    assert_eq!(env(h.state(), Period::Hour).settle, Duration::ZERO);
    let rect = band_rect(&h);
    let (from, to) = (at(rect, 0.94), at(rect, 0.44));
    h.hover_at(from);
    h.run();
    h.drag_at(from);
    h.run();
    h.hover_at(from.lerp(to, 0.5));
    h.run();
    assert_eq!(
        env(h.state(), Period::Hour).settle,
        SETTLE,
        "while dragging"
    );
    h.hover_at(to);
    h.run();
    h.drop_at(to);
    h.run();
    assert_eq!(
        env(h.state(), Period::Hour).settle,
        Duration::ZERO,
        "dropped"
    );
}

#[test]
fn the_window_is_read_in_the_frame_where_the_mouse_is_let_go() {
    let (_dir, db) = database(&[(DAY, 0.0)]);
    let mut app = advanced(&db);
    app.period.read_inline = true;
    app.period.choose(Period::ThreeHours);
    let mut h = common::harness(app);
    h.run();
    let rect = band_rect(&h);
    let (from, to) = (at(rect, 0.94), at(rect, 0.44));
    h.hover_at(from);
    h.run();
    h.drag_at(from);
    h.run();
    h.hover_at(from.lerp(to, 0.5));
    h.run();
    h.hover_at(to);
    h.run();
    assert!(has_label(&h, "Reading the history"), "held back while held");
    // The very frame of the release: the window is not asked to hold still any more.
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
    assert!(
        !has_label(&h, "Reading the history"),
        "the read waited for the window to hold still"
    );
}

// ---------------------------------------------------------------------------------------------
// What is shown while a window is read, and when it cannot be

#[test]
fn a_reading_is_shown_only_for_the_window_it_answered() {
    let (_dir, db) = database(&[(HOUR, 0.0)]);
    let mut app = advanced(&db);
    app.period.read_inline = false;
    let env = env(&app, Period::Hour);
    let key = |span: i64, extra: &str| (span, None, extra.to_string());
    let mut load = Load::<()>::default();
    assert_eq!(load.shown(&key(1, "")), Shown::Reading, "nothing read yet");

    let (release, wait) = std::sync::mpsc::channel::<()>();
    load.start(&egui::Context::default(), &env, key(1, "a"), move |_| {
        let _ = wait.recv();
        Ok(())
    });
    assert_eq!(load.shown(&key(1, "a")), Shown::Reading, "under way");
    release.send(()).unwrap();
    while load.poll().is_none() {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(load.shown(&key(1, "a")), Shown::Fresh);
    // What else the answer depends on does not make it another window.
    assert_eq!(load.shown(&key(1, "b")), Shown::Fresh);
    // Another window: what was read is not for it.
    assert_eq!(load.shown(&key(2, "a")), Shown::Reading);
    assert_eq!(
        load.shown(&(1, Some(5), "a".to_string())),
        Shown::Reading,
        "the same length, another end"
    );

    // A reading that failed says why, for its window only.
    app.period.read_inline = true;
    let env = Env::new(&app, Period::Hour, NOW, 16 << 30);
    load.start(&egui::Context::default(), &env, key(3, ""), |_| {
        anyhow::bail!("disk full")
    });
    assert!(matches!(load.poll(), Some(Err(_))));
    assert!(matches!(load.shown(&key(3, "")), Shown::Failed(e) if e.contains("disk full")));
    assert_eq!(load.shown(&key(1, "")), Shown::Reading);
}

#[test]
fn the_curves_of_another_window_are_never_shown_under_the_new_one() {
    let (_dir, db) = database(&[(3.0 * DAY, 0.0)]);
    let mut app = advanced(&db);
    app.period.read_inline = false;
    app.period.choose(Period::Hour);
    let ctx = egui::Context::default();
    let live: Vec<Sample> = Vec::new();
    let first = loop {
        let env = env(&app, Period::Hour);
        let [cpu, _] = app.period.system_curves(&ctx, &env, &live);
        if !cpu.is_empty() {
            break cpu[0][0];
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(first > NOW - 2.0 * HOUR, "the last hour");

    // The next period is asked for: until it is read nothing is drawn, and the hour is not.
    app.period.choose(Period::ThreeDays);
    let env = env(&app, Period::Hour);
    let [cpu, memory] = app.period.system_curves(&ctx, &env, &live);
    for curve in [cpu, memory] {
        assert!(
            curve.first().is_none_or(|p| p[0] < NOW - 2.0 * DAY),
            "{:?}",
            curve.first()
        );
    }
}

/// A database file that cannot be opened.
fn corrupt_database() -> PathBuf {
    let path = common::temp_db_path();
    std::fs::write(&path, b"this is not a database, it is a sentence of more than a hundred bytes long, so that the file looks like a damaged one and not like a new one").unwrap();
    path
}

#[test]
fn a_database_that_cannot_be_read_is_not_a_missing_history() {
    for (mode, tab) in [
        (UiMode::Advanced, Tab::Processes),
        (UiMode::Simple, Tab::Processes),
    ] {
        let mut h = common::harness(app(&corrupt_database(), mode, tab, |_| {}));
        h.run();
        h.get_by_label_contains("Cannot read the history");
        assert!(
            h.query_by_label_contains("No history yet").is_none(),
            "{mode:?}: the collector is not the problem"
        );
        assert!(
            h.query_by_label_contains("start the collector").is_none(),
            "{mode:?}"
        );
    }
}

#[test]
fn a_window_that_is_being_read_says_so() {
    let (_dir, db) = database(&[(3.0 * DAY, 0.0)]);
    let mut app = advanced(&db);
    app.period.read_inline = false;
    app.period.choose(Period::Hour);
    let mut h = common::harness(app);
    settle(&mut h, |h| !has_label(h, "Reading the history"));
    h.state_mut().period.choose(Period::ThreeDays);
    h.step();
    h.get_by_label_contains("Reading the history");
    settle(&mut h, |h| !has_label(h, "Reading the history"));
}

// ---------------------------------------------------------------------------------------------
// Programs are kept less long than the machine

fn light(s: &mut Settings) {
    // The system is kept 30 days, the programs 14.
    s.retention = RetentionPolicy::preset(Preset::Light);
}

#[test]
fn the_days_the_programs_are_kept_are_known_only_for_a_window_that_goes_further_back() {
    let (_dir, db) = database(&[(HOUR, 0.0)]);
    let mut wide = app(&db, UiMode::Simple, Tab::Processes, light);
    wide.period.choose(Period::ThirtyDays);
    assert_eq!(
        window(&wide, Period::Hour).span(),
        30.0 * DAY,
        "30 days stay possible"
    );
    let at = env(&wide, Period::Hour);
    assert_eq!(programs_kept_days(&wide.period.window(&at), &at), Some(14));
    wide.period.choose(Period::ThreeDays);
    assert_eq!(programs_kept_days(&wide.period.window(&at), &at), None);
    // A few hours are one day, not zero.
    let mut few = app(&db, UiMode::Simple, Tab::Processes, |s| {
        s.retention.process = Tiers {
            raw_hours: 6,
            minute_days: 0,
            hour_days: 0,
        };
    });
    few.period.choose(Period::Day);
    let at = env(&few, Period::Hour);
    assert_eq!(programs_kept_days(&few.period.window(&at), &at), Some(1));
}

#[test]
fn a_blank_that_the_retention_causes_is_explained() {
    for (mode, tab) in [
        (UiMode::Simple, Tab::Processes),
        (UiMode::Advanced, Tab::History),
    ] {
        let (_dir, db) = database(&[(DAY, 0.0)]);
        let mut app = app(&db, mode, tab, light);
        app.period.choose(Period::ThirtyDays);
        let mut h = common::harness(app);
        settle(&mut h, |h| {
            has_label(h, "Programs are only kept for 14 days")
        });
        h.state_mut().period.choose(Period::Day);
        h.run();
        assert!(!has_label(&h, "Programs are only kept for"), "{mode:?}");
    }
    // The standard retention keeps the programs longer than any period.
    let (_dir, db) = database(&[(DAY, 0.0)]);
    let mut app = app(&db, UiMode::Simple, Tab::Processes, |_| {});
    app.period.choose(Period::ThirtyDays);
    let mut h = common::harness(app);
    h.run();
    assert!(!has_label(&h, "Programs are only kept for"));
}

#[test]
fn a_single_day_of_programs_is_not_called_days() {
    use kernelpulse_core::lang::Lang;
    for (lang, said, wrong) in [
        (
            Lang::En,
            "Programs are only kept for 1 day:",
            "kept for 1 days",
        ),
        (Lang::Fr, "conservés que 1 jour :", "1 jours"),
    ] {
        let (_dir, db) = database(&[(DAY, 0.0)]);
        let mut app = app(&db, UiMode::Simple, Tab::Processes, |s| {
            s.language = Some(lang);
            s.retention.process = Tiers {
                raw_hours: 6,
                minute_days: 0,
                hour_days: 0,
            };
        });
        app.period.choose(Period::Day);
        let mut h = common::harness(app);
        settle(&mut h, |h| has_label(h, said));
        assert!(!has_label(&h, wrong), "{lang:?}");
    }
}

#[test]
fn a_history_that_cannot_be_read_leaves_the_period_to_change() {
    // A directory where the database should be: the reading fails.
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    std::fs::create_dir(&db).unwrap();
    let mut h = common::harness(app(&db, UiMode::Advanced, Tab::History, light));
    settle(&mut h, |h| has_label(h, "Cannot open the history"));
    h.get_by_label("Displayed period").click();
    h.run();
    h.get_by_label("30 days").click();
    h.run();
    assert_eq!(
        h.state()
            .period
            .window(&env(h.state(), Period::Hour))
            .span(),
        30.0 * DAY,
        "the window can be changed to get out of the error"
    );
}

// ---------------------------------------------------------------------------------------------
// The texts of the interface

#[test]
fn the_texts_do_not_say_the_timeline_is_the_last_hour() {
    use kernelpulse::i18n::lookup;
    use kernelpulse_core::lang::Lang;
    for (lang, stale) in [
        (Lang::En, ["last hour", "whole hour"]),
        (Lang::Fr, ["dernière heure", "heure entière"]),
    ] {
        for key in ["help_simple.timeline.body", "tour.step.timeline.body"] {
            let text = lookup(lang, key).expect(key);
            for old in stale {
                assert!(!text.contains(old), "{lang:?} {key}: {text}");
            }
        }
    }
}

#[test]
fn the_hint_of_the_band_lists_every_key() {
    use kernelpulse::i18n::lookup;
    use kernelpulse_core::lang::Lang;
    for (lang, keys) in [
        (Lang::En, ["Page up", "Page down", "Home", "End"]),
        (
            Lang::Fr,
            ["Page précédente", "Page suivante", "Début", "Fin"],
        ),
    ] {
        let hint = lookup(lang, "period.overview_hint").expect("the hint");
        for key in keys {
            assert!(
                hint.contains(key),
                "{lang:?}: {key} is missing from: {hint}"
            );
        }
    }
}
