//! The real content of the guided tour: the steps of the advanced mode (8) and of the simple mode
//! (6), where each one points, and the card that offers the tour on the first launch.
//!
//! Everything here is static: texts come from the `tour` catalogs (never built from process
//! data), anchors are names the views record with `tour_anchor`, and nothing starts an action, a
//! request or a provider. A step with no anchor is a centered card, and says so.

use std::sync::OnceLock;

use eframe::egui::{self, Align2, Button, Context, Key, Modifiers, RichText};

use super::anchor::AnchorId;
use super::model::{ScreenId, StepModes, TOUR_VERSION, TourStep};
use super::overlay::StepContent;
use crate::ui::theme;
use crate::{i18n, tr};

/// The language and mode selectors of the top bar.
pub const ANCHOR_WELCOME: AnchorId = AnchorId("tour.welcome");
/// The system gauges at the top of the Processes tab.
pub const ANCHOR_METERS: AnchorId = AnchorId("tour.meters");
/// The filter bar of the process table.
pub const ANCHOR_TABLE: AnchorId = AnchorId("tour.table");
/// The "Terminate" button of the process table.
pub const ANCHOR_KILL: AnchorId = AnchorId("tour.kill");
/// The header of the History tab.
pub const ANCHOR_HISTORY: AnchorId = AnchorId("tour.history");
/// The header of the Problems tab.
pub const ANCHOR_PROBLEMS: AnchorId = AnchorId("tour.problems");
/// The header of the AI tab.
pub const ANCHOR_AI: AnchorId = AnchorId("tour.ai");
/// The presets of the history retention (Settings).
pub const ANCHOR_RETENTION: AnchorId = AnchorId("tour.retention");
/// The title of the list of applications (simple mode).
pub const ANCHOR_APPS: AnchorId = AnchorId("tour.apps");
/// The title of the timeline (simple mode).
pub const ANCHOR_TIMELINE: AnchorId = AnchorId("tour.timeline");
/// The alerts of the side panel (simple mode).
pub const ANCHOR_ALERTS: AnchorId = AnchorId("tour.alerts");
/// The Help menu of the top bar.
pub const ANCHOR_HELP: AnchorId = AnchorId("tour.help");

/// Where the card of a step goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Anchor {
    /// Next to the element a view records under this name.
    At(AnchorId),
    /// Declared centered: the step talks about something that is not always on screen (it needs
    /// a selection) or about the whole window.
    Centered,
}

/// A step with its texts and its anchor.
#[derive(Debug, Clone, Copy)]
pub struct Entry {
    pub step: TourStep,
    pub anchor: Anchor,
    /// Catalog key of the title of the card.
    pub title: &'static str,
    /// Catalog key of the text of the card (at most 240 characters in each language).
    pub body: &'static str,
}

const fn entry(
    id: &'static str,
    screen: ScreenId,
    modes: StepModes,
    anchor: Anchor,
    title: &'static str,
    body: &'static str,
) -> Entry {
    Entry {
        step: TourStep {
            id,
            since_version: TOUR_VERSION,
            screen,
            modes,
        },
        anchor,
        title,
        body,
    }
}

