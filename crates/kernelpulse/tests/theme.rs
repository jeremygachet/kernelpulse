//! Tests of the design system (docs/DESIGN-GUIDE.md): tokens, contrast, fonts, icons, gauges,
//! focus and density.

mod common;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use eframe::egui::{self, Color32, Key, TextStyle, Theme, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use kernelpulse::ui::theme::{self, Level, Series, StrokeStyle, Tokens};
use kernelpulse::ui::{self, PendingAction, Tab, widgets};
use kernelpulse_core::actions::{Action, Scope};
use kernelpulse_core::analyzer::Severity;
use kernelpulse_core::config::{Settings, ThemePref, UiMode};

// ---------------------------------------------------------------------------------------------
// Contrast
// ---------------------------------------------------------------------------------------------

/// Minimum contrast of text (WCAG AA, normal size).
const TEXT_MIN: f64 = 4.5;
/// Minimum contrast of graphical elements and useful borders (WCAG AA, non-text).
const GRAPHIC_MIN: f64 = 3.0;

fn check(failures: &mut Vec<String>, theme: &str, what: &str, fg: Color32, bg: Color32, min: f64) {
    let ratio = theme::contrast_ratio(fg, bg);
    if ratio < min {
        failures.push(format!("{theme}: {what} is {ratio:.2}:1, needs {min}:1"));
    }
}

fn check_theme(name: &str, t: &Tokens, failures: &mut Vec<String>) {
    let surfaces = [
        ("bg", t.bg),
        ("surface", t.surface),
        ("surface_alt", t.surface_alt),
    ];

    // Text on every surface.
    let texts = [
        ("text", t.text),
        ("text_muted", t.text_muted),
        ("accent", t.accent),
        ("ok", t.ok),
        ("info", t.info),
        ("warn", t.warn),
        ("crit", t.crit),
    ];
    for (tn, tc) in texts {
        for (sn, sc) in surfaces {
            check(
                failures,
                name,
                &format!("{tn} text on {sn}"),
                tc,
                sc,
                TEXT_MIN,
            );
        }
    }
    check(
        failures,
        name,
        "on_accent on accent",
        t.on_accent,
        t.accent,
        TEXT_MIN,
    );

    // Text on the selected-row fill, and the selection bar against it.
    check(
        failures,
        name,
        "text on selection",
        t.text,
        t.selection,
        TEXT_MIN,
    );
    check(
        failures,
        name,
        "text_muted on selection",
        t.text_muted,
        t.selection,
        TEXT_MIN,
    );
    // Every text colour on the selected-row fill and on the hover fill of controls.
    for (fname, fill) in [("selection", t.selection), ("hover", t.hover)] {
        for (tn, tc) in texts {
            check(
                failures,
                name,
                &format!("{tn} text on {fname}"),
                tc,
                fill,
                TEXT_MIN,
            );
        }
    }
    check(
        failures,
        name,
        "accent bar on selection",
        t.accent,
        t.selection,
        GRAPHIC_MIN,
    );

    // Badges: semantic text on its own tinted background.
    for (ln, fg, bg) in [
        ("ok", t.ok, t.ok_bg),
        ("info", t.info, t.info_bg),
        ("warn", t.warn, t.warn_bg),
        ("crit", t.crit, t.crit_bg),
    ] {
        check(
            failures,
            name,
            &format!("{ln} badge text on its background"),
            fg,
            bg,
            TEXT_MIN,
        );
    }

    // Graphical elements and useful borders (`border` itself is a decorative separator, exempt
    // from WCAG 1.4.11; the outline of controls is `border_strong`).
    for (sn, sc) in surfaces {
        check(
            failures,
            name,
            &format!("border_strong on {sn}"),
            t.border_strong,
            sc,
            GRAPHIC_MIN,
        );
        check(
            failures,
            name,
            &format!("focus_ring on {sn}"),
            t.focus_ring,
            sc,
            GRAPHIC_MIN,
        );
        for (series, color) in [
            ("series_cpu", t.series_cpu),
            ("series_mem", t.series_mem),
            ("series_disk", t.series_disk),
            ("series_net", t.series_net),
            ("series_gpu", t.series_gpu),
        ] {
            check(
                failures,
                name,
                &format!("{series} on {sn}"),
                color,
                sc,
                GRAPHIC_MIN,
            );
        }
    }
}

#[test]
fn contrast_ratios_meet_targets() {
    // The WCAG formula itself: black on white is 21:1, a colour on itself 1:1.
    assert!((theme::contrast_ratio(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
    assert!((theme::contrast_ratio(Color32::GRAY, Color32::GRAY) - 1.0).abs() < 0.001);

    let mut failures = Vec::new();
    check_theme("dark", &theme::tokens(true), &mut failures);
    check_theme("light", &theme::tokens(false), &mut failures);
    assert!(
        failures.is_empty(),
        "contrast failures:\n{}",
        failures.join("\n")
    );
}

// ---------------------------------------------------------------------------------------------
// No hard-coded colours
// ---------------------------------------------------------------------------------------------

/// Lines of `src` that choose a colour by value instead of taking a token.
fn hardcoded_colors(src: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (n, line) in src.lines().enumerate() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        let mut rest = line;
        while let Some(at) = rest.find("Color32::") {
            rest = &rest[at + "Color32::".len()..];
            let ident: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            // `TRANSPARENT` is "no colour", not a colour choice.
            if ident != "TRANSPARENT" {
                found.push(format!("line {}: Color32::{ident}", n + 1));
            }
        }
        for banned in ["Rgba::", "Hsva", "hex_color!", "Color32 {"] {
            if line.contains(banned) {
                found.push(format!("line {}: {banned}", n + 1));
            }
        }
    }
    found
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read the ui directory") {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn no_hardcoded_colors_outside_theme() {
    // The scanner itself.
    assert_eq!(
        hardcoded_colors("let c = Color32::from_rgb(1, 2, 3);").len(),
        1
    );
    assert_eq!(
        hardcoded_colors("let c = Color32::RED; let d = Color32::from_gray(9);").len(),
        2
    );
    assert_eq!(
        hardcoded_colors("let c = Color32::from_rgba_unmultiplied(1, 2, 3, 4);").len(),
        1
    );
    assert!(hardcoded_colors("let c = Color32::TRANSPARENT;").is_empty());
    assert!(hardcoded_colors("// Color32::RED in a comment").is_empty());

    let ui_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("ui");
    let mut files = Vec::new();
    rust_files(&ui_dir, &mut files);
    assert!(files.len() > 10, "the ui directory was not found");
    let mut offences = Vec::new();
    for file in files {
        if file.file_name().is_some_and(|n| n == "theme.rs") {
            continue;
        }
        let src = std::fs::read_to_string(&file).expect("read a source file");
        for o in hardcoded_colors(&src) {
            offences.push(format!("{}: {o}", file.display()));
        }
    }
    assert!(
        offences.is_empty(),
        "hard-coded colours outside theme.rs:\n{}",
        offences.join("\n")
    );
}

// ---------------------------------------------------------------------------------------------
// Fonts and glyphs
// ---------------------------------------------------------------------------------------------

const ACCENTED: &str = "éèêàùçôîœ";

fn screen_harness(tab: Tab, theme: ThemePref) -> Harness<'static, ui::App> {
    let mut app = common::test_app(Some(theme));
    app.tab = tab;
    common::harness(app)
}

#[test]
fn no_missing_glyphs() {
    // The harness panics on a missing glyph (default policy): reaching the end is the assertion.
    for theme in [ThemePref::Dark, ThemePref::Light] {
        for tab in [
            Tab::Processes,
            Tab::Problems,
            Tab::History,
            Tab::Diagnostic,
            Tab::Ai,
            Tab::Settings,
        ] {
            let mut harness = screen_harness(tab, theme);
            harness.run();
        }

        // Details panel, tree layout and a filter made of French accents.
        let mut app = common::test_app(Some(theme));
        app.selected = Some(801);
        app.tree = true;
        let mut harness = common::harness(app);
        harness.run();
        harness.state_mut().filter = ACCENTED.to_string();
        harness.run();

        // Confirmation window.
        let mut app = common::test_app(Some(theme));
        app.pending = Some(PendingAction::new(
            801,
            "firefox",
            1_699_990_801,
            Action::Kill,
            Scope::Single,
        ));
        let mut harness = common::harness(app);
        harness.run();

        // Every font family the theme defines can draw the accents and the icons.
        let mut harness = Harness::builder()
            .with_context_setup(move |ctx| ui::init_context(ctx, theme, 1.0))
            .build_ui(|ui| {
                ui.label(ACCENTED);
                ui.monospace(ACCENTED);
                ui.label(theme::semibold(format!("{ACCENTED} {}", ui::icons::GEAR)));
                ui.heading(ACCENTED);
                ui.label(format!(
                    "{} {} « » — … ’ œ",
                    ui::icons::CHECK_CIRCLE,
                    ui::icons::X
                ));
            });
        harness.run();
    }
}

#[test]
fn inter_subset_is_small() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .join("fonts");
    let regular = std::fs::metadata(dir.join("Inter-Regular.subset.ttf")).expect("Inter regular");
    let semibold =
        std::fs::metadata(dir.join("Inter-SemiBold.subset.ttf")).expect("Inter semibold");
    let total = regular.len() + semibold.len();
    assert!(
        total < 220 * 1024,
        "the two Inter files weigh {total} bytes, expected < 220 KiB"
    );
    assert!(
        dir.join("OFL-Inter.txt").exists(),
        "the Inter licence is missing"
    );
}

// ---------------------------------------------------------------------------------------------
// Theme and text size
// ---------------------------------------------------------------------------------------------

#[test]
fn theme_follows_system_by_default() {
    assert_eq!(Settings::default().theme, ThemePref::System);

    let mut harness = common::harness(common::test_app(Some(ThemePref::System)));
    for (system, dark) in [(Theme::Light, false), (Theme::Dark, true)] {
        harness.input_mut().system_theme = Some(system);
        harness.run();
        assert_eq!(harness.ctx.theme(), system);
        assert_eq!(
            harness.ctx.global_style().visuals.panel_fill,
            theme::tokens(dark).bg,
            "the panels do not use the {system:?} background token"
        );
    }
}

#[test]
fn text_scale_is_clamped() {
    assert_eq!(theme::clamp_scale(0.1), 0.9);
    assert_eq!(theme::clamp_scale(9.0), 1.5);
    assert_eq!(theme::clamp_scale(1.2), 1.2);
    assert_eq!(theme::clamp_scale(f32::NAN), 1.0);

    let ctx = egui::Context::default();
    theme::apply(&ctx, ThemePref::Dark, 1.0);
    let body = ctx.style_of(Theme::Dark).text_styles[&TextStyle::Body].size;
    theme::apply(&ctx, ThemePref::Dark, 9.0);
    let big = ctx.style_of(Theme::Dark).text_styles[&TextStyle::Body].size;
    theme::apply(&ctx, ThemePref::Dark, 0.1);
    let small_style = ctx.style_of(Theme::Dark);
    let small = small_style.text_styles[&TextStyle::Body].size;
    assert!(
        (big - body * 1.5).abs() < 0.01,
        "text scale above 150 % was not clamped"
    );
    assert!(
        small >= 12.0,
        "body text went below the 12 px minimum: {small}"
    );
    assert!(small_style.text_styles.values().all(|f| f.size >= 12.0));
}

#[test]
fn settings_tab_offers_theme_and_text_size() {
    let mut harness = screen_harness(Tab::Settings, ThemePref::Dark);
    harness.run();
    harness.get_by_label("System");
    harness.get_by_label("Light");
    harness.get_by_label("Dark");
    // The slider and its value field both carry the label.
    assert!(harness.query_all_by_label_contains("Text size").count() >= 1);
}

// ---------------------------------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------------------------------

#[test]
fn icon_button_exposes_accessible_label() {
    let clicked = Rc::new(Cell::new(false));
    let seen = clicked.clone();
    let mut harness = Harness::builder()
        .with_context_setup(|ctx| ui::init_context(ctx, ThemePref::Dark, 1.0))
        .build_ui(move |ui| {
            if theme::icon_button(ui, ui::icons::X, "Close the panel").clicked() {
                seen.set(true);
            }
        });
    harness.run();
    // The accessible name is the tooltip, not the icon glyph.
    harness.get_by_label("Close the panel").click();
    harness.run();
    assert!(
        clicked.get(),
        "the icon button did not react to its accessible node"
    );
}

#[test]
fn badge_shows_icon_and_word() {
    let mut harness = Harness::builder()
        .with_context_setup(|ctx| ui::init_context(ctx, ThemePref::Light, 1.0))
        .with_theme(Theme::Light)
        .build_ui(|ui| {
            theme::badge(ui, Level::Warn, "Warning");
            theme::badge(ui, Level::Crit, "Critical");
            theme::badge(ui, Level::Ok, "Low");
            theme::badge(ui, Level::Info, "Info");
        });
    harness.run();
    for (level, word) in [
        (Level::Warn, "Warning"),
        (Level::Crit, "Critical"),
        (Level::Ok, "Low"),
        (Level::Info, "Info"),
    ] {
        let label = format!("{} {word}", level.icon());
        harness.get_by_label(&label);
    }
    // Four different icons: the level is never carried by the colour alone.
    let icons: Vec<&str> = [Level::Ok, Level::Info, Level::Warn, Level::Crit]
        .iter()
        .map(|l| l.icon())
        .collect();
    for (i, a) in icons.iter().enumerate() {
        for b in &icons[i + 1..] {
            assert_ne!(a, b);
        }
    }
}

#[test]
fn badge_returns_a_response_for_tooltips() {
    let hovered = Rc::new(Cell::new(false));
    let seen = hovered.clone();
    let mut harness = Harness::builder()
        .with_context_setup(|ctx| ui::init_context(ctx, ThemePref::Dark, 1.0))
        .build_ui(move |ui| {
            let r = theme::badge(ui, Level::Ok, "Verified");
            seen.set(r.rect.is_positive());
            r.on_hover_text("The signature does not guarantee harmlessness");
        });
    harness.run();
    assert!(hovered.get());
}

#[test]
fn levels_come_from_severities() {
    assert_eq!(Level::from(Severity::Info), Level::Info);
    assert_eq!(Level::from(Severity::Warning), Level::Warn);
    assert_eq!(Level::from(Severity::Critical), Level::Crit);
}

#[test]
fn series_styles_are_distinct_without_colour() {
    for dark in [true, false] {
        let t = theme::tokens(dark);
        let all = [
            Series::Cpu,
            Series::Memory,
            Series::Disk,
            Series::Network,
            Series::Gpu,
        ];
        let strokes: Vec<StrokeStyle> = all
            .iter()
            .map(|s| theme::series_style(&t, *s).stroke)
            .collect();
        assert_eq!(strokes[0], StrokeStyle::Solid, "CPU is solid");
        assert_eq!(strokes[1], StrokeStyle::Solid, "memory is solid");
        assert_eq!(strokes[2], StrokeStyle::LongDash, "disk uses long dashes");
        assert_eq!(
            strokes[3],
            StrokeStyle::ShortDash,
            "network uses short dashes"
        );
        assert_eq!(strokes[4], StrokeStyle::Dotted, "GPU is dotted");

        // Two series sharing a stroke (CPU and memory) must differ by colour; every other pair
        // differs by stroke.
        for i in 0..all.len() {
            for j in (i + 1)..all.len() {
                let (a, b) = (
                    theme::series_style(&t, all[i]),
                    theme::series_style(&t, all[j]),
                );
                assert!(
                    a.stroke != b.stroke || a.color != b.color,
                    "{:?} and {:?} cannot be told apart",
                    all[i],
                    all[j]
                );
            }
        }
    }
}

#[test]
fn meter_value_is_right_of_bar() {
    let rects = Rc::new(Cell::new(None));
    let out = rects.clone();
    let mut harness = Harness::builder()
        .with_size(Vec2::new(480.0, 80.0))
        .with_context_setup(|ctx| ui::init_context(ctx, ThemePref::Dark, 1.0))
        .build_ui(move |ui| {
            out.set(Some(widgets::meter(
                ui,
                "CPU",
                0.93,
                "93.0%".to_string(),
                200.0,
            )));
        });
    harness.run();
    let r = rects.get().expect("the meter was not laid out");
    assert!(
        r.value.min.x >= r.bar.max.x,
        "the value starts at x = {} but the bar ends at x = {}",
        r.value.min.x,
        r.bar.max.x
    );
    assert!(r.value.width() > 0.0 && r.bar.width() > 150.0);
    // Same line: the rectangles overlap vertically.
    assert!(r.value.min.y < r.bar.max.y && r.bar.min.y < r.value.max.y);
    assert!(
        (r.bar.height() - 8.0).abs() < 0.5,
        "the bar is {} px tall, expected 8",
        r.bar.height()
    );
    // The value is written once, as a label.
    harness.get_by_label_contains("93.0%");
}

#[test]
fn usage_levels_follow_thresholds() {
    assert_eq!(widgets::usage_level(0.10), Level::Ok);
    assert_eq!(widgets::usage_level(0.49), Level::Ok);
    assert_eq!(widgets::usage_level(0.50), Level::Warn);
    assert_eq!(widgets::usage_level(0.80), Level::Warn);
    assert_eq!(widgets::usage_level(0.81), Level::Crit);
}

// ---------------------------------------------------------------------------------------------
// Density, selection, focus
// ---------------------------------------------------------------------------------------------

/// Vertical distance between two consecutive rows. Advanced: the PID cells of the table (sorted
/// by CPU, descending: `rustc` 961 then `cargo` 960). Simple: the names of the two heaviest
/// applications of the list (`rustc`, then `cargo`).
fn row_pitch(mode: Option<UiMode>) -> f32 {
    let app = common::test_app(None);
    app.settings.write().expect("settings lock").ui_mode = mode;
    let mut harness = common::harness(app);
    harness.run();
    let (first, second) = if mode == Some(UiMode::Simple) {
        ("rustc", "cargo")
    } else {
        ("961", "960")
    };
    let first = harness.get_by_label(first).rect().center().y;
    let second = harness.get_by_label(second).rect().center().y;
    second - first
}

#[test]
fn row_heights_follow_density() {
    assert_eq!(theme::ROW_ADVANCED, 20.0);
    assert_eq!(theme::ROW_SIMPLE, 44.0);
    assert_eq!(theme::row_height(Some(UiMode::Advanced)), 20.0);
    assert_eq!(theme::row_height(None), 20.0);
    assert_eq!(theme::row_height(Some(UiMode::Simple)), 44.0);

    let advanced = row_pitch(Some(UiMode::Advanced));
    let simple = row_pitch(Some(UiMode::Simple));
    assert!(
        advanced >= 20.0,
        "advanced rows are {advanced} px apart, expected at least 20"
    );
    assert!(
        (simple - advanced - 24.0).abs() < 0.5,
        "simple rows ({simple}) must be exactly 24 px taller than advanced rows ({advanced})"
    );
}

/// Whether a run of `min_width` pixels of exactly `color` starts in `x_range` on the row `y`.
fn has_run(
    img: &image::RgbaImage,
    y: u32,
    x_range: std::ops::Range<u32>,
    color: Color32,
    min_width: u32,
) -> bool {
    let mut run = 0;
    for x in x_range {
        let p = img.get_pixel(x, y);
        if p.0 == [color.r(), color.g(), color.b(), 255] {
            run += 1;
            if run >= min_width {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

#[test]
fn selected_row_has_left_bar() {
    let mut app = common::test_app(None);
    app.selected = Some(801);
    let mut harness = common::harness(app);
    harness.run();
    let accent = theme::tokens(true).accent;
    let img = harness.render().expect("render");

    let selected_y = harness.get_by_label("801").rect().center().y as u32;
    let other_y = harness.get_by_label("961").rect().center().y as u32;
    assert!(
        has_run(
            &img,
            selected_y,
            0..80,
            accent,
            theme::SELECTION_BAR_WIDTH as u32
        ),
        "no {} px accent bar at the left of the selected row",
        theme::SELECTION_BAR_WIDTH
    );
    assert!(
        !has_run(&img, other_y, 0..80, accent, 1),
        "an unselected row has an accent bar"
    );
}

#[test]
fn tab_moves_focus_and_focus_ring_is_visible() {
    let mut harness = Harness::builder()
        .with_size(Vec2::new(320.0, 120.0))
        .with_render_cursor(false)
        .with_context_setup(|ctx| ui::init_context(ctx, ThemePref::Dark, 1.0))
        .build_ui(|ui| {
            ui.add_space(24.0);
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                let _ = ui.button("First");
                let _ = ui.button("Second");
            });
            theme::paint_focus_ring(ui.ctx());
        });
    harness.run();
    let ring = theme::tokens(true).focus_ring;
    // Pixel in the middle of the top edge of the ring: 2 px offset, 2 px wide, so 3 px above the
    // widget.
    let probe = |harness: &mut Harness<'_>, label: &str| {
        let rect = harness.get_by_label(label).rect();
        let img = harness.render().expect("render");
        let x = rect.center().x as u32;
        let y = ((rect.min.y - theme::FOCUS_RING_OFFSET).round() - 1.0) as u32;
        img.get_pixel(x, y).0 == [ring.r(), ring.g(), ring.b(), 255]
    };
    assert!(
        !probe(&mut harness, "First"),
        "a focus ring is drawn before any focus"
    );

    harness.key_press(Key::Tab);
    harness.run();
    assert!(
        harness.get_by_label("First").is_focused(),
        "Tab did not focus the first button"
    );
    assert!(
        probe(&mut harness, "First"),
        "no focus ring around the focused button"
    );

    harness.key_press(Key::Tab);
    harness.run();
    assert!(
        harness.get_by_label("Second").is_focused(),
        "Tab did not move the focus"
    );
    assert!(!harness.get_by_label("First").is_focused());
    assert!(
        probe(&mut harness, "Second"),
        "the focus ring did not follow the focus"
    );
    assert!(
        !probe(&mut harness, "First"),
        "the focus ring stayed on the first button"
    );
}

#[test]
fn fonts_cover_cyrillic_and_greek_names() {
    let fonts = theme::font_definitions();
    let mut found = false;
    for family in [
        egui::FontFamily::Proportional,
        egui::FontFamily::Monospace,
        theme::semibold_family(),
    ] {
        let names = &fonts.families[&family];
        found = names.iter().any(|n| n == "Ubuntu-Light");
        assert!(found, "{family:?} lacks the Ubuntu-Light fallback");
    }
    assert!(found);

    // Cyrillic, Greek and accented names render without the missing-glyph panic.
    let mut harness = Harness::builder()
        .with_context_setup(|ctx| ui::init_context(ctx, ThemePref::Dark, 1.0))
        .build_ui(|ui| {
            ui.label("Привет мир Ελληνικά");
            ui.monospace("/home/пользователь/Ελλάδα");
        });
    harness.run();
}
