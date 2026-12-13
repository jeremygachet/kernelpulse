//! The guided tour as the user meets it (G3): the offer after the "not an antivirus" notice, the
//! steps of both modes in both languages, "Replay the guided tour", the anchors the real views
//! record, and the inertness of all of it.
//!
//! Reference screenshots of the offer card live in `tests/snapshots/<os>/` (re-record with
//! `UPDATE_SNAPSHOTS=true cargo test --test tour_flow`); the Windows ones are recorded by T26.

mod common;

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui::{Id, Key, LayerId, Order, accesskit::Role};
use egui_kittest::kittest::{By, Queryable};
use egui_kittest::{Harness, SnapshotOptions};
use kernelpulse::i18n;
use kernelpulse::ui::confirm::{ActionRequest, ActionRunner};
use kernelpulse::ui::tour::model::{TOUR_VERSION, Tour};
use kernelpulse::ui::tour::steps::{self, Anchor};
use kernelpulse::ui::{App, Tab};
use kernelpulse_core::actions::{
    ActionError, Plan, ProcTarget, ProtectedList, Scope, TreeReport, plan,
};
use kernelpulse_core::config::{Offer, Os, Settings, ThemePref, TutorialState, UiMode};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::ProcInfo;

/// Every snapshot builds its own wgpu device; rendering them one at a time keeps the Vulkan
/// loader stable (same reason as in `ui_snapshots.rs`).
static RENDER_LOCK: Mutex<()> = Mutex::new(());

fn menu_label() -> String {
    format!("{} Help", kernelpulse::ui::icons::QUESTION)
}

const OFFER_START_EN: &str = "Take the guided tour (2 min)";
const OFFER_LATER_EN: &str = "Later";
const OFFER_NEVER_EN: &str = "Don't offer again";
const NOTICE_BODY_EN: &str = "it does not detect, block or remove malware";

/// What a first launch looks like: the notice not seen, the tour not answered.
fn first_launch(lang: Lang, mode: UiMode) -> Settings {
    let mut settings = common::test_settings(Some(ThemePref::Dark));
    settings.language = Some(lang);
    settings.ui_mode = Some(mode);
    settings.not_antivirus_notice_seen = false;
    settings.tutorial = TutorialState::default();
    settings
}

/// The notice already seen, the tour not answered.
fn offer_pending(lang: Lang, mode: UiMode) -> Settings {
    let mut settings = first_launch(lang, mode);
    settings.not_antivirus_notice_seen = true;
    settings
}

fn app_with(settings: Settings) -> App {
    App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path())
}

fn frames(h: &mut Harness<'static, App>, n: usize) {
    for _ in 0..n {
        h.step();
    }
}

fn offer_visible(h: &Harness<'static, App>) -> bool {
    h.query_by_label_contains(OFFER_START_EN).is_some()
}

fn notice_visible(h: &Harness<'static, App>) -> bool {
    h.query_by_label_contains(NOTICE_BODY_EN).is_some()
}

fn press(h: &Harness<'static, App>, label: &str) {
    h.get_by_role_and_label(Role::Button, label).click();
}

fn tutorial(h: &Harness<'static, App>) -> TutorialState {
    h.state().settings.read().expect("settings").tutorial
}

fn simple_ids() -> Vec<&'static str> {
    Tour::full(steps::steps(), UiMode::Simple)
        .steps()
        .iter()
        .map(|s| s.id)
        .collect()
}

fn advanced_ids() -> Vec<&'static str> {
    Tour::full(steps::steps(), UiMode::Advanced)
        .steps()
        .iter()
        .map(|s| s.id)
        .collect()
}

// ---------------------------------------------------------------------------------------------
// First launch: notice, then offer
// ---------------------------------------------------------------------------------------------

#[test]
fn notice_then_offer_never_overlap() {
    let mut h = common::harness(app_with(first_launch(Lang::En, UiMode::Advanced)));
    for _ in 0..4 {
        h.step();
        assert!(notice_visible(&h), "the notice must come first");
        assert!(!offer_visible(&h), "the offer opened over the notice");
    }
    press(&h, "Got it");
    let mut offer_seen = false;
    for _ in 0..6 {
        h.step();
        assert!(
            !(notice_visible(&h) && offer_visible(&h)),
            "the notice and the offer are open together"
        );
        offer_seen |= offer_visible(&h);
    }
    assert!(offer_seen, "the offer never came after the notice");
    assert!(!notice_visible(&h));
    // The offer is a proposal: no tour runs until it is accepted.
    assert!(!h.state().tour.is_active());
}

