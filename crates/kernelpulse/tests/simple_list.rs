//! Application list of the simple mode (lot 2, E8): columns that never overlap, headers and
//! sorting, clicks on the whole row, the menu of a row, the preview of the consumption and the
//! access icons.

mod common;

use std::collections::HashMap;

use eframe::Storage as _;
use eframe::egui::accesskit::{Role, SortDirection};
use eframe::egui::{self, Rect};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use kernelpulse::ui::App;
use kernelpulse::ui::simple::app_list::{AppRow, ListSort, build_rows, sort_rows};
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
    let kill = harness
        .query_all_by_role(Role::Button)
        .find(|n| starts_with(n, &format!("Kill {name}")))
        .expect("the Kill button of the row")
        .rect();
    harness
        .query_all_by(|n| matches!(n.role(), Role::Button | Role::Label))
        .map(|n| {
            let node = n.accesskit_node();
            let text = node.label().or_else(|| node.value()).unwrap_or_default();
            (text.to_string(), n.rect())
        })
        .filter(|(_, r)| r.height() < 40.0 && r.y_range().intersection(kill.y_range()).span() > 0.0)
        .filter(|(_, r)| r.min.x <= kill.max.x)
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
        harness.set_size(egui::vec2(width, 1000.0));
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

// ---------------------------------------------------------------------------------------------
// Headers and sorting
// ---------------------------------------------------------------------------------------------

/// In-memory stand-in for the storage eframe hands to the application.
#[derive(Default)]
struct MemStorage(HashMap<String, String>);

impl eframe::Storage for MemStorage {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.to_string(), value);
    }
    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }
    fn flush(&mut self) {}
}

fn rows() -> Vec<AppRow> {
    let snapshot = common::fixture_snapshot();
    build_rows(&snapshot.processes, &snapshot.system, 4_000_000_000)
}

/// Sorts the fixture; the names are shown as they are, and `firefox` is the only signed one.
fn sorted(column: ListColumn, desc: bool) -> Vec<AppRow> {
    sort_rows(rows(), ListSort { column, desc }, |row| {
        (row.name.to_lowercase(), u8::from(row.name != "firefox"))
    })
}

fn names(rows: &[AppRow]) -> Vec<&str> {
    rows.iter().map(|r| r.name.as_str()).collect()
}

/// The applications on screen, from top to bottom.
fn names_on_screen(harness: &Harness<'static, App>) -> Vec<String> {
    let mut shown: Vec<(f32, String)> = harness
        .query_all_by_role(Role::Button)
        .filter(|n| starts_with(n, "Kill "))
        .map(|n| {
            let label = n.accesskit_node().label().unwrap_or_default().to_string();
            let name = label["Kill ".len()..].split(" and its").next();
            (n.rect().min.y, name.unwrap_or_default().to_string())
        })
        .collect();
    shown.sort_by(|a, b| a.0.total_cmp(&b.0));
    shown.into_iter().map(|(_, name)| name).collect()
}

#[test]
fn the_default_order_is_the_impact() {
    let default = ListSort::default();
    assert_eq!((default.column, default.desc), (ListColumn::Impact, true));
    assert_eq!(names(&sorted(ListColumn::Impact, true)), names(&rows()));
}

#[test]
fn equal_rows_are_ordered_by_name_in_both_directions() {
    for desc in [true, false] {
        let rows = sorted(ListColumn::Processes, desc);
        for pair in rows.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            if a.total == b.total {
                assert!(a.name < b.name, "{} then {}, desc {desc}", a.name, b.name);
            } else {
                assert_eq!(a.total > b.total, desc, "{} then {}", a.name, b.name);
            }
        }
    }
    assert_eq!(sorted(ListColumn::Signature, false)[0].name, "firefox");
    assert_eq!(
        sorted(ListColumn::Signature, true)
            .last()
            .expect("rows")
            .name,
        "firefox"
    );
}

#[test]
fn a_header_sorts_and_a_second_click_reverses() {
    let mut harness = run(simple_app());
    assert_eq!(names_on_screen(&harness)[0], "rustc");
    // The order is said, not only drawn.
    harness.get_by_role_and_label(Role::Button, "Impact, descending order");

    harness
        .get_by_role_and_label(Role::Button, "Application")
        .click();
    harness.run();
    let up = harness.get_by_role_and_label(Role::Button, "Application, ascending order");
    assert_eq!(
        up.accesskit_node().sort_direction(),
        Some(SortDirection::Ascending)
    );
    let shown = names_on_screen(&harness);
    let mut expected = shown.clone();
    expected.sort_by_key(|n| n.to_lowercase());
    assert_eq!(shown, expected);
    assert_eq!(shown[0], "avahi-daemon");

    up.click();
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Application, descending order");
    assert_eq!(names_on_screen(&harness)[0], "Xwayland");
}

#[test]
fn a_header_works_with_the_keyboard() {
    let mut harness = run(simple_app());
    harness
        .get_by_role_and_label(Role::Button, "Processes")
        .focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    assert_eq!(
        harness.state().simple.sort,
        ListSort {
            column: ListColumn::Processes,
            desc: true
        }
    );
}

#[test]
fn the_headers_stay_while_the_list_scrolls() {
    let mut harness = run(simple_app());
    let header =
        |h: &Harness<'static, App>| h.get_by_role_and_label(Role::Button, "Application").rect();
    let before = header(&harness);
    let first = names_on_screen(&harness);
    let list = harness
        .get_by_role_and_label(Role::Button, "rustc")
        .rect()
        .center();
    harness.hover_at(list);
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -600.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    });
    harness.run();
    assert_ne!(names_on_screen(&harness), first, "the list scrolled");
    assert_eq!(header(&harness), before);
}

#[test]
fn the_headers_line_up_with_the_cells() {
    let harness = run(simple_app());
    let header = harness
        .get_by_role_and_label(Role::Button, "Impact, descending order")
        .rect();
    let badge = harness
        .query_all_by_label_contains("High")
        .map(|n| n.rect())
        .next()
        .expect("a badge");
    // The text of a badge starts after the margin of its frame.
    assert!(
        (badge.min.x - header.min.x).abs() <= 10.0,
        "{header:?} {badge:?}"
    );
}

#[test]
fn the_order_is_remembered() {
    let mut app = simple_app();
    app.simple.sort = ListSort {
        column: ListColumn::App,
        desc: true,
    };
    let mut storage = MemStorage::default();
    app.save_state(&mut storage);
    let mut restarted = simple_app();
    restarted.restore_state(&storage);
    assert_eq!(restarted.simple.sort, app.simple.sort);

    // Missing, damaged, or a column that cannot be sorted: the default order.
    for text in [
        None,
        Some("{not json"),
        Some(r#"{"column":"Actions","desc":false}"#),
    ] {
        let mut storage = MemStorage::default();
        if let Some(text) = text {
            storage.set_string("kernelpulse.simple_list", text.into());
        }
        let mut app = simple_app();
        app.restore_state(&storage);
        assert_eq!(app.simple.sort, ListSort::default(), "{text:?}");
    }
}
