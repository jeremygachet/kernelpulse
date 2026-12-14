//! The guided-tour overlay (G2): anchors, anchored cards, keyboard, focus, accessible names,
//! screen navigation and inertness. The real step list and its texts come with G3: everything
//! here runs on a fake step table and fake texts.
//!
//! Reference screenshots live in `tests/snapshots/<os>/` (re-record with
//! `UPDATE_SNAPSHOTS=true cargo test --test tour_overlay`); the Windows ones are recorded by T26.

mod common;

use std::borrow::Cow;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Key, Pos2, Rect, Vec2, accesskit::Role};
use egui_kittest::kittest::{By, NodeT, Queryable};
use egui_kittest::{Harness, SnapshotOptions};
use kernelpulse::ui::confirm::{ActionRequest, ActionRunner};
use kernelpulse::ui::tour::anchor;
use kernelpulse::ui::tour::model::{ScreenId, StepModes, Tour, TourStep};
use kernelpulse::ui::tour::{AnchorId, StepContent, TourUi, tour_anchor_rect};
use kernelpulse::ui::{self, App, Tab};
use kernelpulse_core::actions::{
    Action, ActionError, Plan, ProcTarget, ProtectedList, Scope, TreeReport, plan,
};
use kernelpulse_core::config::{Offer, Os, ThemePref, TutorialState, UiMode};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::ProcInfo;

/// Every snapshot builds its own wgpu device; rendering them one at a time keeps the Vulkan
/// loader stable (same reason as in `ui_snapshots.rs`).
static RENDER_LOCK: Mutex<()> = Mutex::new(());

const ANCHOR_A: AnchorId = AnchorId("test.a");
const ANCHOR_B: AnchorId = AnchorId("test.b");

const fn step(id: &'static str, screen: ScreenId) -> TourStep {
    TourStep {
        id,
        since_version: 1,
        screen,
        modes: StepModes::Both,
    }
}

const TABLE: [TourStep; 4] = [
    step("one", ScreenId::Processes),
    step("two", ScreenId::Problems),
    step("three", ScreenId::History),
    step("four", ScreenId::Settings),
];

fn content(step: &TourStep) -> StepContent {
    match step.id {
        "one" => StepContent::new("First stop", "The first thing to look at.").anchored(ANCHOR_A),
        "two" => {
            StepContent::new("Second stop", "Something unusual is listed here.").anchored(ANCHOR_B)
        }
        "three" => StepContent::new("Third stop", "The past is drawn here."),
        _ => StepContent::new("Last stop", "The options are kept here.").anchored(ANCHOR_A),
    }
}

/// French texts of about 240 characters, as the real content may have.
fn content_fr(step: &TourStep) -> StepContent {
    let _ = step;
    StepContent::new(
        "Le tableau des processus",
        "Chaque ligne est un programme en cours d'exécution. Cliquez sur un en-tête pour trier, tapez dans le champ de filtre pour chercher, et ouvrez Colonnes pour choisir ce qui est affiché. Rien n'est modifié sur votre ordinateur depuis cet écran.",
    )
    .anchored(ANCHOR_A)
}

fn app_in(lang: Lang, theme: ThemePref, mode: UiMode) -> App {
    let mut settings = common::test_settings(Some(theme));
    settings.language = Some(lang);
    settings.ui_mode = Some(mode);
    App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path())
}

fn tour_app() -> App {
    let mut app = app_in(Lang::En, ThemePref::Dark, UiMode::Advanced);
    app.start_tour(Tour::full(&TABLE, UiMode::Advanced), content);
    app
}

fn screen_rect() -> Rect {
    Rect::from_min_size(Pos2::ZERO, common::WINDOW_SIZE)
}

/// Runs `n` frames, registering `anchors` before each one (the views of G3 do it themselves).
fn frames(h: &mut Harness<'static, App>, n: usize, anchors: &[(AnchorId, Rect)]) {
    for _ in 0..n {
        for (id, rect) in anchors {
            anchor::register(&h.ctx, *id, *rect, h.ctx.content_rect());
        }
        h.step();
    }
}

fn card_rect(h: &Harness<'static, App>) -> Rect {
    h.get(By::new().role(Role::Region).label_contains("Guided tour"))
        .rect()
}

fn button<'a>(h: &'a Harness<'static, App>, label: &'a str) -> egui_kittest::Node<'a> {
    h.get_by_role_and_label(Role::Button, label)
}

fn tab_after(h: &Harness<'static, App>) -> Tab {
    h.state().tab
}

