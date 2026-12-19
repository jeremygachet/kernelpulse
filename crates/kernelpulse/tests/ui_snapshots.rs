//! Reference screenshots of every screen in both themes and both languages, per operating system
//! (`tests/snapshots/<os>/`). Re-record with `UPDATE_SNAPSHOTS=true cargo test --test ui_snapshots`.
//!
//! The Windows references are recorded by T26: until `snapshots/windows/` exists, these tests
//! are ignored on Windows.

mod common;

use eframe::egui::{Pos2, Rect};
use egui_kittest::SnapshotOptions;
use egui_kittest::kittest::Queryable;
use kernelpulse::ui::{App, Tab};
use kernelpulse_ai::subject::AiSubject;
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::config::ThemePref;
use kernelpulse_core::lang::Lang;
use std::sync::Mutex;

/// Every snapshot builds its own wgpu device. Creating and using several Vulkan devices from
/// parallel test threads crashes the Vulkan loader intermittently (SIGSEGV in
/// `vkSetDebugUtilsObjectNameEXT`), so the rendering of the snapshots is serialised.
static RENDER_LOCK: Mutex<()> = Mutex::new(());

fn app_for(theme: ThemePref, lang: Lang) -> App {
    let mut settings = common::test_settings(Some(theme));
    settings.language = Some(lang);
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path());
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

/// Three episodes of one program and kind, a second kind, and an information alert (hidden).
fn inject_grouped_anomalies(app: &App) {
    let mut shared = app.collector.shared.lock().expect("shared state");
    for (i, (pid, kind, severity)) in [
        (9001, AnomalyKind::MemoryHog, Severity::Warning),
        (9002, AnomalyKind::MemoryHog, Severity::Critical),
        (9003, AnomalyKind::MemoryHog, Severity::Warning),
        (9001, AnomalyKind::SustainedCpu, Severity::Warning),
        (9004, AnomalyKind::Zombie, Severity::Info),
    ]
    .into_iter()
    .enumerate()
    {
        shared.analyzer.active.push(Anomaly {
            pid,
            name: "worker".to_string(),
            kind,
            severity,
            message: "synthetic anomaly".to_string(),
            since: common::FIXTURE_TS - 900.0 + 120.0 * i as f64,
        });
    }
}

fn check(
    name: &str,
    theme: ThemePref,
    lang: Lang,
    tab: Tab,
    prepare: impl FnOnce(&mut App),
    mask: &[&str],
) {
    let _render = RENDER_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut app = app_for(theme, lang);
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
    ($name:ident, $tab:expr, $prepare:expr, $mask_en:expr, $mask_fr:expr) => {
        mod $name {
            use super::*;

            #[test]
            #[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
            fn dark() {
                check(
                    concat!(stringify!($name), "_dark"),
                    ThemePref::Dark,
                    Lang::En,
                    $tab,
                    $prepare,
                    $mask_en,
                );
            }

            #[test]
            #[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
            fn light() {
                check(
                    concat!(stringify!($name), "_light"),
                    ThemePref::Light,
                    Lang::En,
                    $tab,
                    $prepare,
                    $mask_en,
                );
            }

            #[test]
            #[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
            fn fr_dark() {
                check(
                    concat!(stringify!($name), "_fr_dark"),
                    ThemePref::Dark,
                    Lang::Fr,
                    $tab,
                    $prepare,
                    $mask_fr,
                );
            }

            #[test]
            #[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
            fn fr_light() {
                check(
                    concat!(stringify!($name), "_fr_light"),
                    ThemePref::Light,
                    Lang::Fr,
                    $tab,
                    $prepare,
                    $mask_fr,
                );
            }
        }
    };
}

screen!(processes, Tab::Processes, |_| {}, &[], &[]);
screen!(
    processes_details,
    Tab::Processes,
    |app| app.selected = Some(801),
    &["Started"],
    &["Démarré"]
);
screen!(
    problems,
    Tab::Problems,
    |app| inject_anomalies(app),
    &[],
    &[]
);
screen!(
    problems_grouped,
    Tab::Problems,
    |app| inject_grouped_anomalies(app),
    &["First detected"],
    &["Première détection"]
);
screen!(history, Tab::History, |_| {}, &["Database:"], &["Base :"]);
screen!(
    ai,
    Tab::Ai,
    |app| app.ai.open(AiSubject::Process(801)),
    &[],
    &[]
);
screen!(settings, Tab::Settings, |_| {}, &[], &[]);
