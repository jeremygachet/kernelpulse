//! Phosphor icon constants and font loading.
//!
//! The interface draws every icon from one set: Phosphor "Regular" (MIT licence, see
//! `assets/PHOSPHOR-LICENSE.txt`). Only the icons listed below are embedded: the
//! `egui_phosphor::subset!` macro cuts the font down at compile time (about 40 glyphs instead of
//! the 1 500 of the full font). To use a new icon, add it to the list: a missing icon is a
//! compile error, never an empty square.
//!
//! No emoji and no symbol from outside the fonts is ever written in the interface (egui's emoji
//! fonts are not loaded): the `no_missing_glyphs` test fails on any glyph that cannot be drawn.

use eframe::egui::{FontDefinitions, FontFamily, RichText};

macro_rules! icon_set {
    ($($icon:ident),* $(,)?) => {
        egui_phosphor::subset! {
            mod set {
                use regular::{$($icon),*};
                // Drawn full while the access lasts.
                use fill::{VIDEO_CAMERA, MICROPHONE, MAP_PIN};
            }
        }
        pub use set::regular::{$($icon),*};
    };
}

icon_set!(
    // Navigation and application
    GEAR,
    SLIDERS_HORIZONTAL,
    TRANSLATE,
    SUN,
    MOON,
    CIRCLE_HALF,
    // Actions
    PAUSE,
    PLAY,
    PLAY_CIRCLE,
    STOP,
    SKULL,
    TRASH,
    PROHIBIT,
    ARROWS_CLOCKWISE,
    FLOPPY_DISK,
    COPY,
    X,
    CHECK,
    MAGNIFYING_GLASS,
    FUNNEL,
    ROCKET_LAUNCH,
    CLIPBOARD_TEXT,
    ARROW_SQUARE_OUT,
    DOTS_THREE,
    FOLDER_OPEN,
    QUESTION,
    // Structure
    LIST_BULLETS,
    TREE_STRUCTURE,
    ARROW_ELBOW_DOWN_RIGHT,
    CARET_UP,
    CARET_DOWN,
    EYE,
    // Resources and views
    CPU,
    MEMORY,
    HARD_DRIVES,
    NETWORK,
    CHART_LINE,
    CLOCK_COUNTER_CLOCKWISE,
    HEARTBEAT,
    TIMER,
    ROBOT,
    SPARKLE,
    BELL,
    CIRCLE_NOTCH,
    VIDEO_CAMERA,
    MICROPHONE,
    MAP_PIN,
    // Semantics: level (never colour alone) and signature
    CHECK_CIRCLE,
    INFO,
    WARNING,
    WARNING_OCTAGON,
    SHIELD_CHECK,
    SHIELD_SLASH,
);

/// Registers the icon font as a fallback of the proportional family and of `extra` families.
pub fn add_to_fonts(fonts: &mut FontDefinitions, extra: &[FontFamily]) {
    egui_phosphor::add_font_bytes_to_fonts(fonts, set::regular::FONT_NAME, &set::regular::FONT);
    for family in extra {
        fonts
            .families
            .entry(family.clone())
            .or_default()
            .push(set::regular::FONT_NAME.to_string());
    }
    set::fill::add_as_family(fonts);
}

/// The full version of `icon` (camera, microphone or location).
pub fn filled(icon: &str) -> RichText {
    set::fill::rich(icon)
}

/// Size in bytes of the embedded icon font.
pub fn font_len() -> usize {
    set::regular::FONT_LEN
}