// ---------------------------------------------------------------------------------------------
// Inertness
// ---------------------------------------------------------------------------------------------

#[test]
fn inactive_tour_registers_no_anchors_and_requests_no_repaint() {
    let mut h = Harness::builder()
        .with_context_setup(|ctx| ui::init_context(ctx, ThemePref::Dark, 1.0))
        .build_ui_state(
            |ui, tour: &mut TourUi| {
                let ctx = ui.ctx().clone();
                let _ = tour.begin_frame(&ctx);
                tour_anchor_rect(
                    ui,
                    ANCHOR_A,
                    Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(50.0, 20.0)),
                );
                let _ = tour.show(&ctx, false);
            },
            TourUi::default(),
        );
    for _ in 0..3 {
        h.step();
    }
    assert!(!h.state().is_active());
    assert_eq!(anchor::registered_len(&h.ctx), 0, "an anchor was recorded");
    assert!(
        !h.ctx.has_requested_repaint(),
        "an inactive tour asked for a repaint"
    );
    assert_eq!(
        h.output().viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        std::time::Duration::MAX,
        "an inactive tour scheduled a repaint"
    );
    assert!(
        h.query(By::new().role(Role::Region)).is_none(),
        "an inactive tour drew a card"
    );
}

#[test]
fn inactive_app_has_no_tour_card_and_no_anchors() {
    let mut h = common::harness(app_in(Lang::En, ThemePref::Dark, UiMode::Advanced));
    h.run();
    assert!(!h.state().tour.is_active());
    assert_eq!(anchor::registered_len(&h.ctx), 0);
    assert!(h.query_by_label("Skip").is_none());
}

#[test]
fn overlay_adds_no_action_button() {
    let mut h = common::harness(tour_app());
    // Before the tour: the buttons of the plain interface.
    let mut plain = common::harness(app_in(Lang::En, ThemePref::Dark, UiMode::Advanced));
    plain.run();
    let labels = |h: &Harness<'static, App>| -> Vec<String> {
        let mut v: Vec<String> = h
            .query_all(By::new().role(Role::Button))
            .filter_map(|n| n.accesskit_node().label())
            .collect();
        v.sort();
        v
    };
    let before = labels(&plain);
    frames(&mut h, 4, &[]);
    let after = labels(&h);
    let added: Vec<&String> = after.iter().filter(|l| !before.contains(l)).collect();
    // On the first step "Previous" exists but is disabled; nothing but the three navigation
    // buttons is new.
    let expected = ["Next", "Previous", "Skip"];
    assert_eq!(
        added.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
        expected,
        "the card has other buttons than Previous / Next / Skip"
    );
    // The step that closes the tour offers "Finish" instead of "Next".
    for _ in 0..3 {
        h.state_mut().tour.next();
    }
    frames(&mut h, 4, &[]);
    assert!(h.query_by_role_and_label(Role::Button, "Finish").is_some());
    assert!(h.query_by_role_and_label(Role::Button, "Next").is_none());
}

// ---------------------------------------------------------------------------------------------
// Placement
// ---------------------------------------------------------------------------------------------

#[test]
fn card_is_anchored_next_to_target() {
    let mut h = common::harness(tour_app());
    let target = Rect::from_min_size(Pos2::new(300.0, 300.0), Vec2::new(200.0, 40.0));
    frames(&mut h, 5, &[(ANCHOR_A, target)]);
    let card = card_rect(&h);
    assert!(
        !card.intersects(target),
        "the card covers its target: {card:?} over {target:?}"
    );
    let gap = if card.min.y >= target.max.y {
        card.min.y - target.max.y
    } else if card.max.y <= target.min.y {
        target.min.y - card.max.y
    } else if card.min.x >= target.max.x {
        card.min.x - target.max.x
    } else {
        target.min.x - card.max.x
    };
    assert!(
        gap <= 40.0,
        "the card is {gap} points away from its target: {card:?} / {target:?}"
    );
    assert!(
        screen_rect().contains_rect(card),
        "the card left the window"
    );
}

