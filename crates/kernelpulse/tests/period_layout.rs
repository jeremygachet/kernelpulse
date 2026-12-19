//! The list of periods and the overview band at every width and text scale (E10): the band never
//! draws over the controls, in the three views, and the simple mode keeps the Kill button of its
//! list in view.
//!
//! One test: the language is global, so the two languages, and the other checks that read the
//! English texts, are tried one after the other.

mod common;

use eframe::egui::{self, Rect};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};

use kernelpulse::ui::period::Period;
use kernelpulse::ui::{App, Tab};
use kernelpulse_core::config::UiMode;
use kernelpulse_core::lang::Lang;

const NOW: f64 = common::FIXTURE_TS;

fn app(mode: UiMode, tab: Tab, lang: Lang, scale: f32) -> App {
    let mut settings = common::test_settings(None);
    settings.ui_mode = Some(mode);
    settings.language = Some(lang);
    settings.text_scale = scale;
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path());
    app.tab = tab;
    // Chosen, so that the window is the same in every view.
    app.period.choose(Period::Hour);
    app
}

fn overlap(a: Rect, b: Rect) -> bool {
    a.min.x < b.max.x - 0.5
        && b.min.x < a.max.x - 0.5
        && a.min.y < b.max.y - 0.5
        && b.min.y < a.max.y - 0.5
}

/// Checks the controls and the band of the frame last drawn.
fn check(h: &Harness<'static, App>, what: &str, width: f32, lang: Lang) {
    let (list, back, band) = match lang {
        Lang::En => ("Displayed period", "Back to now", "Displayed window:"),
        Lang::Fr => (
            "Période affichée",
            "Revenir à maintenant",
            "Fenêtre affichée",
        ),
    };
    let band = h.get_by_label_contains(band).rect();
    // The dates: "dd/mm hh:mm to dd/mm hh:mm", which the band repeats after its own name.
    let to = match lang {
        Lang::En => " to ",
        Lang::Fr => " à ",
    };
    let dates: Vec<Rect> = h
        .query_all_by_label_contains(to)
        .filter(|n| {
            let label = n.accesskit_node().value();
            label.is_some_and(|l| l.starts_with(|c: char| c.is_ascii_digit()))
        })
        .map(|n| n.rect())
        .collect();
    assert_eq!(dates.len(), 1, "{what}: the dates are shown once");
    let mut controls = vec![h.get_by_label(list).rect(), h.get_by_label(back).rect()];
    controls.extend(dates);
    for rect in controls {
        assert!(
            !overlap(rect, band),
            "{what}: {rect:?} under the band {band:?}"
        );
        assert!(rect.max.x <= width + 0.5, "{what}: {rect:?} is off screen");
    }
    assert!(
        band.max.x <= width + 0.5,
        "{what}: the band is off screen {band:?}"
    );
    assert!(band.width() >= 100.0, "{what}: the band is {band:?}");
}

#[test]
fn the_period_controls_fit_the_window() {
    for lang in [Lang::En, Lang::Fr] {
        for width in [900.0, 1440.0] {
            for scale in [1.0, 1.25, 1.5] {
                for (mode, tab) in [
                    (UiMode::Simple, Tab::Processes),
                    (UiMode::Advanced, Tab::Processes),
                    (UiMode::Advanced, Tab::History),
                ] {
                    let what = format!("{lang:?} {width} px x{scale} {mode:?} {tab:?}");
                    let mut h = common::harness(app(mode, tab, lang, scale));
                    h.set_size(egui::vec2(width, 900.0));
                    h.run();
                    h.run();
                    check(&h, &what, width, lang);
                    if mode == UiMode::Simple {
                        let alerts = h.get_by_label(match lang {
                            Lang::En => "Alerts",
                            Lang::Fr => "Alertes",
                        });
                        let kill = h
                            .query_all_by_label_contains(match lang {
                                Lang::En => "Kill ",
                                Lang::Fr => "Tuer ",
                            })
                            .next()
                            .unwrap_or_else(|| panic!("{what}: no Kill button"));
                        let rect = kill.rect();
                        assert!(
                            rect.max.x <= alerts.rect().min.x && rect.max.x <= width,
                            "{what}: the Kill button {rect:?} is cut"
                        );
                    }
                }
            }
        }
    }
    the_band_grows_with_the_text();
}

/// The band is as tall as the dates it carries.
fn the_band_grows_with_the_text() {
    let height = |scale: f32| {
        let mut h = common::harness(app(UiMode::Advanced, Tab::History, Lang::En, scale));
        h.run();
        h.get_by_label_contains("Displayed window:").rect().height()
    };
    let (normal, large) = (height(1.0), height(1.5));
    assert!((normal - 26.0).abs() < 0.5, "{normal}");
    // The dates written on the band are 12 px at 100 % and 18 px at 150 %.
    assert!((large - 39.0).abs() < 0.5, "{large}");
}