#[test]
fn offer_shown_once() {
    // "Later" hides it for the rest of the session.
    let mut h = common::harness(app_with(offer_pending(Lang::En, UiMode::Advanced)));
    frames(&mut h, 4);
    assert!(offer_visible(&h));
    press(&h, OFFER_LATER_EN);
    frames(&mut h, 6);
    assert!(
        !offer_visible(&h),
        "the offer came back in the same session"
    );
    assert!(!h.state().tour.is_active());

    // Accepting it starts the tour; no offer is drawn under or over the card, and once the tour
    // is finished it is never offered again.
    let mut h = common::harness(app_with(offer_pending(Lang::En, UiMode::Advanced)));
    frames(&mut h, 4);
    press(&h, OFFER_START_EN);
    frames(&mut h, 4);
    assert!(h.state().tour.is_active());
    assert!(!offer_visible(&h), "the offer stayed open over the tour");
    for _ in 0..advanced_ids().len() - 1 {
        press(&h, "Next");
        frames(&mut h, 3);
    }
    press(&h, "Finish");
    frames(&mut h, 6);
    assert!(!h.state().tour.is_active());
    assert!(!offer_visible(&h));
    assert_eq!(tutorial(&h).offer, Offer::Done);
    assert_eq!(tutorial(&h).version_seen, TOUR_VERSION);
}

#[test]
fn declined_is_remembered_across_restart() {
    let mut h = common::harness(app_with(offer_pending(Lang::En, UiMode::Advanced)));
    frames(&mut h, 4);
    press(&h, OFFER_NEVER_EN);
    frames(&mut h, 4);
    assert!(!offer_visible(&h));
    assert_eq!(tutorial(&h).offer, Offer::Declined);

    // A new start with the settings the first one left behind.
    let remembered = h.state().settings.read().expect("settings").clone();
    let mut h = common::harness(app_with(remembered));
    frames(&mut h, 6);
    assert!(!offer_visible(&h), "a declined offer came back");
    assert!(!h.state().tour.is_active());
}

#[test]
fn skipping_the_offered_tour_declines_it_for_good() {
    let mut h = common::harness(app_with(offer_pending(Lang::En, UiMode::Advanced)));
    frames(&mut h, 4);
    press(&h, OFFER_START_EN);
    frames(&mut h, 4);
    press(&h, "Skip");
    frames(&mut h, 4);
    assert_eq!(tutorial(&h).offer, Offer::Declined);
    let remembered = h.state().settings.read().expect("settings").clone();
    let mut h = common::harness(app_with(remembered));
    frames(&mut h, 6);
    assert!(!offer_visible(&h));
}

#[test]
fn tour_offer_appears_for_existing_install_exactly_once() {
    // A settings file written before the tour existed has no `tutorial` key.
    let mut old: Settings = serde_json::from_str(
        r#"{"refresh_ms": 1000, "language": "en", "ui_mode": "advanced",
            "not_antivirus_notice_seen": true}"#,
    )
    .expect("old settings file");
    old.theme = ThemePref::Dark;
    assert_eq!(old.tutorial.offer, Offer::Pending);
    let mut h = common::harness(app_with(old));
    frames(&mut h, 5);
    assert!(offer_visible(&h), "an existing install is offered the tour");
    press(&h, OFFER_NEVER_EN);
    frames(&mut h, 4);
    let remembered = h.state().settings.read().expect("settings").clone();
    let mut h = common::harness(app_with(remembered));
    frames(&mut h, 6);
    assert!(!offer_visible(&h), "offered a second time");
}

#[test]
fn existing_snapshots_are_unchanged_by_the_tour_offer() {
    // The settings every test builds freeze the tutorial as done: no offer card in any of the
    // reference screenshots, whatever the mode.
    let frozen = common::test_settings(None).tutorial;
    assert_eq!(frozen.offer, Offer::Done);
    for mode in [UiMode::Simple, UiMode::Advanced] {
        let mut settings = common::test_settings(None);
        settings.ui_mode = Some(mode);
        let mut h = common::harness(app_with(settings));
        frames(&mut h, 6);
        assert!(!offer_visible(&h), "{mode:?}: an offer card is drawn");
        assert!(h.query_by_label(OFFER_LATER_EN).is_none());
    }
}

