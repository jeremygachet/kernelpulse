//! Anchors: the places of the real interface that a tour step points at.
//!
//! A view marks an element with [`tour_anchor_rect`] (or [`tour_anchor`] for the area it has
//! drawn so far). While no tour runs this is a test of one boolean: nothing is recorded, no
//! repaint is asked, nothing is allocated. While a tour runs, the rectangles of the frame are
//! collected in the egui context; the overlay reads them at the end of the frame and clears them.

use eframe::egui::style::ScrollAnimation;
use eframe::egui::{Align, Context, Id, Rect, Ui};

/// Names an element of the interface that a tour step can point at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AnchorId(pub &'static str);

#[derive(Debug, Clone, Copy)]
struct Entry {
    id: AnchorId,
    rect: Rect,
    /// The part of the screen the element can be seen in (clip rectangle of its container).
    clip: Rect,
}

#[derive(Debug, Clone, Default)]
struct Registry {
    entries: Vec<Entry>,
    /// The anchors of the last complete frame.
    last: Vec<Entry>,
    /// The anchor of the current step: scrolled into view when it is next registered.
    scroll_to: Option<AnchorId>,
}

fn active_key() -> Id {
    Id::unique("kernelpulse.tour.active")
}

fn registry_key() -> Id {
    Id::unique("kernelpulse.tour.anchors")
}

/// Whether a tour is running (the flag the views test).
pub fn is_active(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(active_key()))
        .unwrap_or(false)
}

/// Sets the flag; writes only when it changes, so an idle interface does no work.
pub(super) fn set_active(ctx: &Context, active: bool) {
    if is_active(ctx) != active {
        ctx.data_mut(|d| {
            d.insert_temp(active_key(), active);
            if !active {
                d.remove_temp::<Registry>(registry_key());
            }
        });
    }
}

/// Marks the area `ui` has drawn so far as the anchor `id`. No-op unless a tour runs.
pub fn tour_anchor(ui: &Ui, id: AnchorId) {
    if is_active(ui.ctx()) {
        tour_anchor_rect(ui, id, ui.min_rect());
    }
}

/// Marks `rect` as the anchor `id` (the rectangle of a widget that was just drawn). No-op unless
/// a tour runs. When the step being shown points at it and it is only partly visible, the
/// enclosing scroll areas scroll it into view (instantly: the tour has no animation).
pub fn tour_anchor_rect(ui: &Ui, id: AnchorId, rect: Rect) {
    let ctx = ui.ctx();
    if !is_active(ctx) {
        return;
    }
    let clip = ui.clip_rect();
    let scroll = ctx.data_mut(|d| {
        let registry = d.get_temp_mut_or_default::<Registry>(registry_key());
        let wanted = registry.scroll_to == Some(id);
        if wanted {
            registry.scroll_to = None;
        }
        registry.entries.push(Entry { id, rect, clip });
        wanted
    });
    if scroll && !clip.contains_rect(rect) {
        ui.scroll_to_rect_animation(rect, Some(Align::Center), ScrollAnimation::none());
        // The new position shows in the next frame.
        ctx.request_repaint();
    }
}

/// Records an anchor without testing the flag: what [`tour_anchor_rect`] does once a tour
/// runs. Public so that tests can place anchors without drawing a view.
pub fn register(ctx: &Context, id: AnchorId, rect: Rect, clip: Rect) {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Registry>(registry_key())
            .entries
            .push(Entry { id, rect, clip });
    });
}

/// How many anchors this frame has recorded so far.
pub fn registered_len(ctx: &Context) -> usize {
    ctx.data(|d| d.get_temp::<Registry>(registry_key()))
        .map_or(0, |r| r.entries.len())
}

/// Asks for the anchor `id` to be scrolled into view the next time a view registers it.
pub(super) fn request_scroll(ctx: &Context, id: Option<AnchorId>) {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Registry>(registry_key())
            .scroll_to = id
    });
}

/// The visible part of the anchor `id` recorded this frame: `None` when it was not registered
/// (folded panel, other screen, other mode) or when less than half of it can be seen (window too
/// small, scrolled away).
pub(super) fn visible_rect(ctx: &Context, id: AnchorId) -> Option<Rect> {
    let screen = ctx.content_rect();
    let entry = ctx
        .data(|d| d.get_temp::<Registry>(registry_key()))?
        .entries
        .iter()
        .rev()
        .find(|e| e.id == id)
        .copied()?;
    if !entry.rect.is_finite() || entry.rect.area() <= 0.0 {
        return None;
    }
    let visible = entry.rect.intersect(entry.clip).intersect(screen);
    (visible.is_positive() && visible.area() >= 0.5 * entry.rect.area()).then_some(visible)
}

/// Forgets this frame's rectangles (the next frame registers them again).
pub(super) fn clear(ctx: &Context) {
    ctx.data_mut(|d| {
        let registry = d.get_temp_mut_or_default::<Registry>(registry_key());
        registry.last = std::mem::take(&mut registry.entries);
    });
}

/// Where the anchor `id` was in the last complete frame (layout tests read it).
pub fn last_rect(ctx: &Context, id: AnchorId) -> Option<Rect> {
    ctx.data(|d| d.get_temp::<Registry>(registry_key()))?
        .last
        .iter()
        .rev()
        .find(|e| e.id == id)
        .map(|e| e.rect)
}
