//! Design tokens (docs/DESIGN-GUIDE.md): colours, spacing, typography, and the small themed
//! components built on them (badge, icon button, series styles, focus ring).
//!
//! Every colour of the interface comes from [`Tokens`]; the `no_hardcoded_colors_outside_theme`
//! test refuses a colour chosen by value anywhere else in `ui/`.
//!
//! # Fonts
//!
//! Inter (proportional text, two weights) is embedded as a Latin + Latin-1 subset of the Inter
//! variable font (OFL licence, `assets/fonts/OFL-Inter.txt`). Hack, supplied by egui, stays the
//! monospace font. The subsets were generated with fontTools; to regenerate them from
//! `Inter-Variable.ttf` (or the `inter-latin-wght-normal.woff2` of `@fontsource-variable/inter`):
//!
//! ```text
//! UNI="U+0020-007E,U+00A0-00FF,U+0152-0153,U+2013-2014,U+2018-201A,U+201C-201E,U+2022,U+2026,U+20AC,U+2212"
//! fonttools varLib.instancer Inter-Variable.ttf wght=400 -o Inter-400.ttf
//! fonttools varLib.instancer Inter-Variable.ttf wght=600 -o Inter-600.ttf
//! pyftsubset Inter-400.ttf --unicodes="$UNI" --layout-features='kern,tnum' --no-hinting \
//!     --desubroutinize --output-file=Inter-Regular.subset.ttf
//! pyftsubset Inter-600.ttf --unicodes="$UNI" --layout-features='kern,tnum' --no-hinting \
//!     --desubroutinize --output-file=Inter-SemiBold.subset.ttf
//! ```
//!
//! Ubuntu-Light is registered as the last fallback (Latin, Cyrillic, Greek); the emoji fonts and
//! CJK scripts are not covered (known limitation: such names show replacement boxes). A glyph
//! that none of the registered fonts can draw is a test failure, not an empty square. The
//! `default_fonts` feature of egui stays enabled: it is the only way to obtain Hack, and egui
//! offers no per-font switch.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Id,
    LayerId, Margin, Order, Response, RichText, Role, Stroke, StrokeKind, Style, TextStyle, Theme,
    Ui, Vec2, WidgetInfo,
};
use egui::emath::GuiRounding as _;

use kernelpulse_core::analyzer::Severity;
use kernelpulse_core::config::{ThemePref, UiMode};

use super::icons;

// ---------------------------------------------------------------------------------------------
// Constants (docs/DESIGN-GUIDE.md section 5)
// ---------------------------------------------------------------------------------------------

/// Row height of the tables in advanced mode (htop density).
pub const ROW_ADVANCED: f32 = 20.0;
/// Row height of the tables in simple mode (comfortable click area).
pub const ROW_SIMPLE: f32 = 44.0;
/// Radius of buttons, fields and badges.
pub const RADIUS_CONTROL: u8 = 6;
/// Radius of cards and windows.
pub const RADIUS_CARD: u8 = 10;
/// Height of a gauge bar.
pub const GAUGE_HEIGHT: f32 = 8.0;
/// Width of the accent bar at the left of a selected row.
pub const SELECTION_BAR_WIDTH: f32 = 3.0;
/// Width of the keyboard focus ring.
pub const FOCUS_RING_WIDTH: f32 = 2.0;
/// Gap between a widget and its focus ring.
pub const FOCUS_RING_OFFSET: f32 = 2.0;
/// Text scale limits (settings: 90 % to 150 %).
pub const SCALE_MIN: f32 = kernelpulse_core::config::MIN_TEXT_SCALE;
pub const SCALE_MAX: f32 = kernelpulse_core::config::MAX_TEXT_SCALE;
/// No text is ever drawn below this size, whatever the scale.
pub const MIN_TEXT_SIZE: f32 = 12.0;
/// Minimum size of a click target in advanced mode.
pub const TARGET_SIZE: f32 = 24.0;

/// Name of the semi-bold Inter family.
const SEMIBOLD: &str = "Inter-SemiBold";

// ---------------------------------------------------------------------------------------------
// Tokens
// ---------------------------------------------------------------------------------------------

