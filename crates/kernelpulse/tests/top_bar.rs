//! The top bar stays usable when the window is too narrow for one row: the tabs then take a
//! second one.

mod common;

use eframe::egui::{Pos2, Rect, accesskit::Role, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use kernelpulse::ui::tour::anchor::last_rect;
use kernelpulse::ui::tour::steps;
use kernelpulse::ui::{App, Tab, icons};
use kernelpulse_core::config::UiMode;
use kernelpulse_core::lang::Lang;

fn harness(mode: UiMode, lang: Lang, scale: f32, width: f32) -> Harness<'static, App> {
    let app = common::test_app(None);
    {
        let mut settings = app.settings.write().unwrap();
        settings.text_scale = scale;
        settings.language = Some(lang);
        settings.ui_mode = Some(mode);
    }
    let mut h = common::harness(app);
    h.set_size(vec2(width, 560.0));
    frames(&mut h, 6);
    h
}

fn frames(h: &mut Harness<'static, App>, n: usize) {
    for _ in 0..n {
        h.step();
    }
}

/// The tabs of `mode`, in the order of the bar.
fn tabs(mode: UiMode, lang: Lang) -> Vec<(Tab, String)> {
    let pick = |en: &str, fr: &str| match lang {
        Lang::En => en.to_string(),
        Lang::Fr => fr.to_string(),
    };
    let ai = (Tab::Ai, pick("AI analysis", "Analyse IA"));
    let settings = (Tab::Settings, pick("Settings", "Paramètres"));
    match mode {
        UiMode::Simple => vec![(Tab::Processes, pick("Home", "Accueil")), ai, settings],
        UiMode::Advanced => vec![
            (Tab::Processes, pick("Processes", "Processus")),
            (Tab::Problems, pick("Problems", "Problèmes")),
            (Tab::History, pick("History", "Historique")),
            (Tab::Diagnostic, format!("{} Diagnostic", icons::HEARTBEAT)),
            ai,
            settings,
        ],
    }
}

/// Where the tab `label` of the bar is (a screen can repeat its words further down).
fn tab_rect(h: &Harness<'static, App>, label: &str) -> Rect {
    h.query_all_by_label(label)
        .map(|n| n.rect())
        .min_by(|a, b| a.min.y.total_cmp(&b.min.y))
        .unwrap_or_else(|| panic!("no tab {label:?}"))
}

fn help_rect(h: &Harness<'static, App>, lang: Lang) -> Rect {
    let word = match lang {
        Lang::En => "Help",
        Lang::Fr => "Aide",
    };
    let label = format!("{} {word}", icons::QUESTION);
    h.get_by_role_and_label(Role::Button, &label).rect()
}

/// A real click: the pointer is moved, pressed and released at `pos`.
fn click_at(h: &mut Harness<'static, App>, pos: Pos2) {
    h.hover_at(pos);
    h.step();
    h.drag_at(pos);
    h.step();
    h.drop_at(pos);
    frames(h, 2);
}

fn every_tab_opens(mode: UiMode, lang: Lang, scale: f32, width: f32) {
    let what = format!("{mode:?} {lang:?}, scale {scale}, {width} px");
    let mut h = harness(mode, lang, scale, width);
    let tabs = tabs(mode, lang);
    // From the last to the first: each click has to change the tab.
    for (tab, label) in tabs.iter().rev() {
        let rect = tab_rect(&h, label);
        let help = help_rect(&h, lang);
        assert!(!rect.intersects(help), "{what}: {label} is under the menus");
        assert!(
            rect.min.x >= 0.0 && rect.max.x <= width,
            "{what}: {label} is cut"
        );
        click_at(&mut h, rect.center());
        assert_eq!(h.state().tab, *tab, "{what}: a click on {label}");
    }
}

#[test]
fn every_tab_opens_with_a_click_in_a_narrow_window() {
    for lang in [Lang::En, Lang::Fr] {
        for scale in [1.0, 1.5] {
            for width in [900.0, 1000.0] {
                every_tab_opens(UiMode::Advanced, lang, scale, width);
                every_tab_opens(UiMode::Simple, lang, scale, width);
            }
        }
        every_tab_opens(UiMode::Simple, lang, 1.0, 640.0);
    }
}

#[test]
fn one_row_is_enough_in_the_window_as_it_opens() {
    for mode in [UiMode::Simple, UiMode::Advanced] {
        for lang in [Lang::En, Lang::Fr] {
            // The width `main.rs` gives the window.
            let h = harness(mode, lang, 1.0, 1360.0);
            let last = tab_rect(&h, &tabs(mode, lang).last().unwrap().1);
            let help = help_rect(&h, lang);
            assert!((last.center().y - help.center().y).abs() < 4.0, "{mode:?}");
            assert!(last.max.x <= help.min.x, "{mode:?} {lang:?}");
        }
    }
}

/// Around the width where the bar changes, it settles: it never goes back and forth.
#[test]
fn the_rows_do_not_flicker_at_the_limit() {
    for mode in [UiMode::Simple, UiMode::Advanced] {
        for lang in [Lang::En, Lang::Fr] {
            let mut h = harness(mode, lang, 1.0, 2000.0);
            let label = tabs(mode, lang).last().unwrap().1.clone();
            let need = tab_rect(&h, &label).max.x + 2000.0 - help_rect(&h, lang).min.x;
            let (mut one, mut two) = (0, 0);
            // Quarter pixels, 12 px on each side of the limit.
            let sweep = (-48..=48).map(|i| need + i as f32 * 0.25);
            for width in sweep.clone().chain(sweep.rev()) {
                h.set_size(vec2(width, 560.0));
                frames(&mut h, 3);
                let settled = tab_rect(&h, &label);
                for _ in 0..3 {
                    h.step();
                    assert_eq!(
                        tab_rect(&h, &label),
                        settled,
                        "{mode:?} {lang:?}: the bar moves at {width} px (limit {need})"
                    );
                }
                let help = help_rect(&h, lang);
                assert!(
                    !settled.intersects(help),
                    "{mode:?} {lang:?}: overlap at {width} px"
                );
                if settled.min.y > help.max.y - 4.0 {
                    two += 1;
                } else {
                    one += 1;
                }
            }
            assert!(
                one > 0 && two > 0,
                "the sweep crosses the limit: {one}, {two}"
            );
        }
    }
}

#[test]
fn the_tour_points_at_the_right_controls_on_two_rows() {
    for lang in [Lang::En, Lang::Fr] {
        let mut h = harness(UiMode::Advanced, lang, 1.0, 900.0);
        h.state_mut().start_guided_tour();
        frames(&mut h, 4);
        let welcome = last_rect(&h.ctx, steps::ANCHOR_WELCOME).expect("the selectors");
        for label in ["Simple", "FR", "EN"] {
            assert!(
                welcome.contains(tab_rect(&h, label).center()),
                "{lang:?}: {label} is outside {welcome:?}"
            );
        }
        let help = last_rect(&h.ctx, steps::ANCHOR_HELP).expect("the Help menu");
        assert!(help.contains(help_rect(&h, lang).center()), "{lang:?}");
        for (_, label) in tabs(UiMode::Advanced, lang) {
            let tab = tab_rect(&h, &label).center();
            assert!(
                !welcome.contains(tab) && !help.contains(tab),
                "{lang:?}: {label} is inside an anchor"
            );
        }
    }
}