#[test]
fn missing_anchor_falls_back_to_centered_card() {
    let mut h = common::harness(tour_app());
    // The step names an anchor, but nothing registered it (folded panel, other mode...).
    frames(&mut h, 5, &[]);
    let card = card_rect(&h);
    let center = screen_rect().center();
    assert!(
        (card.center() - center).length() < 4.0,
        "the card is not centred: {card:?}"
    );
    // A step without any anchor is centred too, and so is an anchor outside the window.
    h.state_mut().tour.next();
    let outside = Rect::from_min_size(Pos2::new(-500.0, -500.0), Vec2::new(10.0, 10.0));
    frames(&mut h, 5, &[(ANCHOR_B, outside)]);
    let card = card_rect(&h);
    assert!((card.center() - center).length() < 4.0);
    h.state_mut().tour.next();
    frames(&mut h, 5, &[]);
    let card = card_rect(&h);
    assert!((card.center() - center).length() < 4.0);
}

#[test]
fn card_stays_inside_the_viewport_on_small_window() {
    let mut h = common::harness(tour_app());
    h.set_size(Vec2::new(320.0, 240.0));
    let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 240.0));
    // A target in the bottom right corner, then one that fills the window.
    for target in [
        Rect::from_min_size(Pos2::new(250.0, 200.0), Vec2::new(60.0, 30.0)),
        screen.shrink(4.0),
    ] {
        for _ in 0..6 {
            anchor::register(&h.ctx, ANCHOR_A, target, screen);
            h.step();
        }
        let card = card_rect(&h);
        assert!(
            screen.expand(0.5).contains_rect(card),
            "the card left the window: {card:?} in {screen:?}"
        );
    }
}

#[test]
fn anchor_is_scrolled_into_view_when_possible() {
    const TARGET_ROW: usize = 80;
    let mut tour = TourUi::default();
    tour.start(Tour::full(&TABLE, UiMode::Advanced), content);
    let target_top = Arc::new(Mutex::new(None::<Rect>));
    let seen = target_top.clone();
    let mut h = Harness::builder()
        .with_size(Vec2::new(600.0, 300.0))
        .with_context_setup(|ctx| ui::init_context(ctx, ThemePref::Dark, 1.0))
        .build_ui_state(
            move |ui, tour: &mut TourUi| {
                let ctx = ui.ctx().clone();
                let _ = tour.begin_frame(&ctx);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for i in 0..200 {
                        let response = ui.label(format!("row {i}"));
                        if i == TARGET_ROW {
                            *seen.lock().expect("rect") = Some(response.rect);
                            tour_anchor_rect(ui, ANCHOR_A, response.rect);
                        }
                    }
                });
                let _ = tour.show(&ctx, false);
            },
            tour,
        );
    for _ in 0..8 {
        h.step();
    }
    let rect = target_top.lock().expect("rect").expect("target laid out");
    let visible = h.ctx.content_rect();
    assert!(
        visible.contains_rect(rect),
        "the anchor was not scrolled into view: {rect:?} outside {visible:?}"
    );
}