/// Every colour of one theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tokens {
    /// Window background.
    pub bg: Color32,
    /// Panels and cards.
    pub surface: Color32,
    /// Alternating rows, fields.
    pub surface_alt: Color32,
    /// Decorative separators and outlines (not a graphical element a user needs to see).
    pub border: Color32,
    /// Outline of controls: at least 3:1 against every surface.
    pub border_strong: Color32,
    pub text: Color32,
    pub text_muted: Color32,
    /// Brand colour: main button, active tab, selection.
    pub accent: Color32,
    /// Text on `accent`.
    pub on_accent: Color32,
    /// Background of the selected row (accent over `surface`; the row also gets a bar).
    pub selection: Color32,
    /// Fill of a hovered control (text over `surface_alt`).
    pub hover: Color32,
    pub focus_ring: Color32,
    pub ok: Color32,
    pub info: Color32,
    pub warn: Color32,
    pub crit: Color32,
    /// Badge backgrounds: the semantic colour at 14 % (dark) or a pale tint (light).
    pub ok_bg: Color32,
    pub info_bg: Color32,
    pub warn_bg: Color32,
    pub crit_bg: Color32,
    pub series_cpu: Color32,
    pub series_mem: Color32,
    pub series_disk: Color32,
    pub series_net: Color32,
    pub series_gpu: Color32,
}

/// `fg` over `bg` at opacity `alpha`, as an opaque colour.
fn mix(fg: Color32, bg: Color32, alpha: f32) -> Color32 {
    let ch = |f: u8, b: u8| (f32::from(f) * alpha + f32::from(b) * (1.0 - alpha)).round() as u8;
    Color32::from_rgb(ch(fg.r(), bg.r()), ch(fg.g(), bg.g()), ch(fg.b(), bg.b()))
}

/// The tokens of the dark or the light theme.
pub fn tokens(dark: bool) -> Tokens {
    let rgb = |hex: u32| Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8);
    if dark {
        let surface = rgb(0x171D24);
        let accent = rgb(0x2DD4BF);
        let (ok, info, warn, crit) = (rgb(0x4ADE80), rgb(0x60A5FA), rgb(0xFBBF24), rgb(0xFB7C7C));
        Tokens {
            bg: rgb(0x0F1419),
            surface,
            surface_alt: rgb(0x1F2731),
            border: rgb(0x2A3441),
            border_strong: rgb(0x66758A),
            text: rgb(0xE6EDF3),
            text_muted: rgb(0x9AA7B4),
            accent,
            on_accent: rgb(0x04201C),
            selection: mix(accent, surface, 0.16),
            hover: mix(rgb(0xE6EDF3), rgb(0x1F2731), 0.08),
            focus_ring: accent,
            ok,
            info,
            warn,
            crit,
            ok_bg: mix(ok, surface, 0.14),
            info_bg: mix(info, surface, 0.14),
            warn_bg: mix(warn, surface, 0.14),
            crit_bg: mix(crit, surface, 0.14),
            series_cpu: rgb(0x2DD4BF),
            series_mem: rgb(0xA78BFA),
            series_disk: rgb(0xF472B6),
            series_net: rgb(0x38BDF8),
            series_gpu: rgb(0xA3E635),
        }
    } else {
        let surface = rgb(0xFFFFFF);
        let accent = rgb(0x0F766E);
        Tokens {
            bg: rgb(0xF7F9FB),
            surface,
            surface_alt: rgb(0xEEF2F6),
            border: rgb(0xD5DCE3),
            border_strong: rgb(0x76828F),
            text: rgb(0x12181F),
            text_muted: rgb(0x5B6875),
            accent,
            on_accent: rgb(0xFFFFFF),
            selection: mix(accent, surface, 0.12),
            hover: mix(rgb(0x12181F), rgb(0xEEF2F6), 0.03),
            focus_ring: accent,
            // The guide's #15803D and #B45309 reach only 4.46:1 on `surface_alt`; these two are
            // the closest shades that reach 4.5:1 there.
            ok: rgb(0x137A38),
            info: rgb(0x1D4ED8),
            warn: rgb(0xAB4D07),
            crit: rgb(0xB91C1C),
            ok_bg: rgb(0xDCFCE7),
            info_bg: rgb(0xDBEAFE),
            warn_bg: rgb(0xFEF3C7),
            crit_bg: rgb(0xFEE2E2),
            series_cpu: rgb(0x0F766E),
            series_mem: rgb(0x6D28D9),
            series_disk: rgb(0xBE185D),
            series_net: rgb(0x0369A1),
            series_gpu: rgb(0x4D7C0F),
        }
    }
}

