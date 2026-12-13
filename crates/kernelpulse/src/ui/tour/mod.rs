//! Guided tour. `model` is the pure state (G1); `anchor`, `overlay` and `card` draw it over the
//! real interface (G2); `steps` holds the real step content and the offer card (G3); the first-launch flow is in `App`.
//!
//! The tour is inert: it draws cards, switches the visible tab (interface state, never a system
//! action) and reads the keyboard. It starts no action, no request and no provider.

pub mod anchor;
mod card;
pub mod model;
pub mod overlay;
pub mod steps;

pub use anchor::{AnchorId, tour_anchor, tour_anchor_rect};
pub use overlay::{ContentFn, StepContent, TourCommand, TourUi};
