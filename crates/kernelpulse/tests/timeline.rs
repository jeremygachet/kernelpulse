//! Interactive timeline: hover, click, drag, idle band and axis labels.
//!
//! The timeline is a widget (the simple mode and the history tab embed it), so these tests host
//! it directly in a harness instead of going through `common::test_app`; the window size, the
//! fonts and the theme are the ones of the other GUI tests (dark theme, English).

mod common;

use std::cell::Cell;
use std::rc::Rc;

use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use jiff::Timestamp;
use jiff::tz::{Offset, TimeZone};
use kernelpulse::ui::period::{CurveQuery, Source};
use kernelpulse::ui::timeline::{TimelineData, TimelineEnv, TimelineOutput, TimelineState};
use kernelpulse::ui::{self, timeline};
use kernelpulse_core::config::{Os, ThemePref};
use kernelpulse_core::diag::CapStatus;
use kernelpulse_core::diag::activity::idle_capability;
use kernelpulse_core::history::apps::AppUsage;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::history::store::persist::ProcessRow;
use kernelpulse_core::model::SystemStats;

/// 2023-11-14 22:13:20 UTC.
const T0: f64 = 1_700_000_000.0;
const HOUR: f64 = 3600.0;
const CHART_LABEL: &str = "Timeline (CPU, memory, disk; network not recorded yet)";

fn fixed(hours: i8) -> TimeZone {
    TimeZone::fixed(Offset::constant(hours))
}

struct Fixture {
    state: TimelineState,
    data: TimelineData,
    simple: bool,
    idle_status: CapStatus,
    last: TimelineOutput,
    queries: Rc<Cell<usize>>,
}

fn data(idle: Vec<(f64, f64)>) -> TimelineData {
    let curve = |scale: f64| -> Vec<[f64; 2]> {
        (0..=60)
            .map(|i| {
                let t = T0 + f64::from(i) * 60.0;
                [t, scale * (1.0 + (f64::from(i) / 6.0).sin()) / 2.0]
            })
            .collect()
    };
    TimelineData {
        range: (T0, T0 + HOUR),
        curves: [curve(100.0), curve(60.0), curve(5e6), Vec::new()],
        idle,
    }
}

fn firefox() -> AppUsage {
    AppUsage {
        name: "firefox".to_string(),
        avg_cpu: 41.0,
        max_cpu: 55.0,
        avg_mem: 1.0e9,
        samples: 3,
    }
}

fn fixture(simple: bool, idle: Vec<(f64, f64)>, idle_status: CapStatus) -> Fixture {
    Fixture {
        state: TimelineState::default(),
        data: data(idle),
        simple,
        idle_status,
        last: TimelineOutput::default(),
        queries: Rc::new(Cell::new(0)),
    }
}

fn harness(f: Fixture) -> Harness<'static, Fixture> {
    Harness::builder()
        .with_size(egui::vec2(900.0, 600.0))
        .with_theme(egui::Theme::Dark)
        .with_render_cursor(false)
        .with_context_setup(|ctx| ui::init_context(ctx, ThemePref::Dark, 1.0))
        .build_ui_state(
            |ui, f: &mut Fixture| {
                let queries = f.queries.clone();
                let top_app = move |_range: (f64, f64)| {
                    queries.set(queries.get() + 1);
                    Some(firefox())
                };
                let env = TimelineEnv {
                    simple: f.simple,
                    idle_status: f.idle_status,
                    zone: TimeZone::UTC,
                    now: T0 + HOUR,
                    top_app: &top_app,
                };
                f.last = timeline::show(ui, &mut f.state, &f.data, &env);
            },
            f,
        )
}

fn chart_rect(h: &Harness<'_, Fixture>) -> egui::Rect {
    h.get_by_label(CHART_LABEL).rect()
}

/// Instant under a horizontal position of the chart (fraction of its width).
fn ts_at(frac: f32) -> f64 {
    T0 + HOUR * f64::from(frac)
}

fn pos_at(rect: egui::Rect, frac: f32) -> egui::Pos2 {
    egui::pos2(rect.min.x + rect.width() * frac, rect.center().y)
}

/// One pixel of the chart, in seconds.
fn pixel_secs(rect: egui::Rect) -> f64 {
    HOUR / f64::from(rect.width())
}

#[test]
fn hover_tooltip_names_top_app() {
    let mut h = harness(fixture(false, Vec::new(), CapStatus::Unavailable));
    h.run();
    let rect = chart_rect(&h);
    h.hover_at(pos_at(rect, 0.5));
    h.run();
    h.get_by_label_contains("caused by firefox (41 %)");
}

