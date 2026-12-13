//! The card of a tour step: where it goes, what it shows, and its three buttons.
//!
//! No image, no extra font, no animation. Every colour comes from the theme tokens, every text
//! from the `tour` catalog (or from the step content), and the card has no fixed height: the
//! text wraps, and a long text scrolls inside the card on a very small window.

use eframe::egui::{
    self, Align2, Area, Button, Context, Frame, Id, Margin, Order, Pos2, Rect, RichText, Role,
    ScrollArea, Ui, Vec2, accesskit,
};

use super::overlay::TourCommand;
use crate::ui::theme;
use crate::{i18n, tr};

/// Gap between the target and the card.
const GAP: f32 = 12.0;
/// Margin kept between the card and the window edges.
const MARGIN: f32 = 8.0;
/// Widest card (points); on a narrow window it takes the width of the window.
const MAX_WIDTH: f32 = 360.0;
/// Narrowest card.
const MIN_WIDTH: f32 = 200.0;
/// Room kept below the text for the counter and the buttons (they can wrap on two lines).
const FOOTER_RESERVE: f32 = 78.0;
/// Inner margin of the card.
const PADDING: f32 = 12.0;

/// What the card shows.
pub(super) struct CardView<'a> {
    pub title: &'a str,
    pub body: &'a str,
    /// Zero-based position of the step and number of steps.
    pub index: usize,
    pub total: usize,
    pub is_first: bool,
    pub is_last: bool,
    /// The visible part of the anchor, if there is one on screen.
    pub target: Option<Rect>,
    /// Move the keyboard focus to the primary button (the step changed, or the tour started).
    pub focus_primary: bool,
}

/// What the card tells back.
pub(super) struct CardOutcome {
    pub command: Option<TourCommand>,
}

fn area_id() -> Id {
    Id::unique("kernelpulse.tour.card")
}

fn size_key() -> Id {
    Id::unique("kernelpulse.tour.card.size")
}

fn buttons_key() -> Id {
    Id::unique("kernelpulse.tour.card.buttons")
}

/// Whether the keyboard focus is on one of the buttons of the card (as of the last frame): then
/// Enter belongs to that button.
pub(super) fn has_focus(ctx: &Context) -> bool {
    let Some(focused) = ctx.memory(|m| m.focused()) else {
        return false;
    };
    ctx.data(|d| d.get_temp::<[Id; 3]>(buttons_key()))
        .is_some_and(|ids| ids.contains(&focused))
}

/// Where the top-left corner of a card of `size` goes: next to the target on the side that has
/// room (below, above, right, left, in that order), centred when there is no target or no room,
/// always inside `screen`.
pub(super) fn place(target: Option<Rect>, screen: Rect, size: Vec2) -> Pos2 {
    let bounds = screen.shrink(MARGIN);
    let clamp = |p: Pos2| {
        Pos2::new(
            p.x.clamp(bounds.min.x, (bounds.max.x - size.x).max(bounds.min.x)),
            p.y.clamp(bounds.min.y, (bounds.max.y - size.y).max(bounds.min.y)),
        )
    };
    let centered = clamp(screen.center() - size / 2.0);
    let Some(t) = target else {
        return centered;
    };
    if bounds.max.y - t.max.y - GAP >= size.y {
        clamp(Pos2::new(t.min.x, t.max.y + GAP))
    } else if t.min.y - bounds.min.y - GAP >= size.y {
        clamp(Pos2::new(t.min.x, t.min.y - GAP - size.y))
    } else if bounds.max.x - t.max.x - GAP >= size.x {
        clamp(Pos2::new(t.max.x + GAP, t.min.y))
    } else if t.min.x - bounds.min.x - GAP >= size.x {
        clamp(Pos2::new(t.min.x - GAP - size.x, t.min.y))
    } else {
        centered
    }
}

