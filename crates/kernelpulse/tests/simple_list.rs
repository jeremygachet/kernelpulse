//! Application list of the simple mode (lot 2, E8): columns that never overlap, headers and
//! sorting, clicks on the whole row, the menu of a row, the preview of the consumption and the
//! access icons.

mod common;

use eframe::egui::{self, Rect, accesskit::Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use kernelpulse::ui::App;
use kernelpulse::ui::simple::list_layout::{ListColumn, ListLayout};
use kernelpulse_core::config::UiMode;

fn simple_app() -> App {
    let app = common::test_app(None);
    app.settings.write().expect("settings").ui_mode = Some(UiMode::Simple);
    app
}

fn run(app: App) -> Harness<'static, App> {
    let mut harness = common::harness(app);
    harness.run();
    harness
}

// ---------------------------------------------------------------------------------------------
// Columns
// ---------------------------------------------------------------------------------------------

#[test]
fn cells_never_overlap_at_any_width() {
    for scale in [0.9, 1.0, 1.5] {
        for width in 400..=1600 {
            let width = width as f32;
            let layout = ListLayout::new(width, scale);
            let cells = layout.cells();
            assert_eq!(cells.first().map(|c| c.0), Some(ListColumn::App));
            assert_eq!(cells.last().map(|c| c.0), Some(ListColumn::Actions));
            for pair in cells.windows(2) {
                assert!(
                    pair[0].1.max <= pair[1].1.min,
                    "{:?} covers {:?} at {width} px, scale {scale}",
                    pair[0],
                    pair[1]
                );
            }
            let end = cells.last().expect("a cell").1.max;
            assert!(
                (end - width).abs() < 0.01,
                "the buttons end at {end}, not at the right edge {width}"
            );
        }
    }
}

#[test]
fn a_tiny_row_stays_inside_its_width() {
    for width in [0.0, 1.0, 40.0, 100.0, 200.0, 300.0] {
        for (column, range) in ListLayout::new(width, 1.5).cells() {
            assert!(
                range.min >= 0.0 && range.max <= width + 0.01,
                "{column:?} {range:?} out of {width}"
            );
        }
    }
}

#[test]
fn the_description_goes_first_then_the_words_of_the_badges_then_the_name() {
    let app_width = |l: &ListLayout| l.range(ListColumn::App).expect("name").span();
    let wide = ListLayout::new(1600.0, 1.0);
    assert!(wide.range(ListColumn::Description).is_some() && !wide.compact);
    let full_name = app_width(&wide);

    let mut lost_description = None;
    let mut lost_words = None;
    let mut short_name = None;
    for width in (400..=1600).rev() {
        let layout = ListLayout::new(width as f32, 1.0);
        if layout.range(ListColumn::Description).is_none() {
            lost_description.get_or_insert(width);
        }
        if layout.compact {
            lost_words.get_or_insert(width);
        }
        if app_width(&layout) < full_name - 0.01 {
            short_name.get_or_insert(width);
        }
    }
    let order = [lost_description, lost_words, short_name].map(|w| w.expect("reached"));
    assert!(order[0] > order[1] && order[1] > order[2], "{order:?}");
}

/// Every piece of the row of `name` on screen: texts and buttons.
fn pieces_of_row(harness: &Harness<'static, App>, name: &str) -> Vec<(String, Rect)> {
    let y = harness
        .get_by_role_and_label(Role::Button, name)
        .rect()
        .center()
        .y;
    let list_right = harness
        .query_all_by_role(Role::Button)
        .filter(|n| starts_with(n, "Kill "))
        .map(|n| n.rect().max.x)
        .fold(0.0, f32::max);
    harness
        .query_all_by(|n| matches!(n.accesskit_node().role(), Role::Button | Role::Label))
        .map(|n| {
            let node = n.accesskit_node();
            let text = node.label().or_else(|| node.value()).unwrap_or_default();
            (text.to_string(), n.rect())
        })
        .filter(|(_, r)| r.height() < 40.0 && r.y_range().contains(y) && r.max.x <= list_right)
        .collect()
}

fn starts_with(node: &egui_kittest::Node<'_>, prefix: &str) -> bool {
    node.accesskit_node()
        .label()
        .is_some_and(|l| l.starts_with(prefix))
}

#[test]
fn nothing_overlaps_in_the_smallest_window_with_the_side_panel() {
    for (width, scale) in [(900.0, 1.0), (900.0, 1.5), (1000.0, 1.0), (1200.0, 1.0)] {
        let mut app = simple_app();
        app.settings.write().expect("settings").text_scale = scale;
        app.settings_draft.text_scale = scale;
        app.simple.selected = Some("rustc".into());
        let mut harness = run(app);
        harness.set_size(egui::vec2(width, 700.0));
        harness.run();
        let pieces = pieces_of_row(&harness, "cargo");
        assert!(pieces.len() >= 4, "{width}: {pieces:?}");
        for (i, (a, ra)) in pieces.iter().enumerate() {
            for (b, rb) in &pieces[i + 1..] {
                let common = ra.intersect(*rb);
                assert!(
                    common.width() < 0.5 || common.height() < 0.5,
                    "{a:?} {ra:?} and {b:?} {rb:?} overlap in a {width} px window, scale {scale}"
                );
            }
        }
    }
}

#[test]
fn a_badge_without_its_word_still_says_it() {
    let mut harness = run(simple_app());
    harness.set_size(egui::vec2(900.0, 700.0));
    harness.run();
    let high = harness
        .query_all_by_label("High")
        .map(|n| n.rect().width())
        .next()
        .expect("the impact of rustc is announced");
    assert!(high < 40.0, "only the icon is drawn, not {high} px of text");
}