/// Every step, in the order they are shown. The simple tour and the advanced tour are the steps
/// of their mode, in this order.
pub const ENTRIES: &[Entry] = &[
    entry(
        "welcome",
        ScreenId::Processes,
        StepModes::Both,
        Anchor::At(ANCHOR_WELCOME),
        "tour.step.welcome.title",
        "tour.step.welcome.body",
    ),
    entry(
        "meters",
        ScreenId::Processes,
        StepModes::Advanced,
        Anchor::At(ANCHOR_METERS),
        "tour.step.meters.title",
        "tour.step.meters.body",
    ),
    entry(
        "table",
        ScreenId::Processes,
        StepModes::Advanced,
        Anchor::At(ANCHOR_TABLE),
        "tour.step.table.title",
        "tour.step.table.body",
    ),
    entry(
        "kill",
        ScreenId::Processes,
        StepModes::Advanced,
        Anchor::At(ANCHOR_KILL),
        "tour.step.kill.title",
        "tour.step.kill.body",
    ),
    entry(
        "history",
        ScreenId::History,
        StepModes::Advanced,
        Anchor::At(ANCHOR_HISTORY),
        "tour.step.history.title",
        "tour.step.history.body",
    ),
    entry(
        "problems",
        ScreenId::Problems,
        StepModes::Advanced,
        Anchor::At(ANCHOR_PROBLEMS),
        "tour.step.problems.title",
        "tour.step.problems.body",
    ),
    entry(
        "ai",
        ScreenId::Ai,
        StepModes::Advanced,
        Anchor::At(ANCHOR_AI),
        "tour.step.ai.title",
        "tour.step.ai.body",
    ),
    entry(
        "retention",
        ScreenId::Settings,
        StepModes::Advanced,
        Anchor::At(ANCHOR_RETENTION),
        "tour.step.retention.title",
        "tour.step.retention.body",
    ),
    entry(
        "apps",
        ScreenId::Simple,
        StepModes::Simple,
        Anchor::At(ANCHOR_APPS),
        "tour.step.apps.title",
        "tour.step.apps.body",
    ),
    // The card of an application exists only once one is selected: this step is centered.
    entry(
        "close",
        ScreenId::Simple,
        StepModes::Simple,
        Anchor::Centered,
        "tour.step.close.title",
        "tour.step.close.body",
    ),
    entry(
        "timeline",
        ScreenId::Simple,
        StepModes::Simple,
        Anchor::At(ANCHOR_TIMELINE),
        "tour.step.timeline.title",
        "tour.step.timeline.body",
    ),
    entry(
        "alerts",
        ScreenId::Simple,
        StepModes::Simple,
        Anchor::At(ANCHOR_ALERTS),
        "tour.step.alerts.title",
        "tour.step.alerts.body",
    ),
    entry(
        "help",
        ScreenId::Simple,
        StepModes::Simple,
        Anchor::At(ANCHOR_HELP),
        "tour.step.help.title",
        "tour.step.help.body",
    ),
];

/// The steps, for `Tour::full` and `Tour::whats_new`.
pub fn steps() -> &'static [TourStep] {
    static STEPS: OnceLock<Vec<TourStep>> = OnceLock::new();
    STEPS.get_or_init(|| ENTRIES.iter().map(|e| e.step).collect())
}

/// The entry of `step` (by identifier).
pub fn entry_of(step: &TourStep) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.step.id == step.id)
}

/// What the card of `step` shows, in the current language.
pub fn content(step: &TourStep) -> StepContent {
    let Some(entry) = entry_of(step) else {
        return StepContent::new(step.id, "");
    };
    let content = StepContent::new(i18n::tr_key(entry.title), i18n::tr_key(entry.body));
    match entry.anchor {
        Anchor::At(id) => content.anchored(id),
        Anchor::Centered => content,
    }
}

/// What the user answered to the offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferChoice {
    /// "Take the guided tour".
    Start,
    /// "Later": not now; offered again at the next start.
    Later,
    /// "Don't offer again": remembered.
    Never,
}

/// Draws the card that offers the tour and returns the answer, once there is one. Escape is
/// "Later". The card starts nothing by itself.
pub fn show_offer(ctx: &Context) -> Option<OfferChoice> {
    let t = theme::current(ctx);
    let mut choice = None;
    egui::Window::new(tr!("tour.offer.title"))
        .id(egui::Id::unique("tour_offer"))
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .max_width(460.0)
        .show(ctx, |ui| {
            ui.label(tr!("tour.offer.body"));
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                let start = Button::new(RichText::new(tr!("tour.offer.start")).color(t.on_accent))
                    .fill(t.accent);
                if ui.add(start).clicked() {
                    choice = Some(OfferChoice::Start);
                }
                if ui.button(tr!("tour.offer.later")).clicked() {
                    choice = Some(OfferChoice::Later);
                }
                if ui.button(tr!("tour.offer.never")).clicked() {
                    choice = Some(OfferChoice::Never);
                }
            });
        });
    if choice.is_none() && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        choice = Some(OfferChoice::Later);
    }
    choice
}