/// Tokens of the theme currently in use.
pub fn current(ctx: &Context) -> Tokens {
    tokens(ctx.theme() == Theme::Dark)
}

/// WCAG 2.1 contrast ratio between two opaque colours (1.0 to 21.0).
pub fn contrast_ratio(a: Color32, b: Color32) -> f64 {
    fn luminance(c: Color32) -> f64 {
        let lin = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    }
    let (lum_a, lum_b) = (luminance(a), luminance(b));
    let (hi, lo) = if lum_a >= lum_b {
        (lum_a, lum_b)
    } else {
        (lum_b, lum_a)
    };
    (hi + 0.05) / (lo + 0.05)
}

// ---------------------------------------------------------------------------------------------
// Density and text scale
// ---------------------------------------------------------------------------------------------

/// Row height of the tables for an interface mode (no choice yet counts as advanced).
pub fn row_height(mode: Option<UiMode>) -> f32 {
    match mode {
        Some(UiMode::Simple) => ROW_SIMPLE,
        Some(UiMode::Advanced) | None => ROW_ADVANCED,
    }
}

/// A text scale inside the 90 % to 150 % range (a non-finite value means 100 %).
pub fn clamp_scale(scale: f32) -> f32 {
    if scale.is_finite() {
        scale.clamp(SCALE_MIN, SCALE_MAX)
    } else {
        1.0
    }
}

// ---------------------------------------------------------------------------------------------
// Fonts and style
// ---------------------------------------------------------------------------------------------

/// Family of the semi-bold weight (titles, product name).
pub fn semibold_family() -> FontFamily {
    FontFamily::Name(SEMIBOLD.into())
}

/// `text` in the semi-bold weight.
pub fn semibold(text: impl Into<String>) -> RichText {
    RichText::new(text).family(semibold_family())
}

/// Inter (proportional, two weights), Hack (monospace), and the Phosphor icons as a fallback of
/// every family.
pub fn font_definitions() -> FontDefinitions {
    let defaults = FontDefinitions::default();
    let mut fonts = FontDefinitions::empty();
    let hack = defaults
        .font_data
        .get("Hack")
        .expect("egui provides the Hack font with its `default_fonts` feature")
        .clone();
    fonts.font_data.insert("Hack".into(), hack);
    let ubuntu = defaults
        .font_data
        .get("Ubuntu-Light")
        .expect("egui provides Ubuntu-Light with its `default_fonts` feature")
        .clone();
    fonts.font_data.insert("Ubuntu-Light".into(), ubuntu);
    fonts.font_data.insert(
        "Inter-Regular".into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../assets/fonts/Inter-Regular.subset.ttf"
        ))),
    );
    fonts.font_data.insert(
        SEMIBOLD.into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../../assets/fonts/Inter-SemiBold.subset.ttf"
        ))),
    );
    fonts.families.insert(
        FontFamily::Proportional,
        vec!["Inter-Regular".into(), "Ubuntu-Light".into()],
    );
    fonts.families.insert(
        FontFamily::Monospace,
        vec!["Hack".into(), "Ubuntu-Light".into()],
    );
    fonts.families.insert(
        semibold_family(),
        vec![SEMIBOLD.into(), "Ubuntu-Light".into()],
    );
    icons::add_to_fonts(&mut fonts, &[FontFamily::Monospace, semibold_family()]);
    fonts
}

/// Installs the fonts. Call once at start-up (building the fonts again is expensive).
pub fn install_fonts(ctx: &Context) {
    ctx.set_fonts(font_definitions());
}

fn text_styles(scale: f32) -> std::collections::BTreeMap<TextStyle, FontId> {
    let size = |base: f32| (base * scale).max(MIN_TEXT_SIZE);
    [
        (
            TextStyle::Heading,
            FontId::new(size(22.0), semibold_family()),
        ),
        (
            TextStyle::Body,
            FontId::new(size(13.0), FontFamily::Proportional),
        ),
        (
            TextStyle::Button,
            FontId::new(size(13.0), FontFamily::Proportional),
        ),
        (
            TextStyle::Small,
            FontId::new(size(12.0), FontFamily::Proportional),
        ),
        (
            TextStyle::Monospace,
            FontId::new(size(13.0), FontFamily::Monospace),
        ),
    ]
    .into_iter()
    .collect()
}

