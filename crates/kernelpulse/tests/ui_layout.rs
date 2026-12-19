//! Headless layout tests: each screen must be usable at 1440x900.

mod common;

use eframe::egui;
use egui_kittest::kittest::Queryable;
use kernelpulse::ui::{Tab, widgets};
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::history::store::Store;
use kernelpulse_core::model::now_ts;

#[test]
fn processes_tab_shows_table() {
    let mut harness = common::harness(common::test_app(None));
    harness.run();

    let header = harness.get_by_label_contains("CPU%");
    let row = harness.get_by_label("firefox");
    let window = common::WINDOW_SIZE.y;
    assert!(header.rect().max.y <= window, "table header is off screen");
    assert!(
        header.rect().min.y < window / 2.0,
        "table starts at y = {}, below the middle of the window",
        header.rect().min.y
    );
    assert!(
        harness.query_all_by_label_contains("--fixture").count() >= 10,
        "fewer than 10 process rows are visible"
    );
    assert!(row.rect().max.y <= window, "first rows are off screen");
}

#[test]
fn processes_tab_shows_details_panel_when_selected() {
    let mut app = common::test_app(None);
    app.selected = Some(801);
    let mut harness = common::harness(app);
    harness.run();

    harness.get_by_label("PID / PPID");
    // The table stays usable next to the details panel.
    harness.get_by_label_contains("CPU%");
}

#[test]
fn meters_panel_height_is_bounded() {
    let mut harness = common::harness(common::test_app(None));
    harness.run();

    let height = kernelpulse::ui::meters_panel_height(&harness.ctx)
        .expect("the meters panel was not laid out");
    assert!(
        height < 280.0,
        "meters panel is {height} px tall for 8 cores, expected less than 280 (the GPU gauge made the right column one row taller)"
    );
}

#[test]
fn history_axis_labels_are_minutes() {
    assert_eq!(widgets::fmt_minutes_axis(-30.0), "-30 min");
    assert_eq!(widgets::fmt_minutes_axis(-2.5), "-2.5 min");
    assert_eq!(widgets::fmt_minutes_axis(0.0), "0 min");
    assert_eq!(widgets::fmt_minutes_axis(-0.0), "0 min");
    assert_eq!(widgets::fmt_minutes_axis(-0.001), "0 min");
}

#[test]
fn history_tab_reads_injected_db() {
    let db_path = common::temp_db_path();
    {
        let mut store = Store::open(&db_path).expect("temporary database");
        store
            .record_anomalies(&[Anomaly {
                pid: 4242,
                name: "injected-program".into(),
                kind: AnomalyKind::SustainedCpu,
                severity: Severity::Warning,
                message: "injected anomaly message".into(),
                since: now_ts() - 30.0,
            }])
            .expect("write the known anomaly");
    }

    let mut app = common::test_app_with_db(db_path.clone());
    app.tab = Tab::History;
    let mut harness = common::harness(app);
    harness.run();

    // The header shows which database the tab reads: the injected one, not the real one.
    harness.get_by_label_contains(&db_path.display().to_string());
    harness.get_by_label_contains("Past anomalies").click();
    harness.run();
    harness.get_by_label("injected anomaly message");
    harness.get_by_label("injected-program");

    for suffix in ["", "-wal", "-shm"] {
        let mut name = db_path.clone().into_os_string();
        name.push(suffix);
        let _ = std::fs::remove_file(name);
    }
}

#[test]
fn processes_tab_survives_a_very_narrow_window() {
    // A viewport narrower than the 900 px hint (tiling window managers ignore it) used to make
    // `f32::clamp(80.0, avail * 0.30)` panic once `avail * 0.30 < 80.0`.
    for width in [250.0, 120.0, 1.0] {
        let mut harness = common::harness(common::test_app(None));
        harness.set_size(egui::vec2(width, 700.0));
        harness.run();
    }
}

/// The header with its GPU gauge keeps the table usable: 900 px wide, and with the largest text.
#[test]
fn meters_panel_leaves_the_table_usable_when_narrow_or_with_large_text() {
    for (width, scale) in [(900.0, 1.0), (1440.0, kernelpulse::ui::theme::SCALE_MAX)] {
        let app = common::test_app(None);
        app.settings.write().expect("settings lock").text_scale = scale;
        let mut harness = common::harness(app);
        harness.set_size(egui::vec2(width, 900.0));
        harness.run();
        let height = kernelpulse::ui::meters_panel_height(&harness.ctx).expect("laid out");
        assert!(
            height < 900.0 * 0.45,
            "{width} px, scale {scale}: the header takes {height} px"
        );
        assert!(
            harness.query_all_by_label_contains("--fixture").count() >= 5,
            "{width} px, scale {scale}: fewer than 5 rows are visible"
        );
        let header = harness.get_by_label_contains("CPU%");
        assert!(header.rect().max.y <= 900.0, "the table header is cut");
    }
}
