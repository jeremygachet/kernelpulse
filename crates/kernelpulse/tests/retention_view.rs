//! Retention settings screen: presets, per-tier durations, size estimate and manual purge.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use eframe::egui::Key;
use egui_kittest::kittest::{NodeT, Queryable};
use kernelpulse::i18n;
use kernelpulse::ui::{App, Tab};
use kernelpulse_core::ipc::{MaintenanceReport, MaintenanceRunner};
use kernelpulse_core::lang::Lang;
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

/// Runs frames until the collector was told `n` times (a worker thread does it).
fn wait_for_reloads(
    harness: &mut egui_kittest::Harness<'static, App>,
    runner: &MockRunner,
    n: usize,
) {
    for _ in 0..200 {
        harness.run();
        if runner.reloads.load(Ordering::SeqCst) >= n {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(runner.reloads.load(Ordering::SeqCst), n);
}

#[test]
fn selecting_preset_updates_fields() {
    let (app, _) = app_with_runner();
    let mut harness = common::settings_harness(app);
    harness.run();

    harness.get_by_label("Lightweight").click();
    harness.run();
    harness.get_by_label("Shorten").click();
    harness.run();
    assert_eq!(
        harness.state().settings.read().unwrap().retention,
        RetentionPolicy::preset(Preset::Light)
    );
    assert_eq!(harness.state().retention_ui.preset(), Preset::Light);

    harness.get_by_label("Long-term").click();
    harness.run();
    assert_eq!(
        harness.state().settings.read().unwrap().retention,
        RetentionPolicy::preset(Preset::LongTerm)
    );
    assert_eq!(harness.state().retention_ui.preset(), Preset::LongTerm);
}

#[test]
fn editing_a_field_switches_to_custom() {
    let (app, _) = app_with_runner();
    let mut harness = common::settings_harness(app);
    harness.run();
    assert_eq!(harness.state().retention_ui.preset(), Preset::Standard);

    // Nudge one value the way the keyboard does: focus the field, then arrow up.
    harness.get_by_label("Size ceiling (MB)").focus();
    harness.run();
    harness.key_press(Key::ArrowUp);
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();

    assert_ne!(
        harness.state().settings.read().unwrap().retention,
        RetentionPolicy::preset(Preset::Standard),
        "the field did not change"
    );
    assert_eq!(harness.state().retention_ui.preset(), Preset::Custom);
}

#[test]
fn estimate_label_updates() {
    let (app, _) = app_with_runner();
    let mut harness = common::settings_harness(app);
    harness.run();
    let estimate = |h: &egui_kittest::Harness<'_, App>| {
        h.get_by_label_contains("Estimated size")
            .accesskit_node()
            .value()
            .expect("estimate text")
    };

    harness.get_by_label("Lightweight").click();
    harness.run();
    harness.get_by_label("Shorten").click();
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
    let mut harness = common::settings_harness(app);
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
    let mut harness = common::settings_harness(app);
    harness.run();

    harness.get_by_label_contains("Purge now").click();
    harness.run();
    harness.get_by_label("Purge").click();
    harness.step();
    // The purge runs on a worker thread. Frame by frame: a spinner turns until it is over, and
    // `run` waits for a screen that does not move.
    for _ in 0..200 {
        harness.step();
        if runner.runs.load(Ordering::SeqCst) > 0 && !harness.state().retention_ui.purging() {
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
fn a_changed_setting_tells_the_collector_once() {
    let (app, runner) = app_with_runner();
    let mut harness = common::settings_harness(app);
    harness.run();
    assert_eq!(runner.reloads.load(Ordering::SeqCst), 0);

    harness.get_by_label("Long-term").click();
    wait_for_reloads(&mut harness, &runner, 1);
    harness.run();
    assert_eq!(runner.reloads.load(Ordering::SeqCst), 1);
}

// ---------------------------------------------------------------------------------------------
// Keeping less history deletes data: it is confirmed first

const SHRINK_WARNING: &str = "cannot be recovered";

fn live_retention(harness: &egui_kittest::Harness<'static, App>) -> RetentionPolicy {
    harness.state().settings.read().unwrap().retention.clone()
}

#[test]
fn shortening_asks_first_and_says_what_shrinks() {
    let (app, runner) = app_with_runner();
    let mut harness = common::settings_harness(app);
    harness.run();

    harness.get_by_label("Lightweight").click();
    harness.run();
    harness.get_by_label_contains(SHRINK_WARNING);
    harness.get_by_label("System measures - Raw samples: from 24 h to 6 h");
    harness.get_by_label("Size ceiling: from 300 MB to 100 MB");
    assert_eq!(live_retention(&harness), RetentionPolicy::default());
    assert_eq!(runner.reloads.load(Ordering::SeqCst), 0);

    harness.get_by_label("Shorten").click();
    harness.run();
    assert!(harness.query_by_label_contains(SHRINK_WARNING).is_none());
    assert_eq!(
        live_retention(&harness),
        RetentionPolicy::preset(Preset::Light)
    );
    wait_for_reloads(&mut harness, &runner, 1);
}

#[test]
fn cancelling_a_shorter_retention_changes_nothing_and_shows_the_old_values() {
    for escape in [false, true] {
        let (app, runner) = app_with_runner();
        let mut harness = common::settings_harness(app);
        harness.run();

        harness.get_by_label("Lightweight").click();
        harness.run();
        if escape {
            harness.key_press(Key::Escape);
        } else {
            harness.get_by_label("Cancel").click();
        }
        harness.run();

        assert!(harness.query_by_label_contains(SHRINK_WARNING).is_none());
        assert_eq!(live_retention(&harness), RetentionPolicy::default());
        assert_eq!(
            harness.state().settings_draft.retention,
            RetentionPolicy::default(),
            "the page still shows the refused values"
        );
        assert_eq!(harness.state().retention_ui.preset(), Preset::Standard);
        assert_eq!(runner.reloads.load(Ordering::SeqCst), 0);
    }
}

/// Cancel refuses the whole edit, not only the part of it that deletes history.
#[test]
fn cancelling_restore_the_defaults_keeps_the_write_delay() {
    let (app, runner) = app_with_runner();
    {
        let mut live = app.settings.write().unwrap();
        live.retention = RetentionPolicy::preset(Preset::LongTerm);
        live.flush_interval_secs = 900;
    }
    let before = app.settings.read().unwrap().clone();
    let mut harness = common::settings_harness(app);
    harness.run();
    harness
        .get_by_label("Restore the default values: History")
        .click();
    harness.run();
    harness.get_by_label("Cancel").click();
    harness.run();
    harness.run();
    assert_eq!(*harness.state().settings.read().unwrap(), before);
    assert_eq!(harness.state().settings_draft, before);
    assert_eq!(runner.reloads.load(Ordering::SeqCst), 0);
}

fn focused_label(harness: &egui_kittest::Harness<'static, App>) -> Option<String> {
    harness
        .get_all_by(|node| node.is_focused())
        .find_map(|node| node.accesskit_node().label())
}

#[test]
fn the_confirmation_keeps_the_keyboard_focus() {
    let (app, _) = app_with_runner();
    let mut harness = common::settings_harness(app);
    harness.run();
    harness.get_by_label("Events (days)").focus();
    harness.run();
    harness.get_by_label("Events (days)").type_text("5");
    harness.run();
    harness.key_press(Key::Tab);
    harness.run();
    harness.get_by_label_contains(SHRINK_WARNING);
    assert_eq!(focused_label(&harness).as_deref(), Some("Cancel"));
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..6 {
        harness.key_press(Key::Tab);
        harness.run();
        seen.extend(focused_label(&harness));
    }
    assert_eq!(
        seen.iter().map(String::as_str).collect::<Vec<_>>(),
        ["Cancel", "Shorten"],
        "Tab left the window"
    );
}

#[test]
fn the_confirmation_fits_a_small_window_with_large_text() {
    for lang in [Lang::En, Lang::Fr] {
        let text = |key| i18n::lookup(lang, key).expect("catalog key");
        let (app, _) = app_with_runner();
        {
            let mut live = app.settings.write().unwrap();
            live.language = Some(lang);
            live.text_scale = 1.5;
            live.retention = RetentionPolicy::preset(Preset::LongTerm);
        }
        let size = eframe::egui::vec2(900.0, 560.0);
        let mut harness = common::settings_harness(app);
        harness.set_size(size);
        harness.run();
        // Every value shrinks: the longest list.
        harness
            .get_by_label(text("retention.preset.light"))
            .click_accesskit();
        harness.run();
        harness.run();
        for key in [
            "retention.shrink.text",
            "retention.shrink.warning",
            "retention.shrink.ok",
            "retention.confirm.cancel",
        ] {
            let rect = harness.get_by_label(text(key)).rect();
            assert!(
                rect.min.y >= 0.0 && rect.max.y <= size.y && rect.max.x <= size.x,
                "{lang:?} {key}: {rect:?}"
            );
        }
    }
}

/// A real click lasts several frames: the window stays while the button is down.
#[test]
fn the_confirmation_takes_a_slow_click() {
    let (app, _) = app_with_runner();
    let mut harness = common::settings_harness(app);
    harness.run();
    harness.get_by_label("Lightweight").click();
    harness.run();
    let ok = harness.get_by_label("Shorten").rect().center();
    harness.hover_at(ok);
    harness.run();
    harness.drag_at(ok);
    // One frame: a button held for too long is not a click.
    harness.step();
    harness.get_by_label_contains(SHRINK_WARNING);
    harness.drop_at(ok);
    harness.run();
    assert!(harness.query_by_label_contains(SHRINK_WARNING).is_none());
    assert_eq!(
        live_retention(&harness),
        RetentionPolicy::preset(Preset::Light)
    );
}

#[test]
fn lowering_the_ceiling_or_one_duration_asks_first() {
    for (field, lower) in [("Size ceiling (MB)", "100"), ("Events (days)", "5")] {
        let (app, _) = app_with_runner();
        let mut harness = common::settings_harness(app);
        harness.run();
        harness.get_by_label(field).focus();
        harness.run();
        harness.get_by_label(field).type_text(lower);
        harness.run();
        assert!(
            harness.query_by_label_contains(SHRINK_WARNING).is_none(),
            "{field}: asked before the field was left"
        );
        harness.key_press(Key::Enter);
        harness.run();
        harness.get_by_label_contains(SHRINK_WARNING);
        assert_eq!(live_retention(&harness), RetentionPolicy::default());
    }
}

#[test]
fn keeping_more_history_does_not_ask() {
    let (app, _) = app_with_runner();
    let mut harness = common::settings_harness(app);
    harness.run();
    harness.get_by_label("Long-term").click();
    harness.run();
    assert!(harness.query_by_label_contains(SHRINK_WARNING).is_none());
    assert_eq!(
        live_retention(&harness),
        RetentionPolicy::preset(Preset::LongTerm)
    );
}

/// Going back to the defaults may shorten the history too.
#[test]
fn restoring_the_history_defaults_asks_when_it_shortens() {
    let (app, _) = app_with_runner();
    app.settings.write().unwrap().retention = RetentionPolicy::preset(Preset::LongTerm);
    let mut harness = common::settings_harness(app);
    harness.run();
    harness
        .get_by_label("Restore the default values: History")
        .click();
    harness.run();
    harness.get_by_label_contains(SHRINK_WARNING);
    harness.get_by_label("Shorten").click();
    harness.run();
    assert_eq!(live_retention(&harness), RetentionPolicy::default());
    assert_eq!(harness.state().retention_ui.preset(), Preset::Standard);
}
