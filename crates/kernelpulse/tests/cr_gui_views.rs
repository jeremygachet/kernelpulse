//! Regression tests for the code-review findings on the GUI views (CR04, CR34..CR41).

mod common;

use std::path::{Path, PathBuf};

use egui_kittest::kittest::Queryable;
use kernelpulse::ui::Tab;
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::history::store::Store;
use kernelpulse_core::model::now_ts;

fn sidecars(path: &Path) -> Vec<PathBuf> {
    ["", "-wal", "-shm"]
        .iter()
        .map(|s| {
            let mut name = path.to_path_buf().into_os_string();
            name.push(s);
            PathBuf::from(name)
        })
        .collect()
}

fn remove_db(path: &Path) {
    for p in sidecars(path) {
        let _ = std::fs::remove_file(p);
    }
}

// ---------------------------------------------------------------------------------------------
// CR04: the history tab reads the database read-only and does not cache a failed opening

#[test]
fn cr04_history_tab_does_not_create_the_database() {
    let db_path = common::temp_db_path();
    let mut app = common::test_app_with_db(db_path.clone());
    app.tab = Tab::History;
    let mut harness = common::harness(app);
    harness.run();

    let created: Vec<_> = sidecars(&db_path)
        .into_iter()
        .filter(|p| p.exists())
        .collect();
    remove_db(&db_path);
    assert!(
        created.is_empty(),
        "the interface created the history database itself: {created:?}"
    );
}

#[test]
fn cr04_history_tab_recovers_after_a_failed_opening() {
    // A directory where the database should be: the opening fails.
    let db_path = common::temp_db_path();
    std::fs::create_dir(&db_path).expect("directory in place of the database");

    let mut app = common::test_app_with_db(db_path.clone());
    app.tab = Tab::History;
    let mut harness = common::harness(app);
    harness.run();
    harness.get_by_label_contains("Cannot open the history");

    // The database appears (the collector created it): Refresh must retry the opening.
    std::fs::remove_dir(&db_path).expect("remove the directory");
    {
        let mut store = Store::open(&db_path).expect("database");
        store
            .record_anomalies(&[Anomaly {
                pid: 4242,
                name: "late-program".into(),
                kind: AnomalyKind::SustainedCpu,
                severity: Severity::Warning,
                message: "late anomaly message".into(),
                since: now_ts() - 30.0,
            }])
            .expect("write the anomaly");
    }
    harness.get_by_label_contains("Refresh").click();
    harness.run();
    let still_failing = harness
        .query_by_label_contains("Cannot open the history")
        .is_some();
    remove_db(&db_path);
    assert!(!still_failing, "a failed opening stayed cached");
}

// ---------------------------------------------------------------------------------------------
// CR34: Reset then Save keeps what the settings tab does not edit

#[test]
fn cr34_reset_then_save_keeps_ignore_rules_ui_mode_and_notice_flag() {
    use kernelpulse_core::config::{IgnoreBinding, IgnoreRule, UiMode};

    let mut app = common::test_app(None);
    app.tab = Tab::Settings;
    let rule = IgnoreRule {
        display_name: "my-program".into(),
        exe_path: "/usr/bin/my-program".into(),
        binding: IgnoreBinding::Publisher("Example Corp".into()),
        kind: None,
    };
    app.settings_draft.ignore = vec![rule.clone()];
    app.settings_draft.ui_mode = Some(UiMode::Advanced);
    app.settings_draft.not_antivirus_notice_seen = true;
    app.settings_draft.notifications = false;
    app.settings_draft.background_interval_ms = 12_345;
    app.settings_draft.refresh_ms = 4_000;
    // The live settings differ from the defaults, so that a save that did not happen shows.
    app.settings.write().unwrap().refresh_ms = 2_000;
    let mut harness = common::harness(app);
    harness.run();

    harness
        .get_by_label_contains("Default values")
        .scroll_to_me();
    harness.run();
    harness.get_by_label_contains("Default values").click();
    harness.run();
    harness.get_by_label_contains("Apply and save").click();
    harness.run();

    let app = harness.state();
    let live = app.settings.read().unwrap().clone();
    // What the tab edits is back to its default...
    assert_eq!(live.refresh_ms, 1000, "the edited fields were not reset");
    // ...what it does not edit is untouched.
    assert_eq!(live.ignore, vec![rule], "the ignore rules were wiped");
    assert_eq!(live.ui_mode, Some(UiMode::Advanced), "the mode was wiped");
    assert!(
        live.not_antivirus_notice_seen,
        "the first-launch notice would be shown again"
    );
    assert!(!live.notifications, "the notifications choice was wiped");
    assert_eq!(live.background_interval_ms, 12_345);
}