// ---------------------------------------------------------------------------------------------
// Replay from the Help menu
// ---------------------------------------------------------------------------------------------

#[test]
fn replay_from_help_menu() {
    // The tour was completed long ago: nothing is offered, the menu still replays it.
    let mut h = common::harness(app_with(common::test_settings(None)));
    frames(&mut h, 4);
    assert!(!h.state().tour.is_active());
    h.get_by_label(&menu_label()).click();
    frames(&mut h, 3);
    h.get_by_label_contains("Replay the guided tour").click();
    frames(&mut h, 5);
    assert!(
        h.state().tour.is_active(),
        "the menu entry did not start the tour"
    );
    let total = advanced_ids().len();
    h.get(
        By::new()
            .role(Role::Region)
            .label_contains(&format!("Guided tour, step 1 of {total}")),
    );
    // Replayable: finish it, then start it again.
    for _ in 0..total - 1 {
        press(&h, "Next");
        frames(&mut h, 3);
    }
    press(&h, "Finish");
    frames(&mut h, 4);
    assert!(!h.state().tour.is_active());
    h.get_by_label(&menu_label()).click();
    frames(&mut h, 3);
    h.get_by_label_contains("Replay the guided tour").click();
    frames(&mut h, 5);
    assert!(h.state().tour.is_active());
}

// ---------------------------------------------------------------------------------------------
// The step table and its texts
// ---------------------------------------------------------------------------------------------

#[test]
fn simple_and_advanced_steps_all_have_text_fr_en() {
    assert_eq!(advanced_ids().len(), 8, "the advanced tour has 8 steps");
    assert_eq!(simple_ids().len(), 6, "the simple tour has 6 steps");
    for step in steps::steps() {
        let entry = steps::entry_of(step).unwrap_or_else(|| panic!("{}: no entry", step.id));
        for lang in [Lang::En, Lang::Fr] {
            for key in [entry.title, entry.body] {
                let text = i18n::lookup(lang, key)
                    .unwrap_or_else(|| panic!("{}: key {key} has no {lang:?} text", step.id));
                assert!(!text.trim().is_empty(), "{key} is empty in {lang:?}");
            }
        }
    }
    for key in [
        "tour.offer.title",
        "tour.offer.body",
        "tour.offer.start",
        "tour.offer.later",
        "tour.offer.never",
    ] {
        for lang in [Lang::En, Lang::Fr] {
            assert!(
                i18n::lookup(lang, key).is_some(),
                "{key} missing in {lang:?}"
            );
        }
    }
    // French is not the English text.
    for step in steps::steps() {
        let entry = steps::entry_of(step).expect("entry");
        assert_ne!(
            i18n::lookup(Lang::En, entry.body),
            i18n::lookup(Lang::Fr, entry.body),
            "{}: body not translated",
            step.id
        );
    }
}

#[test]
fn tour_texts_are_short() {
    for lang in [Lang::En, Lang::Fr] {
        for step in steps::steps() {
            let entry = steps::entry_of(step).expect("entry");
            for key in [entry.title, entry.body] {
                let n = i18n::lookup(lang, key).expect("text").chars().count();
                assert!(n <= 240, "{key} ({lang:?}) has {n} characters");
            }
        }
        for key in ["tour.offer.title", "tour.offer.body"] {
            let n = i18n::lookup(lang, key).expect("text").chars().count();
            assert!(n <= 240, "{key} ({lang:?}) has {n} characters");
        }
    }
}

#[test]
fn tour_version_equals_highest_step_since_version() {
    let highest = steps::steps().iter().map(|s| s.since_version).max();
    assert_eq!(highest, Some(TOUR_VERSION));
}

#[test]
fn real_steps_differ_between_simple_and_advanced() {
    let simple: BTreeSet<_> = simple_ids().into_iter().collect();
    let advanced: BTreeSet<_> = advanced_ids().into_iter().collect();
    assert_ne!(simple, advanced);
    // What is only in one of them: the advanced tour talks about the table, the history, the AI
    // and the retention; the simple one about applications, the timeline and the alerts.
    for id in ["table", "history", "ai", "retention"] {
        assert!(advanced.contains(id) && !simple.contains(id), "{id}");
    }
    for id in ["apps", "timeline", "alerts"] {
        assert!(simple.contains(id) && !advanced.contains(id), "{id}");
    }
    // Both begin with the welcome step (language and mode).
    assert_eq!(simple_ids()[0], "welcome");
    assert_eq!(advanced_ids()[0], "welcome");
    // Step identifiers are unique.
    let all: BTreeSet<_> = steps::steps().iter().map(|s| s.id).collect();
    assert_eq!(all.len(), steps::steps().len());
}