#[test]
fn hover_query_is_not_repeated_while_the_pointer_rests() {
    let mut h = harness(fixture(false, Vec::new(), CapStatus::Unavailable));
    h.run();
    let rect = chart_rect(&h);
    h.hover_at(pos_at(rect, 0.5));
    h.run();
    h.run();
    assert_eq!(
        h.state().queries.get(),
        1,
        "one database query per position"
    );
    // Not hovering: no query at all.
    let mut h = harness(fixture(false, Vec::new(), CapStatus::Unavailable));
    h.run();
    assert_eq!(h.state().queries.get(), 0);
}

#[test]
fn click_selects_instant() {
    let mut h = harness(fixture(false, Vec::new(), CapStatus::Unavailable));
    h.run();
    let rect = chart_rect(&h);
    h.get_by_label(CHART_LABEL).click();
    h.run();
    let selected = h.state().state.selected.expect("an instant is selected");
    let expected = ts_at(0.5);
    assert!(
        (selected - expected).abs() <= pixel_secs(rect),
        "selected {selected}, expected {expected}"
    );
    assert!(h.state().state.selected_range.is_none());
}

#[test]
fn drag_selects_range() {
    let mut h = harness(fixture(false, Vec::new(), CapStatus::Unavailable));
    h.run();
    let rect = chart_rect(&h);
    let (a, b) = (pos_at(rect, 0.25), pos_at(rect, 0.75));
    h.hover_at(a);
    h.run();
    h.drag_at(a);
    h.run();
    h.hover_at(pos_at(rect, 0.5));
    h.run();
    h.hover_at(b);
    h.run();
    h.drop_at(b);
    h.run();

    let (from, to) = h.state().state.selected_range.expect("a range is selected");
    assert!((from - ts_at(0.25)).abs() <= 2.0 * pixel_secs(rect));
    assert!((to - ts_at(0.75)).abs() <= 2.0 * pixel_secs(rect));
    // Dragging also zooms on the range.
    assert_eq!(h.state().state.zoom, Some((from, to)));
    // A drag is not a click.
    assert!(h.state().state.selected.is_none());
}

#[test]
fn idle_unavailable_hides_band() {
    let idle = vec![(T0 + 600.0, T0 + 1200.0)];

    // Linux: the capability says why, and the band is not drawn.
    let linux = idle_capability(Os::Linux);
    assert_eq!(linux.status, CapStatus::Unavailable);
    let mut h = harness(fixture(true, idle.clone(), linux.status));
    h.run();
    assert!(!h.state().last.idle_band_drawn);

    // Windows: the same data draws the band.
    let windows = idle_capability(Os::Windows);
    let mut h = harness(fixture(true, idle, windows.status));
    h.run();
    assert!(h.state().last.idle_band_drawn);
}

#[test]
fn wall_clock_label_edge_cases_are_pinned() {
    // Before the epoch, fractional seconds floor, a zone ahead of UTC wraps past midnight, and a
    // timestamp no calendar can hold gives an empty label.
    assert_eq!(
        timeline::axis_label(true, -1.0, 0.0, &TimeZone::UTC, 300.0),
        "23:59"
    );
    assert_eq!(
        timeline::axis_label(true, T0 + 0.9, T0, &TimeZone::UTC, 10.0),
        "22:13:20"
    );
    assert_eq!(
        timeline::axis_label(true, T0, T0, &fixed(2), 300.0),
        "00:13"
    );
    assert_eq!(
        timeline::axis_label(true, 1e18, 0.0, &TimeZone::UTC, 300.0),
        ""
    );
}

