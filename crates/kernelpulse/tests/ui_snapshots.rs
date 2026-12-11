//! Reference screenshots of every screen in both themes, per operating system
//! (`tests/snapshots/<os>/`). Re-record with `UPDATE_SNAPSHOTS=true cargo test --test ui_snapshots`.
//!
//! The Windows references are recorded by T26: until `snapshots/windows/` exists, these tests
//! are ignored on Windows.

mod common;

use eframe::egui::{Pos2, Rect};
use egui_kittest::SnapshotOptions;
use egui_kittest::kittest::Queryable;
use kernelpulse::ui::{App, Tab};
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::config::ThemePref;

fn app_for(theme: ThemePref) -> App {
    let mut app = common::test_app(Some(theme));
    // The AI tab reads the environment for the API key: freeze it.
    app.ai.force_key_present(false);
    app
}

fn inject_anomalies(app: &App) {
    let mut shared = app.collector.shared.lock().expect("shared state");
    let since = common::FIXTURE_TS - 600.0;
    for (pid, name, kind, severity, message) in [
        (
            961,
            "rustc",
            AnomalyKind::SustainedCpu,
            Severity::Critical,
            "250 % of one core for 10 min",
        ),
        (
            801,
            "firefox",
            AnomalyKind::MemoryHog,
            Severity::Warning,
            "1.4 GiB, 9 % of the memory",
        ),
        (
            1150,
            "old-worker",
            AnomalyKind::Zombie,
            Severity::Info,
            "finished, not collected by its parent",
        ),
    ] {
        shared.analyzer.active.push(Anomaly {
            pid,
            name: name.to_string(),
            kind,
            severity,
            message: message.to_string(),
            since,
        });
    }
}

fn check(name: &str, theme: ThemePref, tab: Tab, prepare: impl FnOnce(&mut App), mask: &[&str]) {
    let mut app = app_for(theme);
    app.tab = tab;
    prepare(&mut app);
    let mut harness = common::harness(app);
    harness.run();
    // Values that depend on the machine (time zone, temporary directory) are masked.
    for label in mask {
        let rect = harness.get_by_label_contains(label).rect();
        harness.mask(Rect::from_min_max(
            rect.min,
            Pos2::new(common::WINDOW_SIZE.x, rect.max.y),
        ));
    }
    let options = SnapshotOptions::new().output_path(common::snapshot_dir());
    harness.snapshot_options(name, &options);
}

macro_rules! screen {
    ($name:ident, $tab:expr, $prepare:expr, $mask:expr) => {
        mod $name {
            use super::*;

            #[test]
            #[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
            fn dark() {
                check(
                    concat!(stringify!($name), "_dark"),
                    ThemePref::Dark,
                    $tab,
                    $prepare,
                    $mask,
                );
            }

            #[test]
            #[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
            fn light() {
                check(
                    concat!(stringify!($name), "_light"),
                    ThemePref::Light,
                    $tab,
                    $prepare,
                    $mask,
                );
            }
        }
    };
}

screen!(processes, Tab::Processes, |_| {}, &[]);
screen!(
    processes_details,
    Tab::Processes,
    |app| app.selected = Some(801),
    &["Démarré"]
);
screen!(problems, Tab::Problems, |app| inject_anomalies(app), &[]);
screen!(history, Tab::History, |_| {}, &["Base :"]);
screen!(ai, Tab::Ai, |app| app.ai.target = Some(801), &[]);
screen!(settings, Tab::Settings, |_| {}, &[]);