fn configure_style(style: &mut Style, t: &Tokens, scale: f32) {
    let radius = CornerRadius::same(RADIUS_CONTROL);
    style.text_styles = text_styles(scale);
    style.spacing.item_spacing = Vec2::new(8.0, 4.0);
    style.spacing.button_padding = Vec2::new(8.0, 3.0);
    style.spacing.interact_size = Vec2::new(40.0, TARGET_SIZE);
    style.spacing.window_margin = Margin::same(12);

    let v = &mut style.visuals;
    v.override_text_color = None;
    v.weak_text_color = Some(t.text_muted);
    v.panel_fill = t.bg;
    v.window_fill = t.surface;
    v.window_stroke = Stroke::new(1.0, t.border);
    v.window_corner_radius = CornerRadius::same(RADIUS_CARD);
    v.menu_corner_radius = radius;
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;
    v.faint_bg_color = t.surface;
    v.extreme_bg_color = t.surface;
    v.text_edit_bg_color = Some(t.surface);
    v.hyperlink_color = t.accent;
    v.warn_fg_color = t.warn;
    v.error_fg_color = t.crit;
    v.selection.bg_fill = t.selection;
    v.selection.stroke = Stroke::new(1.0, t.accent);

    let text = Stroke::new(1.0, t.text);
    let hover_fill = t.hover;
    let active_fill = mix(t.accent, t.surface_alt, 0.22);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = t.surface;
    w.noninteractive.weak_bg_fill = t.surface;
    w.noninteractive.bg_stroke = Stroke::new(1.0, t.border);
    w.noninteractive.fg_stroke = text;
    w.noninteractive.corner_radius = radius;
    // `bg_fill` of an idle widget is the rail of sliders and the box of checkboxes.
    w.inactive.bg_fill = t.border;
    w.inactive.weak_bg_fill = t.surface_alt;
    w.inactive.bg_stroke = Stroke::new(1.0, t.border_strong);
    w.inactive.fg_stroke = text;
    w.inactive.corner_radius = radius;
    w.hovered.bg_fill = hover_fill;
    w.hovered.weak_bg_fill = hover_fill;
    w.hovered.bg_stroke = Stroke::new(1.0, t.text_muted);
    w.hovered.fg_stroke = text;
    w.hovered.corner_radius = radius;
    w.active.bg_fill = active_fill;
    w.active.weak_bg_fill = active_fill;
    w.active.bg_stroke = Stroke::new(1.0, t.accent);
    w.active.fg_stroke = text;
    w.active.corner_radius = radius;
    w.open.bg_fill = active_fill;
    w.open.weak_bg_fill = active_fill;
    w.open.bg_stroke = Stroke::new(1.0, t.accent);
    w.open.fg_stroke = text;
    w.open.corner_radius = radius;
}

/// Applies the design tokens, the text scale (clamped to 90 %-150 %) and the theme preference to
/// the context. The fonts are separate ([`install_fonts`]): this one is cheap and can run again
/// whenever a setting changes.
pub fn apply(ctx: &Context, pref: ThemePref, scale: f32) {
    let scale = clamp_scale(scale);
    for (theme, dark) in [(Theme::Dark, true), (Theme::Light, false)] {
        let t = tokens(dark);
        ctx.style_mut_of(theme, |style| configure_style(style, &t, scale));
    }
    ctx.set_theme(match pref {
        ThemePref::System => egui::ThemePreference::System,
        ThemePref::Dark => egui::ThemePreference::Dark,
        ThemePref::Light => egui::ThemePreference::Light,
    });
    ctx.request_repaint();
}

// ---------------------------------------------------------------------------------------------
// Levels and badges
// ---------------------------------------------------------------------------------------------

/// Severity or impact level, as shown to the user: always an icon, a word and a colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Ok,
    Info,
    Warn,
    Crit,
}