#[test]
fn axis_uses_wall_clock_labels_in_simple_mode() {
    // Pure formatting: 22:13 UTC, and one hour later at UTC+1.
    assert_eq!(
        timeline::axis_label(true, T0, T0 + HOUR, &TimeZone::UTC, 300.0),
        "22:13"
    );
    assert_eq!(
        timeline::axis_label(true, T0, T0 + HOUR, &fixed(1), 300.0),
        "23:13"
    );
    assert_eq!(
        timeline::axis_label(true, T0 + 30.0, T0 + HOUR, &TimeZone::UTC, 10.0),
        "22:13:50"
    );
    assert_eq!(
        timeline::axis_label(false, T0 + HOUR - 300.0, T0 + HOUR, &TimeZone::UTC, 300.0),
        "-5 min"
    );
    assert_eq!(
        timeline::axis_label(false, T0 + HOUR - 30.0, T0 + HOUR, &TimeZone::UTC, 10.0),
        "-30 s"
    );

    // Rendered: clock times in simple mode, relative times in advanced mode.
    let mut h = harness(fixture(true, Vec::new(), CapStatus::Unavailable));
    h.run();
    assert!(h.query_all_by_label_contains(":").count() > 0);
    assert_eq!(h.query_all_by_label_contains(" min").count(), 0);

    let mut h = harness(fixture(false, Vec::new(), CapStatus::Unavailable));
    h.run();
    assert!(h.query_all_by_label_contains(" min").count() > 0);
    assert_eq!(h.query_all_by_label_contains(":").count(), 0);
}

#[test]
fn zoom_can_be_reset() {
    let mut f = fixture(false, Vec::new(), CapStatus::Unavailable);
    f.state.zoom = Some((T0 + 600.0, T0 + 1200.0));
    let mut h = harness(f);
    h.run();
    h.get_by_label_contains("Reset zoom").click();
    h.run();
    assert!(h.state().state.zoom.is_none());
}

#[test]
fn load_builds_cpu_memory_and_disk_curves() {
    let dir = tempfile::tempdir().expect("temp dir");
    let mut store = Store::open(&dir.path().join("history.sqlite3")).expect("store");
    let mem_total = 16u64 << 30;
    for i in 0..5 {
        let ts = T0 + f64::from(i) * 10.0;
        store
            .record_system(&SystemStats {
                ts,
                cpu_total: 50.0,
                mem_used: mem_total / 4,
                mem_total,
                ..Default::default()
            })
            .expect("record system");
        store
            .record_process_rows(
                ts,
                &[ProcessRow {
                    pid: 1,
                    name: "firefox".to_string(),
                    cpu: 10.0,
                    mem: 1 << 30,
                    read_bps: 1000.0,
                    write_bps: 500.0,
                }],
            )
            .expect("record process");
    }
    let query = CurveQuery {
        range: (T0 - 10.0, T0 + 100.0),
        source: Source::Raw,
        mem_total,
        system_every: 10.0,
        process_every: 10.0,
        pending: None,
        live: Vec::new(),
    };
    let d = TimelineData::load(&query, Some(&store)).expect("curves");
    assert_eq!(d.range, (T0 - 10.0, T0 + 100.0));
    assert!(!d.curves[0].is_empty());
    assert!(d.curves[0].iter().all(|p| (p[1] - 50.0).abs() < 1e-6));
    assert!(
        d.curves[1].iter().all(|p| (p[1] - 25.0).abs() < 1e-6),
        "memory in % of RAM"
    );
    assert!(d.curves[2].iter().all(|p| (p[1] - 1500.0).abs() < 1e-6));
    assert!(
        d.curves[3].is_empty(),
        "the network is not recorded in lot 1"
    );
    assert!(d.idle.is_empty(), "nor are the idle periods");
}

#[test]
fn tooltip_gives_no_value_inside_a_hole() {
    let mut f = fixture(false, Vec::new(), CapStatus::Unavailable);
    // Nothing recorded between 20 and 40 minutes; the pointer is over the memory panel.
    let hole = (T0 + 1200.0, T0 + 2400.0);
    for curve in &mut f.data.curves {
        curve.retain(|p| p[0] <= hole.0 || p[0] >= hole.1);
        let at = curve.partition_point(|p| p[0] <= hole.0);
        if at > 0 {
            curve.splice(at..at, [[hole.0, f64::NAN], [hole.1, f64::NAN]]);
        }
    }
    let mut h = harness(f);
    h.run();
    let rect = chart_rect(&h);
    h.hover_at(pos_at(rect, 0.2));
    h.run();
    assert!(
        h.query_by_label_contains("Disk: ").is_some()
            || h.query_by_label_contains("Memory: ").is_some()
    );
    h.hover_at(pos_at(rect, 0.5));
    h.run();
    h.get_by_label_contains("caused by firefox");
    assert!(h.query_by_label_contains("Disk: ").is_none());
    assert!(h.query_by_label_contains("Memory: ").is_none());
}