/// Draws the card and returns what the user pressed.
pub(super) fn show(ctx: &Context, view: &CardView<'_>) -> CardOutcome {
    let t = theme::current(ctx);
    let screen = ctx.content_rect();
    let inner_width = (screen.width() - 2.0 * MARGIN)
        .clamp(MIN_WIDTH, MAX_WIDTH)
        .min(screen.width())
        - 2.0 * PADDING;
    let inner_width = inner_width.max(100.0);
    let known = ctx.data(|d| d.get_temp::<Vec2>(size_key()));
    let guess = known.unwrap_or_else(|| Vec2::new(inner_width + 2.0 * PADDING, 200.0));
    let pos = place(view.target, screen, guess);
    let max_inner_height = (screen.height() - 2.0 * MARGIN - 2.0 * PADDING).max(60.0);

    let mut outcome = CardOutcome { command: None };
    let mut inner_id = None;
    let response = Area::new(area_id())
        .order(Order::Foreground)
        .fixed_pos(pos)
        .pivot(Align2::LEFT_TOP)
        .constrain(true)
        .movable(false)
        .show(ctx, |ui| {
            let frame = Frame::new()
                .fill(t.surface)
                .stroke(egui::Stroke::new(1.0, t.border_strong))
                .corner_radius(theme::RADIUS_CARD)
                .inner_margin(Margin::same(PADDING as i8))
                .show(ui, |ui| {
                    ui.set_width(inner_width);
                    ui.set_max_height(max_inner_height);
                    inner_id = Some(ui.unique_id());
                    ui.label(theme::semibold(view.title).size(16.0).color(t.text));
                    ui.add_space(4.0);
                    let body_height = (ui.available_height() - FOOTER_RESERVE).max(40.0);
                    ScrollArea::vertical()
                        .max_height(body_height)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.label(RichText::new(view.body).color(t.text));
                        });
                    ui.add_space(6.0);
                    footer(ui, view, &t, &mut outcome);
                });
            if let Some(id) = inner_id {
                name_the_card(ctx, id, frame.response.rect, view);
            }
        });
    let size = response.response.rect.size();
    if known.is_none_or(|k| (k - size).abs().max_elem() > 0.5) {
        ctx.data_mut(|d| d.insert_temp(size_key(), size));
        // The card is placed from its size of the last frame: settle in the next one.
        ctx.request_repaint();
    }
    outcome
}

/// Gives the card its name for screen readers: a region named after the tour, the step and the
/// title of the step. The name changes with the step, which announces it.
fn name_the_card(ctx: &Context, id: Id, rect: Rect, view: &CardView<'_>) {
    let name = format!(
        "{} {} {} {}, {}",
        tr!("tour.card.name"),
        view.index + 1,
        tr!("tour.card.of"),
        view.total,
        view.title
    );
    ctx.accesskit_node_builder(id, |node| {
        node.set_role(Role::Region);
        node.set_label(name);
        node.set_bounds(accesskit::Rect {
            x0: f64::from(rect.min.x),
            y0: f64::from(rect.min.y),
            x1: f64::from(rect.max.x),
            y1: f64::from(rect.max.y),
        });
    });
}

/// Counter on the left, then Previous, Next (or Finish) and Skip, in this order (it is also the
/// order of the Tab key). The row wraps on a narrow window or in a language with longer words.
fn footer(ui: &mut Ui, view: &CardView<'_>, t: &theme::Tokens, outcome: &mut CardOutcome) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("{}/{}", view.index + 1, view.total)).color(t.text_muted));
        let previous = ui.add_enabled(!view.is_first, Button::new(tr!("tour.previous")));
        if previous.clicked() {
            outcome.command = Some(TourCommand::Previous);
        }
        let (label, command) = if view.is_last {
            (i18n::tr_key("tour.finish"), TourCommand::Finish)
        } else {
            (i18n::tr_key("tour.next"), TourCommand::Next)
        };
        let primary = ui.add(Button::new(RichText::new(label).color(t.on_accent)).fill(t.accent));
        if primary.clicked() {
            outcome.command = Some(command);
        }
        if view.focus_primary {
            primary.request_focus();
        }
        let skip = ui.button(tr!("tour.skip"));
        if skip.clicked() {
            outcome.command = Some(TourCommand::Skip);
        }
        let ids = [previous.id, primary.id, skip.id];
        ui.ctx().data_mut(|d| d.insert_temp(buttons_key(), ids));
    });
}
