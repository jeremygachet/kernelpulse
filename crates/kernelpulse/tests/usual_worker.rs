//! The interface builds the usual ranges on a thread of its own, from the history opened for
//! reading, and hands them to the screens through the shared handle.

use std::path::Path;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use kernelpulse::ui::live::{
    USUAL_START_DELAY, build_usual, pause_after, spawn_baseline_worker, spawn_baseline_worker_after,
};
use kernelpulse_core::config::Settings;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::history::store::persist::ProcessRow;
use kernelpulse_core::insights::SharedBaseline;
use kernelpulse_core::retention::{Preset, RetentionPolicy};

const BASE: f64 = 1_700_000_000.0;

/// A history of `minutes` minutes of "tool", rolled up into minute rows.
fn history(dir: &Path, minutes: u32) -> std::path::PathBuf {
    let db = dir.join("history.sqlite3");
    let mut store = Store::open(&db).expect("store");
    for i in 0..minutes {
        let row = ProcessRow {
            pid: 10,
            name: "tool".into(),
            cpu: 1.0,
            mem: 100 << 20,
            read_bps: 0.0,
            write_bps: 0.0,
        };
        store
            .record_process_rows(BASE + f64::from(i) * 60.0, &[row])
            .expect("row");
    }
    let later = BASE + f64::from(minutes) * 60.0 + 3.0 * 3600.0;
    store
        .maintenance(later, &RetentionPolicy::preset(Preset::Light))
        .expect("roll-up");
    db
}

#[test]
fn the_ranges_come_from_the_history_opened_for_reading() {
    let dir = tempfile::tempdir().unwrap();
    let db = history(dir.path(), 300);
    let set = build_usual(&db).expect("a set");
    assert_eq!(set.get("tool").expect("tool").minutes, 300);
}

#[test]
fn a_missing_history_is_an_error_not_an_empty_set() {
    let dir = tempfile::tempdir().unwrap();
    assert!(build_usual(&dir.path().join("none.sqlite3")).is_err());
}

fn wait_for(shared: &SharedBaseline) -> bool {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if !shared.get().is_empty() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn the_worker_fills_the_shared_set_at_launch() {
    let dir = tempfile::tempdir().unwrap();
    let db = history(dir.path(), 300);
    let shared = SharedBaseline::default();
    let settings = Arc::new(RwLock::new(Settings::default()));
    spawn_baseline_worker_after(Duration::ZERO, db, settings, shared.clone());
    assert!(wait_for(&shared), "the set was never built");
    assert_eq!(shared.get().get("tool").unwrap().minutes, 300);
}

#[test]
fn the_worker_builds_nothing_while_the_analysis_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let db = history(dir.path(), 300);
    let shared = SharedBaseline::default();
    let mut settings = Settings::default();
    settings.insights.enabled = false;
    spawn_baseline_worker_after(
        Duration::ZERO,
        db,
        Arc::new(RwLock::new(settings)),
        shared.clone(),
    );
    std::thread::sleep(Duration::from_millis(1_500));
    assert!(shared.get().is_empty());
}

#[test]
fn the_worker_starts_building_when_the_analysis_is_switched_on() {
    let dir = tempfile::tempdir().unwrap();
    let db = history(dir.path(), 300);
    let shared = SharedBaseline::default();
    let mut settings = Settings::default();
    settings.insights.enabled = false;
    let settings = Arc::new(RwLock::new(settings));
    spawn_baseline_worker_after(Duration::ZERO, db, settings.clone(), shared.clone());
    std::thread::sleep(Duration::from_millis(500));
    assert!(shared.get().is_empty());
    settings.write().unwrap().insights.enabled = true;
    assert!(wait_for(&shared), "the worker did not notice the switch");
}

#[test]
fn the_worker_starts_about_twenty_seconds_after_the_launch() {
    // Not during the burst of the launch, when the window and the collector link come up.
    assert!(
        (15..=30).contains(&USUAL_START_DELAY.as_secs()),
        "{USUAL_START_DELAY:?}"
    );
    let dir = tempfile::tempdir().unwrap();
    let db = history(dir.path(), 300);
    let shared = SharedBaseline::default();
    let settings = Arc::new(RwLock::new(Settings::default()));
    spawn_baseline_worker_after(Duration::from_millis(1_200), db, settings, shared.clone());
    std::thread::sleep(Duration::from_millis(500));
    assert!(shared.get().is_empty(), "built before its start delay");
    assert!(wait_for(&shared), "the set was never built");
}

#[test]
fn the_pause_between_two_steps_is_at_least_four_times_the_work() {
    for work in [1, 5, 10, 25, 40] {
        let work = Duration::from_millis(work);
        assert!(
            pause_after(work) >= work * 4,
            "{work:?} of work, {:?} of pause",
            pause_after(work)
        );
    }
    // Even a step that did nothing leaves the core to others for a moment.
    assert!(pause_after(Duration::ZERO) > Duration::ZERO);
}