#[test]
fn mode_switch_during_tour_swaps_steps() {
    let mut h = common::harness(app_with(common::test_settings(None)));
    frames(&mut h, 3);
    h.state_mut().start_guided_tour();
    frames(&mut h, 4);
    assert_eq!(
        h.state().tour.tour().map(Tour::len),
        Some(advanced_ids().len())
    );
    // The welcome step invites to pick the mode in the top bar: do it.
    h.get_by_label("Simple").click();
    frames(&mut h, 5);
    assert_eq!(h.state().ui_mode(), UiMode::Simple);
    let tour = h.state().tour.tour().expect("the tour goes on");
    let ids: Vec<_> = tour.steps().iter().map(|s| s.id).collect();
    assert_eq!(ids, simple_ids());
    assert_eq!(tour.index(), 0, "the tour restarts at its welcome step");
    h.get(
        By::new()
            .role(Role::Region)
            .label_contains(&format!("step 1 of {}", simple_ids().len())),
    );
    // And back.
    h.get_by_label("Advanced").click();
    frames(&mut h, 5);
    assert_eq!(
        h.state().tour.tour().map(Tour::len),
        Some(advanced_ids().len())
    );
}

// ---------------------------------------------------------------------------------------------
// Anchors
// ---------------------------------------------------------------------------------------------

/// The application, wrapped so that the test can look at what the overlay painted before the
/// frame ends (the paint lists are taken away at the end of a frame).
struct Probe {
    app: App,
    outline_drawn: bool,
}

impl eframe::App for Probe {
    fn ui(&mut self, ui: &mut eframe::egui::Ui, frame: &mut eframe::Frame) {
        eframe::App::ui(&mut self.app, ui, frame);
        // The overlay draws its outline only around an anchor that the views recorded and that
        // can be seen.
        let layer = LayerId::new(Order::Foreground, Id::unique("kernelpulse.tour.outline"));
        self.outline_drawn = ui
            .ctx()
            .graphics(|g| g.get(layer).is_some_and(|list| !list.is_empty()));
    }
}

fn probe_harness(app: App) -> Harness<'static, Probe> {
    let (pref, scale) = {
        let s = app.settings.read().expect("settings lock");
        (s.theme, s.text_scale)
    };
    Harness::builder()
        .with_size(common::WINDOW_SIZE)
        .with_render_cursor(false)
        .with_context_setup(move |ctx| kernelpulse::ui::init_context(ctx, pref, scale))
        .build_eframe(|_cc| Probe {
            app,
            outline_drawn: false,
        })
}