#[test]
fn long_views_have_dates_on_the_axis() {
    const DAY: f64 = 86_400.0;
    assert_eq!(
        timeline::axis_label(true, T0, T0, &TimeZone::UTC, DAY),
        "14/11"
    );
    assert_eq!(
        timeline::axis_label(true, T0, T0, &TimeZone::UTC, DAY / 2.0),
        "14/11 22:13"
    );
    let mut f = fixture(true, Vec::new(), CapStatus::Unavailable);
    f.data.range = (T0 - 30.0 * DAY, T0);
    let mut h = harness(f);
    h.run();
    let dates =
        h.query_all_by_label_contains("/11").count() + h.query_all_by_label_contains("/10").count();
    assert!((3..=8).contains(&dates), "{dates} dates");
}

// ---------------------------------------------------------------------------------------------
// Daylight saving time: every instant is shown in the zone as it was then.

fn paris() -> TimeZone {
    TimeZone::get("Europe/Paris").expect("the time zone database")
}

fn utc(text: &str) -> f64 {
    text.parse::<Timestamp>().unwrap().as_second() as f64
}

fn local(ts: f64, pattern: &str) -> String {
    kernelpulse::ui::local_time::format_in(ts, &paris(), pattern)
}

#[test]
fn labels_follow_the_zone_across_a_spring_change() {
    // 2024-03-31: at 01:00 UTC the clocks of Paris go from 02:00 to 03:00.
    let (before, after) = (utc("2024-03-31T00:30:00Z"), utc("2024-03-31T01:30:00Z"));
    let label = |ts| timeline::axis_label(true, ts, after, &paris(), 300.0);
    assert_eq!(label(before), "01:30");
    assert_eq!(label(after), "03:30");
}

#[test]
fn labels_follow_the_zone_across_an_autumn_change() {
    // 2024-10-27: at 01:00 UTC the clocks of Paris go from 03:00 back to 02:00.
    let (before, after) = (utc("2024-10-27T00:30:00Z"), utc("2024-10-27T01:30:00Z"));
    let label = |ts| timeline::axis_label(true, ts, after, &paris(), 300.0);
    assert_eq!(label(before), "02:30");
    assert_eq!(label(after), "02:30");
    // Two days earlier the summer offset applies, two days later the winter one.
    assert_eq!(label(before - 2.0 * 86_400.0), "02:30");
    assert_eq!(label(utc("2024-10-29T12:00:00Z")), "13:00");
    assert_eq!(label(utc("2024-10-25T12:00:00Z")), "14:00");
}

/// Every tick of `[from, to]` in Paris, formatted with `pattern`.
fn tick_times(from: &str, to: &str, pattern: &str) -> Vec<String> {
    let (from, to) = (utc(from), utc(to));
    let (ticks, _) = timeline::ticks(from, to, to, true, &paris());
    assert!(ticks.iter().all(|t| (from..=to).contains(t)));
    assert!(ticks.windows(2).all(|w| w[0] < w[1]), "{ticks:?}");
    ticks.into_iter().map(|t| local(t, pattern)).collect()
}

#[test]
fn ticks_of_a_long_window_are_on_local_midnights_across_both_changes() {
    for (from, to) in [
        ("2024-03-15T00:00:00Z", "2024-04-14T00:00:00Z"),
        ("2024-10-12T00:00:00Z", "2024-11-11T00:00:00Z"),
    ] {
        let ticks = tick_times(from, to, "%H:%M");
        assert!(ticks.len() >= 3, "{ticks:?}");
        assert!(ticks.iter().all(|t| t == "00:00"), "{ticks:?}");
    }
}

#[test]
fn ticks_of_a_short_window_are_on_round_local_times_across_both_changes() {
    for (from, to) in [
        ("2024-03-30T10:00:00Z", "2024-04-01T22:00:00Z"),
        ("2024-10-26T10:00:00Z", "2024-10-28T22:00:00Z"),
    ] {
        let ticks = tick_times(from, to, "%H:%M");
        assert!(ticks.len() >= 4, "{ticks:?}");
        assert!(
            ticks.iter().all(|t| t == "00:00" || t == "12:00"),
            "{ticks:?}"
        );
    }
}

#[test]
fn ticks_never_repeat_an_instant_in_the_hour_that_does_not_exist() {
    // 02:00 to 03:00 of 2024-03-31 does not exist in Paris: an hourly tick lands on 03:00 once.
    let (from, to) = (utc("2024-03-31T00:00:00Z"), utc("2024-03-31T03:00:00Z"));
    let (ticks, step) = timeline::ticks(from, to, to, true, &paris());
    assert_eq!(step, 3600.0);
    assert!(ticks.windows(2).all(|w| w[0] < w[1]), "{ticks:?}");
}
