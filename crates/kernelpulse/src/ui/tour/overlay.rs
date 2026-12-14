//! The tour overlay: the state of a tour being shown, the outline around the anchored element
//! and the card next to it.
//!
//! The overlay is inert: it draws, reads the keyboard through the shortcut table and reports
//! what the user asked for ([`TourCommand`]); it never starts an action, a request or a
//! provider. Inactive, [`TourUi::begin_frame`] and [`TourUi::show`] are a test of an `Option`
//! (and of one boolean in the egui context): nothing is drawn, recorded or repainted.

use std::borrow::Cow;

use eframe::egui::{Context, CornerRadius, Id, LayerId, Order, Rect, Stroke, StrokeKind};
use kernelpulse_core::config::TutorialState;

use super::anchor::{self, AnchorId};
use super::card::{self, CardView};
use super::model::{ScreenId, Tour, TourStep};
use crate::ui::theme;

/// What a step shows. Its texts come from the content table (G3) in the current language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepContent {
    pub title: Cow<'static, str>,
    pub body: Cow<'static, str>,
    /// The element the step points at; `None` for a card that has no target (centered).
    pub anchor: Option<AnchorId>,
}

impl StepContent {
    pub fn new(title: impl Into<Cow<'static, str>>, body: impl Into<Cow<'static, str>>) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            anchor: None,
        }
    }

    pub fn anchored(mut self, anchor: AnchorId) -> Self {
        self.anchor = Some(anchor);
        self
    }
}

/// Gives the content of a step, in the current language.
pub type ContentFn = fn(&TourStep) -> StepContent;

/// What the user asked of the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TourCommand {
    Next,
    Previous,
    /// "Skip": leave the tour.
    Skip,
    /// "Finish": the last step was acknowledged.
    Finish,
}

/// How many frames the overlay insists on taking the keyboard focus into the card.
const FOCUS_ATTEMPTS: u8 = 6;

struct Run {
    tour: Tour,
    content: ContentFn,
    /// The step the screen and the scroll were last prepared for.
    prepared: Option<usize>,
    /// What had the keyboard focus before the tour; it gets it back at the end.
    focus_before: Option<Id>,
    /// Frames left in which the focus is moved to the primary button.
    focus_attempts: u8,
}

/// The tour being shown, if any.
#[derive(Default)]
pub struct TourUi {
    run: Option<Run>,
}

impl TourUi {
    /// Starts `tour`; an empty tour does not start. Replaces a tour that was running.
    pub fn start(&mut self, tour: Tour, content: ContentFn) {
        if tour.is_empty() {
            return;
        }
        self.run = Some(Run {
            tour,
            content,
            prepared: None,
            focus_before: None,
            focus_attempts: 0,
        });
    }

    pub fn is_active(&self) -> bool {
        self.run.is_some()
    }

    /// The tour being shown.
    pub fn tour(&self) -> Option<&Tour> {
        self.run.as_ref().map(|r| &r.tour)
    }

    pub fn next(&mut self) {
        if let Some(run) = &mut self.run {
            run.tour.next();
        }
    }

    pub fn back(&mut self) {
        if let Some(run) = &mut self.run {
            run.tour.back();
        }
    }

    /// Whether the keyboard focus is on a button of the card.
    pub fn card_has_focus(&self, ctx: &Context) -> bool {
        self.run.is_some() && card::has_focus(ctx)
    }

    /// Ends the tour: `finished` after its last step, skipped otherwise (the state records
    /// which). The keyboard focus goes back to what had it before the tour.
    pub fn end(&mut self, ctx: &Context, finished: bool, state: &mut TutorialState) {
        let Some(mut run) = self.run.take() else {
            return;
        };
        if finished {
            run.tour.finish(state);
        } else {
            run.tour.skip(state);
        }
        if let Some(id) = run.focus_before {
            ctx.memory_mut(|m| m.request_focus(id));
        }
        anchor::set_active(ctx, false);
        ctx.request_repaint();
    }

    /// Call once per frame, before the views are drawn: tells them whether a tour runs (so they
    /// record their anchors) and, when the step changed, returns the screen it shows (the
    /// application switches to it) and asks for its anchor to be scrolled into view.
    pub fn begin_frame(&mut self, ctx: &Context) -> Option<ScreenId> {
        anchor::set_active(ctx, self.run.is_some());
        let run = self.run.as_mut()?;
        let index = run.tour.index();
        if run.prepared == Some(index) {
            return None;
        }
        if run.prepared.is_none() {
            run.focus_before = ctx.memory(|m| m.focused());
        }
        run.prepared = Some(index);
        run.focus_attempts = FOCUS_ATTEMPTS;
        let step = *run.tour.current()?;
        anchor::request_scroll(ctx, (run.content)(&step).anchor);
        ctx.request_repaint();
        Some(step.screen)
    }

    /// Call once per frame, after the views: outlines the anchored element and shows the card.
    /// `other_modal_open` hides the card while another window of the application is open (the
    /// tour never stacks on a modal).
    pub fn show(&mut self, ctx: &Context, other_modal_open: bool) -> Option<TourCommand> {
        let run = self.run.as_mut()?;
        let step = *run.tour.current()?;
        let content = (run.content)(&step);
        let target = content
            .anchor
            .and_then(|anchor| anchor::visible_rect(ctx, anchor));
        anchor::clear(ctx);
        if other_modal_open {
            return None;
        }
        if let Some(rect) = target {
            paint_outline(ctx, rect);
        }
        let view = CardView {
            title: &content.title,
            body: &content.body,
            index: run.tour.index(),
            total: run.tour.len(),
            is_first: run.tour.is_first(),
            is_last: run.tour.is_last(),
            target,
            focus_primary: run.focus_attempts > 0,
        };
        let outcome = card::show(ctx, &view);
        // Not stopped as soon as the focus is there: an arrow key that changed the step also
        // moves the focus (egui's own arrow navigation), and the next frames put it back.
        run.focus_attempts = run.focus_attempts.saturating_sub(1);
        outcome.command
    }
}

/// The accent outline (2 px) around the element a step points at.
fn paint_outline(ctx: &Context, rect: Rect) {
    let t = theme::current(ctx);
    ctx.layer_painter(LayerId::new(
        Order::Foreground,
        Id::unique("kernelpulse.tour.outline"),
    ))
    .rect_stroke(
        rect.expand(3.0),
        CornerRadius::same(theme::RADIUS_CONTROL),
        Stroke::new(2.0, t.accent),
        StrokeKind::Outside,
    );
}
