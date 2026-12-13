//! The pure state model of the guided tour (G1) and the remembered tutorial setting.
//! Everything runs on a fake step table: the real list only exists with G3.

use kernelpulse::ui::tour::model::{
    ScreenId, StepModes, TOUR_VERSION, Tour, TourStatus, TourStep, has_news,
};
use kernelpulse_core::config::{Offer, Settings, TutorialState, UiMode};

const fn step(id: &'static str, since_version: u32, modes: StepModes) -> TourStep {
    TourStep {
        id,
        since_version,
        screen: ScreenId::Processes,
        modes,
    }
}

const TABLE: [TourStep; 5] = [
    step("welcome", 1, StepModes::Both),
    step("simple_summary", 1, StepModes::Simple),
    step("table", 1, StepModes::Advanced),
    step("columns", 1, StepModes::Advanced),
    step("new_thing", 2, StepModes::Both),
];

fn ids(tour: &Tour) -> Vec<&'static str> {
    tour.steps().iter().map(|s| s.id).collect()
}

#[test]
fn next_back_walk_the_steps() {
    let mut tour = Tour::full(&TABLE, UiMode::Advanced);
    assert_eq!(ids(&tour), ["welcome", "table", "columns", "new_thing"]);
    assert_eq!(tour.index(), 0);
    assert_eq!(tour.current().unwrap().id, "welcome");
    tour.next();
    tour.next();
    assert_eq!(tour.current().unwrap().id, "columns");
    assert_eq!(tour.index(), 2);
    tour.back();
    assert_eq!(tour.current().unwrap().id, "table");
    tour.next();
    tour.next();
    assert!(tour.is_last());
    tour.next();
    assert_eq!(tour.index(), 3, "next on the last step stays there");
    assert_eq!(
        tour.status(),
        TourStatus::Active,
        "only finish ends the tour"
    );
}

#[test]
fn back_on_first_step_is_noop() {
    let mut tour = Tour::full(&TABLE, UiMode::Simple);
    assert!(tour.is_first());
    tour.back();
    assert_eq!(tour.index(), 0);
    assert_eq!(tour.status(), TourStatus::Active);
}

#[test]
fn skip_marks_declined_and_never_reoffers() {
    let mut state = TutorialState::default();
    assert!(state.should_offer());
    let mut tour = Tour::full(&TABLE, UiMode::Advanced);
    tour.skip(&mut state);
    assert_eq!(state.offer, Offer::Declined);
    assert_eq!(tour.status(), TourStatus::Skipped);
    assert!(!state.should_offer());
    assert!(!has_news(&state, &TABLE, UiMode::Advanced));
}

#[test]
fn finish_marks_done_and_records_version() {
    let mut state = TutorialState::default();
    let mut tour = Tour::full(&TABLE, UiMode::Advanced);
    tour.finish(&mut state);
    assert_eq!(state.offer, Offer::Done);
    assert_eq!(state.version_seen, TOUR_VERSION);
    assert_eq!(tour.status(), TourStatus::Finished);
    assert!(!state.should_offer());
}

#[test]
fn steps_differ_between_simple_and_advanced() {
    let simple = Tour::full(&TABLE, UiMode::Simple);
    let advanced = Tour::full(&TABLE, UiMode::Advanced);
    assert_eq!(ids(&simple), ["welcome", "simple_summary", "new_thing"]);
    assert_eq!(ids(&advanced), ["welcome", "table", "columns", "new_thing"]);
}

#[test]
fn version_bump_offers_only_new_steps() {
    let done = |version_seen| TutorialState {
        version_seen,
        offer: Offer::Done,
    };
    let tour = Tour::whats_new(&TABLE, UiMode::Advanced, 1);
    assert_eq!(ids(&tour), ["new_thing"]);
    // Nothing newer than what was seen: an empty tour.
    let none = Tour::whats_new(&TABLE, UiMode::Advanced, 2);
    assert!(none.is_empty());
    assert!(none.current().is_none());
    assert!(has_news(&done(1), &TABLE, UiMode::Advanced));
    assert!(!has_news(&done(2), &TABLE, UiMode::Advanced));
    // Someone who declined, or never answered, is not shown "what's new".
    let declined = TutorialState {
        version_seen: 1,
        offer: Offer::Declined,
    };
    assert!(!has_news(&declined, &TABLE, UiMode::Advanced));
    let pending = TutorialState {
        version_seen: 0,
        offer: Offer::Pending,
    };
    assert!(!has_news(&pending, &TABLE, UiMode::Advanced));
}