#[test]
fn french_text_fits_without_clipping() {
    // English texts of 240 characters, +30 % in French, on a narrow window.
    fn long(step: &TourStep) -> StepContent {
        let _ = step;
        StepContent::new(
            Cow::Borrowed(
                "Fermer un processus en toute sécurité, avec une confirmation avant tout",
            ),
            Cow::Borrowed(
                "Chaque action demande votre confirmation avant d'être envoyée au système, et les processus protégés exigent que vous saisissiez leur nom en toutes lettres. Rien n'est fermé par la visite elle-même ; cette étape explique seulement où se trouve le bouton et comment lire l'avertissement affiché.",
            ),
        )
        .anchored(ANCHOR_A)
    }
    for size in [Vec2::new(1440.0, 900.0), Vec2::new(420.0, 520.0)] {
        let mut app = app_in(Lang::Fr, ThemePref::Dark, UiMode::Advanced);
        app.start_tour(Tour::full(&TABLE, UiMode::Advanced), long);
        let mut h = common::harness(app);
        h.set_size(size);
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        let target = Rect::from_min_size(Pos2::new(60.0, 60.0), Vec2::new(150.0, 30.0));
        for _ in 0..6 {
            anchor::register(&h.ctx, ANCHOR_A, target, screen);
            h.step();
        }
        let card = h
            .get(By::new().role(Role::Region).label_contains("Visite guidée"))
            .rect();
        assert!(
            screen.expand(0.5).contains_rect(card),
            "card outside: {card:?}"
        );
        for label in ["Précédent", "Suivant", "Passer"] {
            let r = h.get_by_role_and_label(Role::Button, label).rect();
            assert!(
                card.expand(0.5).contains_rect(r),
                "{label} is clipped: {r:?} not inside {card:?}"
            );
        }
        let body = h.get_by_label_contains("Chaque action demande").rect();
        assert!(
            card.expand(0.5).contains_rect(body),
            "the text is clipped: {body:?} not inside {card:?}"
        );
        assert!(
            body.height() > 40.0,
            "the text was not wrapped (height {})",
            body.height()
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Keyboard and focus
// ---------------------------------------------------------------------------------------------

fn index(h: &Harness<'static, App>) -> usize {
    h.state().tour.tour().expect("tour running").index()
}

#[test]
fn keyboard_next_back_escape() {
    let app = tour_app();
    // The tour offer not answered yet, as on a first launch (the tests freeze it as done).
    app.settings.write().expect("settings").tutorial = TutorialState::default();
    let mut h = common::harness(app);
    frames(&mut h, 4, &[]);
    assert_eq!(index(&h), 0);
    h.key_press(Key::ArrowRight);
    frames(&mut h, 3, &[]);
    assert_eq!(index(&h), 1, "right arrow = next");
    h.key_press(Key::Enter);
    frames(&mut h, 3, &[]);
    assert_eq!(index(&h), 2, "Enter = next");
    h.key_press(Key::ArrowLeft);
    frames(&mut h, 3, &[]);
    assert_eq!(index(&h), 1, "left arrow = previous");
    h.key_press(Key::Escape);
    frames(&mut h, 3, &[]);
    assert!(!h.state().tour.is_active(), "Escape leaves the tour");
    assert_eq!(
        h.state().settings.read().expect("settings").tutorial.offer,
        Offer::Declined,
        "leaving remembers that the offer was dismissed"
    );
    assert!(h.query_by_role_and_label(Role::Button, "Next").is_none());
}

#[test]
fn focus_enters_card_and_returns_on_close() {
    let mut h = common::harness(app_in(Lang::En, ThemePref::Dark, UiMode::Advanced));
    h.run();
    h.get_by_role_and_label(Role::Button, "Settings").focus();
    h.run();
    assert!(
        h.get_by_role_and_label(Role::Button, "Settings")
            .is_focused()
    );
    h.state_mut()
        .start_tour(Tour::full(&TABLE, UiMode::Advanced), content);
    frames(&mut h, 5, &[]);
    assert!(
        button(&h, "Next").is_focused(),
        "the focus did not enter the card"
    );
    h.key_press(Key::Escape);
    frames(&mut h, 4, &[]);
    assert!(!h.state().tour.is_active());
    assert!(
        h.get_by_role_and_label(Role::Button, "Settings")
            .is_focused(),
        "the focus did not return to the element it left"
    );
}

#[test]
fn card_has_accessible_name_and_step_counter() {
    let mut h = common::harness(tour_app());
    frames(&mut h, 4, &[]);
    let card = h.get(
        By::new()
            .role(Role::Region)
            .label("Guided tour, step 1 of 4, First stop"),
    );
    let _ = card;
    h.get_by_label("1/4");
    h.key_press(Key::ArrowRight);
    frames(&mut h, 4, &[]);
    h.get(
        By::new()
            .role(Role::Region)
            .label("Guided tour, step 2 of 4, Second stop"),
    );
    h.get_by_label("2/4");
    // Every control of the card has a name.
    for label in ["Previous", "Next", "Skip"] {
        button(&h, label);
    }
}

// ---------------------------------------------------------------------------------------------
// Modals
// ---------------------------------------------------------------------------------------------

#[test]
fn no_two_modals_at_once() {
    let mut h = common::harness(tour_app());
    frames(&mut h, 4, &[]);
    // The Help panel (menu entry, as if clicked) and the About window cannot open over the card.
    h.state_mut().help.open = true;
    frames(&mut h, 3, &[]);
    assert!(!h.state().help.open, "the Help panel opened over the tour");
    assert!(h.query_by_label("Getting started").is_none());
    // An action needs a confirmation window: it is refused while a card is shown.
    h.state_mut().selected = Some(801);
    h.state_mut().tab = Tab::Processes;
    frames(&mut h, 2, &[]);
    h.key_press(Key::Delete);
    frames(&mut h, 3, &[]);
    assert!(
        h.state().pending.is_none(),
        "a confirmation opened over the tour"
    );
    // A confirmation already open when the tour starts is dismissed (nothing was confirmed).
    let mut app = app_in(Lang::En, ThemePref::Dark, UiMode::Advanced);
    app.pending = Some(kernelpulse::ui::PendingAction::new(
        801,
        "firefox",
        1_699_990_801,
        Action::Terminate,
        Scope::Single,
    ));
    app.start_tour(Tour::full(&TABLE, UiMode::Advanced), content);
    let mut h = common::harness(app);
    frames(&mut h, 4, &[]);
    assert!(
        h.state().pending.is_none(),
        "the confirmation stayed under the card"
    );
    card_rect(&h);
}

#[test]
fn purge_confirmation_never_stacks_with_the_tour() {
    const CONFIRM_TEXT: &str = "cannot be undone";
    // A purge confirmation already open when the tour starts is dismissed (nothing was
    // confirmed), so that the card does not hide its buttons.
    let mut app = app_in(Lang::En, ThemePref::Dark, UiMode::Advanced);
    app.tab = Tab::Settings;
    let mut h = common::harness(app);
    frames(&mut h, 3, &[]);
    h.get_by_label_contains("Purge now").click();
    frames(&mut h, 3, &[]);
    h.get_by_label_contains(CONFIRM_TEXT);
    h.state_mut()
        .start_tour(Tour::full(&TABLE, UiMode::Advanced), content);
    frames(&mut h, 4, &[]);
    assert!(
        h.query_by_label_contains(CONFIRM_TEXT).is_none(),
        "the purge confirmation stayed under the card"
    );
    card_rect(&h);

    // On the Settings step the pointer works (the tour has no scrim) but the purge button must
    // not open the confirmation.
    for _ in 0..3 {
        button(&h, "Next").click();
        frames(&mut h, 3, &[]);
    }
    assert_eq!(h.state().tab, Tab::Settings);
    assert!(
        h.query_by_label_contains(CONFIRM_TEXT).is_none(),
        "the dismissed confirmation came back on the Settings step"
    );
    h.get_by_label_contains("Purge now").click();
    frames(&mut h, 4, &[]);
    assert!(
        h.query_by_label_contains(CONFIRM_TEXT).is_none(),
        "the purge confirmation opened over the card"
    );
    assert!(h.state().tour.is_active());
    card_rect(&h);

    // Escape ends the tour only, and Enter is not taken by a dialog that is not there.
    h.key_press(Key::Escape);
    frames(&mut h, 3, &[]);
    assert!(!h.state().tour.is_active());
    h.get_by_label_contains("Purge now").click();
    frames(&mut h, 3, &[]);
    h.get_by_label_contains(CONFIRM_TEXT);
}

#[test]
fn f1_during_tour_does_not_stack_modals() {
    let mut h = common::harness(tour_app());
    frames(&mut h, 4, &[]);
    h.key_press(Key::F1);
    frames(&mut h, 3, &[]);
    assert!(
        !h.state().help.open,
        "F1 opened the Help panel during the tour"
    );
    assert!(h.state().tour.is_active());
    card_rect(&h);
    // Once the tour is over F1 works again.
    h.key_press(Key::Escape);
    frames(&mut h, 3, &[]);
    h.key_press(Key::F1);
    frames(&mut h, 3, &[]);
    assert!(h.state().help.open);
}

// ---------------------------------------------------------------------------------------------
// Navigation
// ---------------------------------------------------------------------------------------------

#[test]
fn step_switches_to_the_tab_of_its_anchor() {
    let mut h = common::harness(tour_app());
    frames(&mut h, 3, &[]);
    assert_eq!(tab_after(&h), Tab::Processes);
    h.key_press(Key::ArrowRight);
    frames(&mut h, 3, &[]);
    assert_eq!(tab_after(&h), Tab::Problems);
    h.key_press(Key::ArrowRight);
    frames(&mut h, 3, &[]);
    assert_eq!(tab_after(&h), Tab::History);
    h.key_press(Key::ArrowRight);
    frames(&mut h, 3, &[]);
    assert_eq!(tab_after(&h), Tab::Settings);
    h.key_press(Key::ArrowLeft);
    frames(&mut h, 3, &[]);
    assert_eq!(tab_after(&h), Tab::History);

    // The simple mode has one view: its step shows the home tab.
    const SIMPLE: [TourStep; 2] = [
        step("simple", ScreenId::Simple),
        step("two", ScreenId::Settings),
    ];
    let mut app = app_in(Lang::En, ThemePref::Dark, UiMode::Simple);
    app.tab = Tab::Settings;
    app.start_tour(Tour::full(&SIMPLE, UiMode::Simple), content);
    let mut h = common::harness(app);
    frames(&mut h, 4, &[]);
    assert_eq!(tab_after(&h), Tab::Processes);
}

#[test]
fn tour_restores_the_original_tab_on_exit_and_skip() {
    for way in ["escape", "skip button", "finish button"] {
        let mut app = app_in(Lang::En, ThemePref::Dark, UiMode::Advanced);
        app.tab = Tab::Settings;
        app.start_tour(Tour::full(&TABLE, UiMode::Advanced), content);
        let mut h = common::harness(app);
        frames(&mut h, 3, &[]);
        assert_eq!(tab_after(&h), Tab::Processes, "{way}: first step's screen");
        h.key_press(Key::ArrowRight);
        frames(&mut h, 3, &[]);
        assert_eq!(tab_after(&h), Tab::Problems);
        match way {
            "escape" => h.key_press(Key::Escape),
            "skip button" => button(&h, "Skip").click(),
            _ => {
                for _ in 0..2 {
                    h.key_press(Key::ArrowRight);
                    frames(&mut h, 3, &[]);
                }
                button(&h, "Finish").click();
            }
        }
        frames(&mut h, 4, &[]);
        assert!(!h.state().tour.is_active(), "{way}: still running");
        assert_eq!(
            tab_after(&h),
            Tab::Settings,
            "{way}: the tab was not restored"
        );
    }
    // Finishing is remembered as a completed tour.
    let mut app = app_in(Lang::En, ThemePref::Dark, UiMode::Advanced);
    app.start_tour(Tour::full(&TABLE, UiMode::Advanced), content);
    let mut h = common::harness(app);
    frames(&mut h, 3, &[]);
    for _ in 0..3 {
        h.key_press(Key::ArrowRight);
        frames(&mut h, 3, &[]);
    }
    button(&h, "Finish").click();
    frames(&mut h, 4, &[]);
    assert_eq!(
        h.state().settings.read().expect("settings").tutorial.offer,
        Offer::Done
    );
}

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
fn tour_navigation_triggers_no_provider_call() {
    const WITH_AI: [TourStep; 4] = [
        step("one", ScreenId::Processes),
        step("two", ScreenId::History),
        step("three", ScreenId::Ai),
        step("four", ScreenId::Settings),
    ];
    let runs = Arc::new(AtomicUsize::new(0));
    let builds = Arc::new(AtomicUsize::new(0));
    let mut app = app_in(Lang::En, ThemePref::Dark, UiMode::Advanced);
    app.set_action_runner(Box::new(CountingRunner(runs.clone())));
    let counter = builds.clone();
    app.ai.set_provider_builder(Arc::new(move |_, _| {
        counter.fetch_add(1, Ordering::SeqCst);
        Err(anyhow::anyhow!("no provider in this test"))
    }));
    app.start_tour(Tour::full(&WITH_AI, UiMode::Advanced), content);
    let mut h = common::harness(app);
    frames(&mut h, 3, &[]);
    for _ in 0..3 {
        h.key_press(Key::ArrowRight);
        frames(&mut h, 4, &[]);
    }
    button(&h, "Finish").click();
    frames(&mut h, 4, &[]);
    assert_eq!(runs.load(Ordering::SeqCst), 0, "the executor was called");
    assert_eq!(builds.load(Ordering::SeqCst), 0, "a provider was built");
}

// ---------------------------------------------------------------------------------------------
// Screenshots
// ---------------------------------------------------------------------------------------------

fn shot(name: &str, theme: ThemePref, lang: Lang) {
    let _render = RENDER_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut app = app_in(lang, theme, UiMode::Advanced);
    let texts: fn(&TourStep) -> StepContent = if lang == Lang::Fr {
        content_fr
    } else {
        content
    };
    app.start_tour(Tour::full(&TABLE, UiMode::Advanced), texts);
    let mut h = common::harness(app);
    h.run();
    // The target is a real control: the Processes tab of the top bar.
    let label = if lang == Lang::Fr {
        "Processus"
    } else {
        "Processes"
    };
    let target = h.get_by_role_and_label(Role::Button, label).rect();
    for _ in 0..6 {
        anchor::register(&h.ctx, ANCHOR_A, target, h.ctx.content_rect());
        h.step();
    }
    let options = SnapshotOptions::new().output_path(common::snapshot_dir());
    h.snapshot_options(name, &options);
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn tour_light() {
    shot("tour_light", ThemePref::Light, Lang::En);
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn tour_dark() {
    shot("tour_dark", ThemePref::Dark, Lang::En);
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn tour_fr_light() {
    shot("tour_fr_light", ThemePref::Light, Lang::Fr);
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn tour_fr_dark() {
    shot("tour_fr_dark", ThemePref::Dark, Lang::Fr);
}