#[test]
fn every_step_has_an_anchor_or_a_declared_centered_fallback() {
    let mut anchors = BTreeSet::new();
    for step in steps::steps() {
        let entry = steps::entry_of(step).expect("entry");
        match entry.anchor {
            Anchor::At(id) => {
                assert!(!id.0.is_empty());
                assert!(anchors.insert(id.0), "anchor {} used twice", id.0);
            }
            Anchor::Centered => {}
        }
    }
    assert!(anchors.len() >= 8, "too few anchored steps: {anchors:?}");

    // The real views record the anchor of every anchored step (in the mode that shows it).
    for mode in [UiMode::Advanced, UiMode::Simple] {
        let table = Tour::full(steps::steps(), mode);
        for (i, step) in table.steps().iter().enumerate() {
            let entry = steps::entry_of(step).expect("entry");
            let mut settings = common::test_settings(None);
            settings.ui_mode = Some(mode);
            let mut app = app_with(settings);
            app.start_guided_tour();
            let mut h = probe_harness(app);
            for _ in 0..i {
                for _ in 0..3 {
                    h.step();
                }
                h.state_mut().app.tour.next();
            }
            for _ in 0..5 {
                h.step();
            }
            assert_eq!(h.state().app.tour.tour().map(Tour::index), Some(i));
            let drawn = h.state().outline_drawn;
            match entry.anchor {
                Anchor::At(id) => {
                    assert!(
                        drawn,
                        "{mode:?}/{}: anchor {} was not recorded",
                        step.id, id.0
                    )
                }
                Anchor::Centered => {
                    assert!(
                        !drawn,
                        "{mode:?}/{}: a centered step has an outline",
                        step.id
                    )
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Inertness
// ---------------------------------------------------------------------------------------------

struct CountingRunner(Arc<AtomicUsize>);

impl ActionRunner for CountingRunner {
    fn os(&self) -> Os {
        Os::Linux
    }

    fn plan(&self, scope: Scope, target: &ProcTarget, procs: &[ProcInfo]) -> Plan {
        plan(scope, target, procs, &ProtectedList::empty(), 4_000_000_000)
    }

    fn run(
        &self,
        _request: &ActionRequest,
        _procs: &[ProcInfo],
    ) -> Result<TreeReport, ActionError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(TreeReport {
            sent: vec![],
            failed: vec![],
        })
    }
}

#[test]
fn tour_never_calls_runner_or_ai() {
    for mode in [UiMode::Advanced, UiMode::Simple] {
        let runs = Arc::new(AtomicUsize::new(0));
        let builds = Arc::new(AtomicUsize::new(0));
        let mut app = app_with(offer_pending(Lang::En, mode));
        app.set_action_runner(Box::new(CountingRunner(runs.clone())));
        let counter = builds.clone();
        app.ai.set_provider_builder(Arc::new(move |_, _| {
            counter.fetch_add(1, Ordering::SeqCst);
            Err(anyhow::anyhow!("no provider in this test"))
        }));
        let mut h = common::harness(app);
        frames(&mut h, 4);
        // Through the offer, then every step to the end, the keyboard and the buttons alike.
        press(&h, OFFER_START_EN);
        frames(&mut h, 4);
        let total = h.state().tour.tour().map_or(0, Tour::len);
        assert!(total >= 6);
        for _ in 0..total - 1 {
            h.key_press(Key::ArrowRight);
            frames(&mut h, 4);
        }
        press(&h, "Finish");
        frames(&mut h, 4);
        assert!(!h.state().tour.is_active());
        assert!(
            h.state().pending.is_none(),
            "{mode:?}: a confirmation opened"
        );
        assert_eq!(runs.load(Ordering::SeqCst), 0, "{mode:?}: the executor ran");
        assert_eq!(
            builds.load(Ordering::SeqCst),
            0,
            "{mode:?}: a provider was built"
        );
        assert_eq!(
            h.state().tab,
            Tab::Processes,
            "{mode:?}: the tab was not restored"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Documentation: the manual checklist of the Windows release (T26)
// ---------------------------------------------------------------------------------------------

#[test]
fn build_checklist_lists_the_windows_tour_and_session_end_checks() {
    let docs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    for (file, needles) in [
        (
            "BUILD.md",
            [
                "guided tour is readable on a high-density display",
                "screen reader",
                "session end",
                "taskbar",
                "--secs 1800",
            ],
        ),
        (
            "BUILD.fr.md",
            [
                "visite guidée est lisible en haute densité",
                "lecteur d'écran",
                "fermeture de session",
                "barre des tâches",
                "--secs 1800",
            ],
        ),
    ] {
        let text = std::fs::read_to_string(docs.join(file)).expect(file);
        for needle in needles {
            assert!(text.contains(needle), "{file} does not mention `{needle}`");
        }
        assert!(
            !text.contains("bench --target collector --secs 600"),
            "{file}: the collector bench must run at least three flushes (--secs 1800)"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Screenshots of the offer card
// ---------------------------------------------------------------------------------------------

fn offer_shot(name: &str, theme: ThemePref, lang: Lang) {
    let _render = RENDER_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut settings = offer_pending(lang, UiMode::Advanced);
    settings.theme = theme;
    let mut h = common::harness(app_with(settings));
    frames(&mut h, 6);
    let options = SnapshotOptions::new().output_path(common::snapshot_dir());
    h.snapshot_options(name, &options);
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn offer_card_fr_light() {
    offer_shot("tour_offer_fr_light", ThemePref::Light, Lang::Fr);
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn offer_card_fr_dark() {
    offer_shot("tour_offer_fr_dark", ThemePref::Dark, Lang::Fr);
}

#[test]
fn offer_card_texts_follow_the_language() {
    let mut h = common::harness(app_with(offer_pending(Lang::Fr, UiMode::Advanced)));
    frames(&mut h, 5);
    h.get_by_role_and_label(Role::Button, "Faire la visite guidée (2 min)");
    h.get_by_role_and_label(Role::Button, "Plus tard");
    h.get_by_role_and_label(Role::Button, "Ne plus proposer");
}