#[test]
fn skipping_whats_new_does_not_nag_again() {
    let mut state = TutorialState {
        version_seen: 1,
        offer: Offer::Done,
    };
    let mut tour = Tour::whats_new(&TABLE, UiMode::Advanced, state.version_seen);
    tour.skip(&mut state);
    assert_eq!(state.offer, Offer::Done, "a completed tour stays completed");
    assert_eq!(state.version_seen, TOUR_VERSION);
}

#[test]
fn old_settings_without_tutorial_key_load_as_pending() {
    let settings: Settings = serde_json::from_str(r#"{"refresh_ms": 1000}"#).unwrap();
    assert_eq!(settings.tutorial.offer, Offer::Pending);
    assert_eq!(settings.tutorial.version_seen, 0);
    assert!(settings.tutorial.should_offer());
    assert_eq!(Settings::default().tutorial, TutorialState::default());
}

#[test]
fn tutorial_state_roundtrips_json() {
    for offer in [Offer::Pending, Offer::Declined, Offer::Done] {
        let state = TutorialState {
            version_seen: 3,
            offer,
        };
        let json = serde_json::to_string(&state).unwrap();
        assert_eq!(serde_json::from_str::<TutorialState>(&json).unwrap(), state);
        let settings = Settings {
            tutorial: state,
            ..Settings::default()
        };
        let json = serde_json::to_string(&settings).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.tutorial, state);
    }
    let json = serde_json::to_string(&TutorialState {
        version_seen: 1,
        offer: Offer::Declined,
    })
    .unwrap();
    assert!(json.contains(r#""offer":"declined""#), "{json}");
}

#[test]
fn decline_is_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut settings = Settings::default();
    Tour::full(&TABLE, UiMode::Simple).skip(&mut settings.tutorial);
    settings.save_to(&path).unwrap();
    let reloaded = Settings::load_from(&path);
    assert_eq!(reloaded.tutorial.offer, Offer::Declined);
    assert!(!reloaded.tutorial.should_offer());
}

#[test]
fn tutorial_state_out_of_range_values_load_tolerantly() {
    let load = |json: &str| serde_json::from_str::<Settings>(json).unwrap().tutorial;
    let unknown = load(r#"{"tutorial": {"version_seen": 2, "offer": "maybe"}}"#);
    assert_eq!(unknown.offer, Offer::Pending, "unknown offer is Pending");
    assert_eq!(unknown.version_seen, 2, "the valid sibling is kept");
    assert_eq!(
        load(r#"{"tutorial": {"version_seen": -4}}"#).version_seen,
        0
    );
    assert_eq!(
        load(r#"{"tutorial": {"version_seen": "x"}}"#).version_seen,
        0
    );
    assert_eq!(
        load(r#"{"tutorial": {"version_seen": 99999999999}}"#).version_seen,
        u32::MAX
    );
    assert_eq!(load(r#"{"tutorial": {"offer": 7}}"#).offer, Offer::Pending);
    assert_eq!(load(r#"{"tutorial": {}}"#), TutorialState::default());
    // A value that is not even an object: the key is dropped by the lenient file loader.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, r#"{"refresh_ms": 500, "tutorial": "garbage"}"#).unwrap();
    let loaded = Settings::load_from(&path);
    assert_eq!(loaded.tutorial, TutorialState::default());
    assert_eq!(loaded.refresh_ms, 500);
}

#[test]
fn model_has_no_egui_dependency() {
    let source = include_str!("../src/ui/tour/model.rs");
    assert!(!source.to_lowercase().contains("egui"));
    assert!(!source.contains("eframe"));
}
