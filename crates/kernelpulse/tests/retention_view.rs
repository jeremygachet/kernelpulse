//! Retention settings screen: presets, per-tier durations, size estimate and manual purge.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use eframe::egui::Key;
use egui_kittest::kittest::{NodeT, Queryable};
use kernelpulse::ui::{App, Tab};
use kernelpulse_core::ipc::{MaintenanceReport, MaintenanceRunner};
use kernelpulse_core::retention::{Preset, RetentionPolicy};

/// Maintenance runner that only counts its calls.
#[derive(Default)]
struct MockRunner {
    runs: AtomicUsize,
    reloads: AtomicUsize,
}

impl MaintenanceRunner for MockRunner {
    fn run_now(&self) -> anyhow::Result<MaintenanceReport> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        Ok(MaintenanceReport {
            purged_rows: 42,
            size_bytes: 1024,
        })
    }

    fn reload_settings(&self) -> anyhow::Result<()> {
        self.reloads.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

fn app_with_runner() -> (App, Arc<MockRunner>) {
    let mut app = common::test_app(None);
    let runner = Arc::new(MockRunner::default());
    app.maintenance = runner.clone();
    app.tab = Tab::Settings;
    (app, runner)
}

#[test]
fn selecting_preset_updates_fields() {
    let (app, _) = app_with_runner();
    let mut harness = common::harness(app);
    harness.run();

    harness.get_by_label("Lightweight").click();
    harness.run();
    assert_eq!(
        harness.state().settings_draft.retention,
        RetentionPolicy::preset(Preset::Light)
    );
    assert_eq!(harness.state().retention_ui.preset(), Preset::Light);

    harness.get_by_label("Long-term").click();
    harness.run();
    assert_eq!(
        harness.state().settings_draft.retention,
        RetentionPolicy::preset(Preset::LongTerm)
    );
    assert_eq!(harness.state().retention_ui.preset(), Preset::LongTerm);
}

#[test]
fn editing_a_field_switches_to_custom() {
    let (app, _) = app_with_runner();
    let mut harness = common::harness(app);
    harness.run();
    assert_eq!(harness.state().retention_ui.preset(), Preset::Standard);

    // Nudge one value the way the keyboard does: focus the field, then arrow up.
    harness.get_by_label("Size ceiling (MB)").focus();
    harness.run();
    harness.key_press(Key::ArrowUp);
    harness.run();

    assert_ne!(
        harness.state().settings_draft.retention,
        RetentionPolicy::preset(Preset::Standard),
        "the field did not change"
    );
    assert_eq!(harness.state().retention_ui.preset(), Preset::Custom);
}

#[test]
fn estimate_label_updates() {
    let (app, _) = app_with_runner();
    let mut harness = common::harness(app);
    harness.run();
    let estimate = |h: &egui_kittest::Harness<'_, App>| {
        h.get_by_label_contains("Estimated size")
            .accesskit_node()
            .value()
            .expect("estimate text")
    };

    harness.get_by_label("Lightweight").click();
    harness.run();
    let light = estimate(&harness);
    harness.get_by_label("Long-term").click();
    harness.run();
    let long = estimate(&harness);
    assert_ne!(light, long, "the estimate did not change with the preset");
}

#[test]
fn purge_asks_confirmation() {
    let (app, runner) = app_with_runner();
    let mut harness = common::harness(app);
    harness.run();

    harness.get_by_label_contains("Purge now").click();
    harness.run();
    harness.get_by_label_contains("cannot be undone");
    assert_eq!(runner.runs.load(Ordering::SeqCst), 0);

    harness.get_by_label("Cancel").click();
    harness.run();
    assert!(
        harness
            .query_by_label_contains("cannot be undone")
            .is_none(),
        "the confirmation stays after Cancel"
    );
    assert_eq!(runner.runs.load(Ordering::SeqCst), 0);
}

#[test]
fn purge_calls_runner_once_after_confirm() {
    let (app, runner) = app_with_runner();
    let mut harness = common::harness(app);
    common::wait_for_settings(&mut harness);

    harness.get_by_label_contains("Purge now").click();
    harness.run();
    harness.get_by_label("Purge").click();
    // The purge runs on a worker thread: give it time to start. `step`, not `run`: a spinner
    // turns meanwhile.
    for _ in 0..200 {
        harness.step();
        if runner.runs.load(Ordering::SeqCst) > 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    harness.step();

    assert_eq!(runner.runs.load(Ordering::SeqCst), 1);
    assert!(
        harness
            .query_by_label_contains("cannot be undone")
            .is_none(),
        "the confirmation stays after the purge"
    );
}

#[test]
fn saving_settings_calls_reload() {
    let (app, runner) = app_with_runner();
    let mut harness = common::harness(app);
    common::wait_for_settings(&mut harness);

    // The button is at the bottom of the scrolled tab.
    harness
        .get_by_label_contains("Apply and save")
        .scroll_to_me();
    harness.run();
    harness.get_by_label_contains("Apply and save").click();
    harness.run();

    assert_eq!(runner.reloads.load(Ordering::SeqCst), 1);
}