impl From<Severity> for Level {
    fn from(s: Severity) -> Self {
        match s {
            Severity::Info => Level::Info,
            Severity::Warning => Level::Warn,
            Severity::Critical => Level::Crit,
        }
    }
}

impl Level {
    /// Phosphor icon: ticked circle, circled "i", triangle, octagon.
    pub fn icon(self) -> &'static str {
        match self {
            Level::Ok => icons::CHECK_CIRCLE,
            Level::Info => icons::INFO,
            Level::Warn => icons::WARNING,
            Level::Crit => icons::WARNING_OCTAGON,
        }
    }

    /// Text and icon colour.
    pub fn color(self, t: &Tokens) -> Color32 {
        match self {
            Level::Ok => t.ok,
            Level::Info => t.info,
            Level::Warn => t.warn,
            Level::Crit => t.crit,
        }
    }

    /// Badge background.
    pub fn bg(self, t: &Tokens) -> Color32 {
        match self {
            Level::Ok => t.ok_bg,
            Level::Info => t.info_bg,
            Level::Warn => t.warn_bg,
            Level::Crit => t.crit_bg,
        }
    }
}

/// Badge: semantic background, icon and word (never the colour alone). Returns the response so
/// that the caller can attach a tooltip.
pub fn badge(ui: &mut Ui, level: Level, text: &str) -> Response {
    let t = current(ui.ctx());
    egui::Frame::new()
        .fill(level.bg(&t))
        .corner_radius(CornerRadius::same(RADIUS_CONTROL))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(format!("{} {text}", level.icon())).color(level.color(&t)),
                )
                .wrap_mode(egui::TextWrapMode::Extend),
            );
        })
        .response
}

/// Button made of a single icon. The tooltip is also its accessible name (screen readers).
pub fn icon_button(ui: &mut Ui, icon: &str, tooltip: &str) -> Response {
    let response = ui.add(
        egui::Button::new(RichText::new(icon).size(16.0))
            .min_size(Vec2::splat(TARGET_SIZE))
            .frame(false),
    );
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, tooltip));
    // The button was named after its glyph: name it after its purpose instead.
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label(tooltip);
    });
    response.on_hover_text(tooltip)
}

// ---------------------------------------------------------------------------------------------
// Chart series
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Series {
    Cpu,
    Memory,
    Disk,
    Network,
    Gpu,
}

/// Line style of a series: the stroke carries the identity when colour cannot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrokeStyle {
    Solid,
    LongDash,
    ShortDash,
    Dotted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeriesStyle {
    pub color: Color32,
    pub stroke: StrokeStyle,
}

/// CPU and memory solid, disk long dashes, network short dashes, GPU dotted.
pub fn series_style(t: &Tokens, series: Series) -> SeriesStyle {
    let (color, stroke) = match series {
        Series::Cpu => (t.series_cpu, StrokeStyle::Solid),
        Series::Memory => (t.series_mem, StrokeStyle::Solid),
        Series::Disk => (t.series_disk, StrokeStyle::LongDash),
        Series::Network => (t.series_net, StrokeStyle::ShortDash),
        Series::Gpu => (t.series_gpu, StrokeStyle::Dotted),
    };
    SeriesStyle { color, stroke }
}

// ---------------------------------------------------------------------------------------------
// Focus ring
// ---------------------------------------------------------------------------------------------

/// Draws the keyboard focus ring (2 px, offset 2 px, `focus_ring`) around the focused widget.
/// egui draws none itself; call once per frame, after the whole interface was laid out.
pub fn paint_focus_ring(ctx: &Context) {
    let Some(id) = ctx.memory(|m| m.focused()) else {
        return;
    };
    let Some(response) = ctx.read_response(id) else {
        return;
    };
    let ppp = ctx.pixels_per_point();
    let rect = response.rect.expand(FOCUS_RING_OFFSET).round_to_pixels(ppp);
    let t = current(ctx);
    ctx.layer_painter(LayerId::new(
        Order::Foreground,
        Id::unique("kernelpulse_focus_ring"),
    ))
    .rect_stroke(
        rect,
        CornerRadius::same(RADIUS_CONTROL + 2),
        Stroke::new(FOCUS_RING_WIDTH, t.focus_ring),
        StrokeKind::Outside,
    );
}
