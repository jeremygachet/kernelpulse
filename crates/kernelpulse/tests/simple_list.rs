//! Application list of the simple mode (lot 2, E8): columns that never overlap, headers and
//! sorting, clicks on the whole row, the menu of a row, the preview of the consumption and the
//! access icons.

mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::Storage as _;
use eframe::egui::accesskit::{Role, SortDirection};
use eframe::egui::{self, Rect};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use kernelpulse::ui::confirm::{ActionRequest, ActionRunner};
use kernelpulse::ui::simple::app_list::{AppRow, ListSort, build_rows, sort_rows};
use kernelpulse::ui::simple::list_layout::{ListColumn, ListLayout};
use kernelpulse::ui::{App, Tab, icons};
use kernelpulse_core::actions::{
    Action, ActionError, Plan, ProcTarget, ProtectedList, Scope, TreeReport, plan,
};
use kernelpulse_core::config::{Os, UiMode};
use kernelpulse_core::history::store::Store;
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{AccessKind, AppAccess, ProcEvent, ProcEventKind, ProcInfo};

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

/// The simple mode in a window of `width`, text at `scale`, in `lang`, the side panel open.
fn narrow_app(lang: Lang, scale: f32, width: f32, card: bool) -> Harness<'static, App> {
    let mut app = simple_app();
    app.settings.write().expect("settings").text_scale = scale;
    app.settings_draft.text_scale = scale;
    app.set_language(Some(lang));
    if card {
        app.simple.selected = Some("cargo".into());
    }
    let mut harness = run(app);
    harness.set_size(egui::vec2(width, 1400.0));
    harness.run();
    harness
}

#[test]
fn the_buttons_of_a_row_stay_out_of_the_side_panel() {
    for (lang, kill, menu, alerts) in [
        (Lang::En, "Kill cargo", "Actions for cargo", "Alerts"),
        (Lang::Fr, "Tuer cargo", "Actions pour cargo", "Alertes"),
    ] {
        for scale in [1.0, 1.25, 1.5] {
            for width in [900.0, 1000.0, 1200.0] {
                for card in [false, true] {
                    let mut harness = narrow_app(lang, scale, width, card);
                    let panel = harness
                        .query_all_by(|n| n.value().is_some_and(|v| v == alerts) || n.label().is_some_and(|l| l == alerts))
                        .map(|n| n.rect().min.x)
                        .fold(f32::MAX, f32::min)
                        // The text of the panel is inset from its edge.
                        - 8.0;
                    let button = |harness: &Harness<'static, App>, prefix: &str| {
                        harness
                            .query_all_by_role(Role::Button)
                            .find(|n| starts_with(n, prefix))
                            .unwrap_or_else(|| panic!("{prefix} on screen"))
                            .rect()
                    };
                    let (kill, menu) = (button(&harness, kill), button(&harness, menu));
                    let case = format!("{lang:?} x{scale}, {width} px, card {card}");
                    assert!(
                        kill.max.x <= panel && menu.max.x <= panel,
                        "{case}: buttons end at {} / {}, the panel starts at {panel}",
                        kill.max.x,
                        menu.max.x
                    );
                    click_at(&mut harness, kill.center(), egui::PointerButton::Primary);
                    assert!(harness.state().pending.is_some(), "{case}: Kill answers");
                }
            }
        }
    }
}

#[test]
fn the_cpu_and_the_memory_fit_beside_the_side_panel_at_900_px() {
    for (lang, cpu, memory) in [(Lang::En, "CPU", "Memory"), (Lang::Fr, "CPU", "Mémoire")] {
        for scale in [1.0, 1.25] {
            let harness = narrow_app(lang, scale, 900.0, false);
            for title in [cpu, memory] {
                assert!(
                    harness
                        .query_all_by_role(Role::Button)
                        .any(|n| starts_with(&n, title)),
                    "{title} is a column at {scale}, {lang:?}"
                );
            }
        }
    }
}

#[test]
fn a_narrow_row_keeps_values_and_drops_the_curves() {
    assert!(ListLayout::new(1400.0, 1.0).curves);
    let narrow = ListLayout::new(500.0, 1.0);
    assert!(!narrow.curves, "{narrow:?}");
    for column in [ListColumn::Cpu, ListColumn::Memory] {
        let range = narrow.range(column).expect("the value stays");
        assert!(range.span() <= 80.0, "{column:?} {range:?}");
    }
}

#[test]
fn the_values_of_the_folded_columns_are_in_the_name_of_the_row() {
    let harness = narrow_app(Lang::En, 1.25, 900.0, false);
    let kill = harness
        .query_all_by_role(Role::Button)
        .find(|n| starts_with(n, "Kill cargo"))
        .expect("the row of cargo")
        .rect();
    let name = harness
        .query_all_by_role(Role::Button)
        .find(|n| {
            starts_with(n, "cargo") && n.rect().y_range().intersection(kill.y_range()).span() > 0.0
        })
        .expect("the name of cargo");
    let described = name.accesskit_node().description().unwrap_or_default();
    for folded in ["Disk: ", "Network: "] {
        assert!(described.contains(folded), "{folded:?} in {described:?}");
    }
    assert!(!described.contains("CPU: "), "{described:?}");
}

#[test]
fn the_order_is_said_when_its_column_is_folded() {
    for (lang, column, word) in [
        (Lang::En, ListColumn::Disk, "Disk"),
        (Lang::Fr, ListColumn::Disk, "Disque"),
    ] {
        let mut app = simple_app();
        app.set_language(Some(lang));
        app.simple.sort = ListSort { column, desc: true };
        let mut harness = run(app);
        harness.set_size(egui::vec2(900.0, 1000.0));
        harness.run();
        assert!(
            harness
                .query_all_by_role(Role::Button)
                .all(|n| !starts_with(&n, word)),
            "{word} is folded at 900 px"
        );
        let said = harness
            .query_all_by_role(Role::Button)
            .filter_map(|n| n.accesskit_node().label().map(|l| l.to_string()))
            .any(|l| l.contains(word) && (l.contains("descending") || l.contains("décroissant")));
        assert!(said, "no header says the list is sorted by {word}");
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
                assert!(
                    a.name.to_lowercase() < b.name.to_lowercase(),
                    "{} then {}, desc {desc}",
                    a.name,
                    b.name
                );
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

/// Two rows that tie on everything but their names: `(raw name, name shown)` each.
fn tied(names: [(&str, &str); 2]) -> (Vec<AppRow>, HashMap<String, String>) {
    let template = rows().remove(0);
    let mut shown = HashMap::new();
    let rows = names
        .into_iter()
        .map(|(raw, display)| {
            shown.insert(raw.to_string(), display.to_lowercase());
            AppRow {
                name: raw.into(),
                instances: 1,
                total: 1,
                ..template.clone()
            }
        })
        .collect();
    (rows, shown)
}

#[test]
fn a_tie_is_broken_by_the_name_shown_in_both_directions() {
    // Sorted by publisher: the identity gives the names shown.
    let (rows, shown) = tied([("b-file", "Alpha"), ("a-file", "Zulu")]);
    for desc in [true, false] {
        let order = sort_rows(
            rows.clone(),
            ListSort {
                column: ListColumn::Signature,
                desc,
            },
            |row| (shown[&row.name].clone(), 0),
        );
        assert_eq!(names(&order), ["b-file", "a-file"], "desc {desc}");
    }
}

#[test]
fn a_tie_ignores_the_case_of_the_name() {
    let (rows, _) = tied([("Zed", "Zed"), ("alpha", "alpha")]);
    for desc in [true, false] {
        let order = sort_rows(
            rows.clone(),
            ListSort {
                column: ListColumn::Processes,
                desc,
            },
            |_| unreachable!("this order does not look at the identities"),
        );
        assert_eq!(names(&order), ["alpha", "Zed"], "desc {desc}");
    }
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
fn a_click_anywhere_in_the_column_header_sorts() {
    let mut harness = run(simple_app());
    harness.set_size(egui::vec2(2000.0, 900.0));
    harness.run();
    let disk = harness.get_by_role_and_label(Role::Button, "Disk").rect();
    let network = harness
        .get_by_role_and_label(Role::Button, "Network")
        .rect();
    // The column runs up to the gap before the next one: the whole width is the target.
    assert!(disk.width() >= 90.0, "{disk:?}");
    for dx in [2.0, 30.0, 60.0, 85.0] {
        harness.state_mut().simple.sort = ListSort::default();
        harness.run();
        click_at(
            &mut harness,
            egui::pos2(disk.min.x + dx, disk.center().y),
            egui::PointerButton::Primary,
        );
        assert_eq!(
            harness.state().simple.sort.column,
            ListColumn::Disk,
            "click {dx} px into the header"
        );
    }
    assert!(disk.max.x <= network.min.x, "the columns do not overlap");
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

// ---------------------------------------------------------------------------------------------
// Clicks and menu
// ---------------------------------------------------------------------------------------------

type PriorityCalls = Arc<Mutex<Vec<(u32, i32)>>>;
type Opened = Arc<Mutex<Vec<PathBuf>>>;

/// Records the priorities and the folders asked for; reaches no real process and opens nothing.
#[derive(Clone, Default)]
struct Recorder {
    priorities: PriorityCalls,
    opened: Opened,
    /// Every process is gone by the time its priority is changed.
    gone: bool,
}

impl ActionRunner for Recorder {
    fn os(&self) -> Os {
        Os::current()
    }
    fn plan(&self, scope: Scope, target: &ProcTarget, procs: &[ProcInfo]) -> Plan {
        plan(scope, target, procs, &ProtectedList::empty(), 4_000_000_000)
    }
    fn run(&self, _: &ActionRequest, _: &[ProcInfo]) -> Result<TreeReport, ActionError> {
        panic!("nothing is stopped without a confirmation")
    }
    fn set_priority(&self, target: &ProcTarget, nice: i32) -> Result<(), ActionError> {
        self.priorities
            .lock()
            .expect("calls")
            .push((target.pid, nice));
        if self.gone {
            Err(ActionError::ProcessGone)
        } else {
            Ok(())
        }
    }
    fn open_location(&self, exe: &Path) -> bool {
        self.opened.lock().expect("calls").push(exe.to_path_buf());
        true
    }
}

fn recorded(mut app: App) -> (Harness<'static, App>, Recorder) {
    let recorder = Recorder::default();
    app.set_action_runner(Box::new(recorder.clone()));
    (run(app), recorder)
}

fn click_at(harness: &mut Harness<'static, App>, pos: egui::Pos2, button: egui::PointerButton) {
    harness.hover_at(pos);
    harness.run();
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    harness.run();
}

/// Points of the row of `name`: on its name, on the line of the publisher, on the count of its
/// processes, on its impact badge.
fn points_of_row(harness: &Harness<'static, App>, name: &str) -> Vec<egui::Pos2> {
    let row = harness.get_by_role_and_label(Role::Button, name).rect();
    let below = |label: &str| {
        let header = harness
            .query_all_by_role(Role::Button)
            .find(|n| starts_with(n, label))
            .expect("a header")
            .rect();
        egui::pos2(header.min.x + 12.0, row.center().y + 8.0)
    };
    vec![
        row.center(),
        egui::pos2(row.min.x + 6.0, row.max.y + 6.0),
        below("Processes"),
        below("Impact"),
    ]
}

#[test]
fn a_click_anywhere_on_the_row_selects_it() {
    let mut harness = run(simple_app());
    for point in points_of_row(&harness, "cargo") {
        harness.state_mut().simple.selected = None;
        harness.run();
        click_at(&mut harness, point, egui::PointerButton::Primary);
        assert_eq!(
            harness.state().simple.selected.as_deref(),
            Some("cargo"),
            "click at {point:?}"
        );
    }
}

#[test]
fn a_right_click_anywhere_on_the_row_opens_the_menu() {
    let mut harness = run(simple_app());
    for point in points_of_row(&harness, "cargo") {
        click_at(&mut harness, point, egui::PointerButton::Secondary);
        harness.get_by_label_contains("Open file location");
        assert_eq!(harness.state().simple.selected, None);
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert!(
            harness
                .query_by_label_contains("Open file location")
                .is_none()
        );
    }
}

/// Opens the menu of `name` with its "..." button, then chooses `entry`.
fn choose(harness: &mut Harness<'static, App>, name: &str, entry: &str) {
    harness
        .get_by_role_and_label(Role::Button, &format!("Actions for {name}"))
        .click();
    harness.run();
    harness.get_by_label_contains(entry).click();
    harness.run();
}

#[test]
fn the_menu_kills_after_the_usual_confirmation() {
    let (mut harness, _) = recorded(simple_app());
    choose(&mut harness, "cargo", &format!("{} Kill", icons::SKULL));
    let pending = harness.state().pending.as_ref().expect("a confirmation");
    assert_eq!(
        (pending.action, pending.scope),
        (Action::Kill, Scope::GroupTree)
    );
    assert_eq!(pending.name, "cargo");
}

/// Counts the stops that reach the runner; nothing real is touched.
#[derive(Clone, Default)]
struct Stops(Arc<Mutex<Vec<String>>>);

impl ActionRunner for Stops {
    fn os(&self) -> Os {
        Os::current()
    }
    fn plan(&self, scope: Scope, target: &ProcTarget, procs: &[ProcInfo]) -> Plan {
        plan(scope, target, procs, &ProtectedList::empty(), 4_000_000_000)
    }
    fn run(&self, request: &ActionRequest, _: &[ProcInfo]) -> Result<TreeReport, ActionError> {
        self.0
            .lock()
            .expect("calls")
            .push(request.target.name.clone());
        Err(ActionError::Failed("recorded".into()))
    }
}

fn key_event(harness: &mut Harness<'static, App>, key: egui::Key, repeat: bool) {
    harness.event(egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat,
        modifiers: egui::Modifiers::NONE,
    });
    harness.step();
}

#[test]
fn a_held_enter_on_the_kill_entry_never_kills() {
    let stops = Stops::default();
    let mut app = simple_app();
    app.set_action_runner(Box::new(stops.clone()));
    let mut harness = run(app);
    harness
        .get_by_role_and_label(Role::Button, "Actions for cargo")
        .focus();
    harness.run();
    key_event(&mut harness, egui::Key::Enter, false);
    harness.run();
    // Tab to the Kill entry of the menu, press Enter and keep it down.
    key_event(&mut harness, egui::Key::Tab, false);
    harness.run();
    key_event(&mut harness, egui::Key::Enter, false);
    assert!(
        harness.state().pending.is_some(),
        "the sequence must reach the Kill entry"
    );
    for _ in 0..6 {
        key_event(&mut harness, egui::Key::Enter, true);
    }
    harness.run();
    assert!(
        stops.0.lock().expect("calls").is_empty(),
        "the confirmation must be answered on purpose: {:?}",
        stops.0.lock().expect("calls")
    );
}

#[test]
fn an_enter_in_the_first_frame_of_the_confirmation_does_not_confirm() {
    let stops = Stops::default();
    let mut app = simple_app();
    app.set_action_runner(Box::new(stops.clone()));
    let mut harness = run(app);
    harness.state_mut().pending = Some(kernelpulse::ui::PendingAction::new(
        960,
        "cargo",
        0,
        Action::Kill,
        Scope::GroupTree,
    ));
    key_event(&mut harness, egui::Key::Enter, false);
    assert!(stops.0.lock().expect("calls").is_empty());
}

#[test]
fn the_confirmation_of_a_kill_opens_on_cancel() {
    let (mut harness, _) = recorded(simple_app());
    choose(&mut harness, "cargo", &format!("{} Kill", icons::SKULL));
    harness.run();
    assert!(harness.state().pending.is_some());
    let focused = harness
        .get_by_role_and_label(Role::Button, "Cancel")
        .accesskit_node()
        .is_focused();
    assert!(focused, "the safe answer is the one under the keyboard");
}

#[test]
fn tab_reaches_every_program_of_a_long_list() {
    let programs = rows().len();
    assert!(programs > 20, "the fixture has a long list");
    let mut harness = run(simple_app());
    harness.set_size(egui::vec2(900.0, 560.0));
    harness.run();
    let mut reached = std::collections::BTreeSet::new();
    for _ in 0..programs * 4 + 80 {
        key_event(&mut harness, egui::Key::Tab, false);
        harness.run();
        for node in harness.query_all_by(|n| n.is_focused()) {
            if let Some(label) = node
                .accesskit_node()
                .label()
                .filter(|l| l.starts_with("Kill "))
            {
                reached.insert(label.to_string());
            }
        }
    }
    assert_eq!(reached.len(), programs, "{reached:?}");
}

#[test]
fn the_menu_button_works_with_the_keyboard() {
    let mut harness = run(simple_app());
    harness
        .get_by_role_and_label(Role::Button, "Actions for cargo")
        .focus();
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
    harness.get_by_label_contains("Open file location");
}

#[test]
fn the_menu_shows_the_details() {
    let mut harness = run(simple_app());
    choose(&mut harness, "cargo", "Details…");
    assert_eq!(harness.state().simple.selected.as_deref(), Some("cargo"));
}

#[test]
fn the_priority_reaches_every_instance() {
    let (mut harness, recorder) = recorded(simple_app());
    harness.set_size(egui::vec2(1440.0, 1600.0));
    harness.run();
    let AppRow { name, mut pids, .. } = rows()
        .into_iter()
        .find(|r| r.instances > 1)
        .expect("a program with several instances");
    choose(&mut harness, &name, "Priority");
    harness.get_by_label("Lower").click();
    harness.run();
    let mut calls = recorder.priorities.lock().expect("calls").clone();
    calls.sort_unstable();
    pids.sort_unstable();
    let expected: Vec<(u32, i32)> = pids.into_iter().map(|pid| (pid, 10)).collect();
    assert_eq!(calls, expected);
    harness.get_by_label_contains(&format!("Priority of {name}: lower"));
}

/// Opens the priority menu of cargo, lets `change` alter what the system reports, then picks
/// "Lower". Returns what the recorder was asked and what the status bar says.
fn lower_cargo_after(
    recorder: Recorder,
    change: impl FnOnce(&mut Vec<ProcInfo>),
) -> (Vec<(u32, i32)>, (String, bool)) {
    let mut app = simple_app();
    app.set_action_runner(Box::new(recorder.clone()));
    let mut harness = run(app);
    harness.set_size(egui::vec2(1440.0, 1000.0));
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Actions for cargo")
        .click();
    harness.run();
    harness.get_by_label_contains("Priority").click();
    harness.run();
    change(
        &mut harness
            .state()
            .collector
            .shared
            .lock()
            .expect("shared")
            .snapshot
            .processes,
    );
    harness.get_by_label("Lower").click();
    harness.run();
    let calls = recorder.priorities.lock().expect("calls").clone();
    let (text, is_error, _) = harness.state().status.clone().expect("a message");
    (calls, (text, is_error))
}

#[test]
fn the_priority_of_a_program_that_ended_is_not_reported_as_changed() {
    let (calls, (text, is_error)) = lower_cargo_after(Recorder::default(), |processes| {
        processes.retain(|p| p.name != "cargo");
    });
    assert!(calls.is_empty(), "{calls:?}");
    assert!(is_error && text.contains("has ended"), "{text:?}");
    let (calls, (text, is_error)) = lower_cargo_after(
        Recorder {
            gone: true,
            ..Default::default()
        },
        |_| {},
    );
    assert!(!calls.is_empty());
    assert!(is_error && text.contains("has ended"), "{text:?}");
}

#[test]
fn a_reused_pid_never_gets_the_priority() {
    let (calls, (text, _)) = lower_cargo_after(Recorder::default(), |processes| {
        for p in processes.iter_mut().filter(|p| p.name == "cargo") {
            p.start_time += 1;
        }
    });
    assert!(calls.is_empty(), "{calls:?}");
    assert!(text.contains("has ended"), "{text:?}");
}

#[test]
fn the_file_location_is_opened_by_its_full_path() {
    let (mut harness, recorder) = recorded(simple_app());
    let exe = rows()
        .into_iter()
        .find(|r| r.name == "cargo")
        .and_then(|r| r.exe)
        .expect("the fixture gives the path of cargo");
    choose(&mut harness, "cargo", "Open file location");
    assert_eq!(
        *recorder.opened.lock().expect("calls"),
        [PathBuf::from(exe)]
    );
}

#[test]
fn an_unavailable_entry_is_greyed_and_says_why() {
    let app = simple_app();
    {
        let mut shared = app.collector.shared.lock().expect("shared");
        for p in &mut shared.snapshot.processes {
            if p.name == "cargo" {
                p.exe = None;
            }
        }
    }
    let (mut harness, recorder) = recorded(app);
    harness
        .get_by_role_and_label(Role::Button, "Actions for cargo")
        .click();
    harness.run();
    {
        let entry = harness.get_by_label_contains("Open file location");
        assert!(entry.accesskit_node().is_disabled());
        assert!(
            entry.accesskit_node().description().is_some(),
            "the reason is read too"
        );
        entry.click();
    }
    harness.run();
    assert!(recorder.opened.lock().expect("calls").is_empty());
}

#[test]
fn the_list_does_not_move_under_an_open_menu() {
    let mut harness = run(simple_app());
    harness
        .get_by_role_and_label(Role::Button, "Actions for cargo")
        .click();
    harness.run();
    let before = names_on_screen(&harness);
    {
        let mut shared = harness.state().collector.shared.lock().expect("shared");
        shared.snapshot.system.ts += 1.0;
        for p in &mut shared.snapshot.processes {
            p.cpu = if p.name == "cargo" { 700.0 } else { 0.0 };
        }
    }
    harness.run();
    assert_eq!(names_on_screen(&harness), before);
    harness.key_press(egui::Key::Escape);
    harness.run();
    harness.run();
    assert_eq!(names_on_screen(&harness)[0], "cargo");
}

#[test]
fn the_events_of_a_program_are_listed() {
    let db_path = common::temp_db_path();
    {
        let mut store = Store::open(&db_path).expect("temporary database");
        let event = |name: &str, kind| ProcEvent {
            ts: common::FIXTURE_TS - 600.0,
            pid: 960,
            name: name.into(),
            kind,
            lifetime: 0.0,
            cmd: String::new(),
            parent: String::new(),
        };
        store
            .record_events(&[
                event("cargo", ProcEventKind::Started),
                event("other", ProcEventKind::Exited),
            ])
            .expect("events");
    }
    let app = common::test_app_with_db(db_path.clone());
    app.settings.write().expect("settings").ui_mode = Some(UiMode::Simple);
    let mut harness = run(app);
    choose(&mut harness, "cargo", "Events…");
    harness.get_by_label("Events of cargo");
    for _ in 0..500 {
        if harness
            .query_by_label_contains("Reading the history")
            .is_none()
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        harness.run();
    }
    harness.get_by_label_contains("Started");
    assert!(harness.query_by_label_contains("Stopped").is_none());
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Events of cargo").is_none());
    drop(harness);
    for suffix in ["", "-wal", "-shm"] {
        let mut name = db_path.clone().into_os_string();
        name.push(suffix);
        let _ = std::fs::remove_file(name);
    }
}

/// The Events window belongs to the list: leaving the list closes it, and it does not come
/// back, with lines that went stale, when the list is shown again.
#[test]
fn the_events_window_is_closed_by_leaving_the_list() {
    for other in [Tab::Settings, Tab::Ai] {
        let app = common::test_app(None);
        app.settings.write().expect("settings").ui_mode = Some(UiMode::Simple);
        let mut harness = run(app);
        choose(&mut harness, "cargo", "Events…");
        harness.get_by_label("Events of cargo");

        harness.state_mut().tab = other;
        harness.run();
        assert!(harness.query_by_label("Events of cargo").is_none());
        harness.state_mut().tab = Tab::Processes;
        harness.run();
        harness.run();
        assert!(
            harness.query_by_label("Events of cargo").is_none(),
            "the window came back after {other:?}"
        );
    }
}

#[test]
fn a_start_seen_live_and_recorded_later_is_listed_once() {
    let db_path = common::temp_db_path();
    {
        let mut store = Store::open(&db_path).expect("temporary database");
        // The same start, as the history and as the interface (a missed snapshot) timed it.
        store
            .record_events(&[ProcEvent {
                ts: common::FIXTURE_TS - 400.0,
                pid: 960,
                name: "cargo".into(),
                kind: ProcEventKind::Started,
                lifetime: 0.0,
                cmd: String::new(),
                parent: String::new(),
            }])
            .expect("events");
    }
    let app = common::test_app_with_db(db_path.clone());
    app.settings.write().expect("settings").ui_mode = Some(UiMode::Simple);
    app.collector
        .shared
        .lock()
        .expect("shared")
        .history
        .events
        .push_back(ProcEvent {
            ts: common::FIXTURE_TS - 100.0,
            pid: 960,
            name: "cargo".into(),
            kind: ProcEventKind::Started,
            lifetime: 0.0,
            cmd: String::new(),
            parent: String::new(),
        });
    let mut harness = run(app);
    choose(&mut harness, "cargo", "Events…");
    for _ in 0..500 {
        if harness
            .query_by_label_contains("Reading the history")
            .is_none()
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        harness.run();
    }
    assert_eq!(
        harness.query_all_by_label_contains("Started").count(),
        1,
        "one start happened"
    );
    drop(harness);
    for suffix in ["", "-wal", "-shm"] {
        let mut name = db_path.clone().into_os_string();
        name.push(suffix);
        let _ = std::fs::remove_file(name);
    }
}

// ---------------------------------------------------------------------------------------------
// Preview of the consumption
// ---------------------------------------------------------------------------------------------

/// Every text or accessible name on screen that starts with `prefix`.
fn labels(harness: &Harness<'static, App>, prefix: &str) -> Vec<String> {
    harness
        .query_all_by_role(Role::Label)
        .filter_map(|n| n.value())
        .filter(|text| text.starts_with(prefix))
        .collect()
}

#[test]
fn the_current_values_are_shown_and_a_high_one_is_said() {
    let mut harness = run(simple_app());
    harness.set_size(egui::vec2(1600.0, 900.0));
    harness.run();
    let cpu = labels(&harness, "CPU: ");
    assert!(
        cpu.iter().any(|l| l.ends_with(" (high)")),
        "rustc compiles: {cpu:?}"
    );
    assert!(cpu.iter().any(|l| !l.ends_with(" (high)")), "{cpu:?}");
    assert!(!labels(&harness, "Memory: ").is_empty());
    assert!(!labels(&harness, "Disk: ").is_empty());
}

/// Every text the last frame painted, with whether it was cut short with an ellipsis.
fn painted_texts(harness: &Harness<'static, App>) -> Vec<(String, bool)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(String, bool)>) {
        match shape {
            egui::Shape::Text(text) => {
                out.push((text.galley.text().to_string(), text.galley.elided))
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in &harness.output().shapes {
        walk(&clipped.shape, &mut out);
    }
    out
}

#[test]
fn a_high_value_is_never_cut_short() {
    // The wide window shows every column; the narrower ones keep the card open beside the list,
    // where the value-only columns of the disk and the memory are the tightest.
    let widths = [2600.0, 1000.0, 1100.0, 1200.0, 1300.0, 1400.0, 1500.0];
    for scale in [1.0, 1.25, 1.5] {
        for (lang, disk, memory) in [(Lang::En, "123.4", "20.4"), (Lang::Fr, "123,4", "20,4")] {
            for width in widths {
                let app = simple_app();
                {
                    let mut settings = app.settings.write().expect("settings");
                    settings.text_scale = scale;
                    settings.language = Some(lang);
                }
                let mut app = app;
                app.settings_draft.text_scale = scale;
                app.set_language(Some(lang));
                {
                    let mut shared = app.collector.shared.lock().expect("shared");
                    // 1,020.4 MiB is the longest memory figure, and 10 % of a small machine.
                    shared.snapshot.system.mem_total = 4 * 1_073_741_824;
                    for p in &mut shared.snapshot.processes {
                        if p.name == "cargo" {
                            p.read_bps = 123.4 * 1_048_576.0;
                            p.write_bps = 0.0;
                            p.mem = 1_070_000_000;
                        }
                    }
                }
                app.simple.sort = ListSort {
                    column: ListColumn::Disk,
                    desc: true,
                };
                app.simple.selected = Some("cargo".into());
                let mut harness = run(app);
                harness.set_size(egui::vec2(width, 1000.0));
                harness.run();
                let shown = painted_texts(&harness);
                for value in [disk, memory] {
                    let cut: Vec<_> = shown
                        .iter()
                        .filter(|(text, elided)| *elided && text.contains(value))
                        .collect();
                    assert!(
                        cut.is_empty(),
                        "{value} cut at {scale}, {lang:?}, {width} px: {cut:?}"
                    );
                    if width == 2600.0 {
                        assert!(
                            shown.iter().any(|(text, _)| text.contains(value)),
                            "{value} is painted at {scale}, {lang:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn the_network_is_a_number_of_connections_or_not_measured() {
    let app = simple_app();
    let shared = app.collector.shared.clone();
    let mut harness = run(app);
    harness.set_size(egui::vec2(1600.0, 900.0));
    harness.run();
    assert!(!labels(&harness, "Network: not measured").is_empty());
    {
        let mut shared = shared.lock().expect("shared");
        let pid = shared
            .snapshot
            .processes
            .iter()
            .find(|p| p.name == "cargo")
            .expect("cargo")
            .pid;
        shared.snapshot.extras.connections = Some([(pid, 12)].into());
        shared.snapshot.system.ts += 1.0;
    }
    harness.run();
    harness.get_by_label("12 connections");
    assert!(labels(&harness, "Network: not measured").is_empty());
    assert!(!labels(&harness, "0 connections").is_empty());
}

#[test]
fn programs_without_a_measure_are_last_in_both_directions() {
    for desc in [true, false] {
        let mut list = rows();
        for (i, row) in list.iter_mut().enumerate() {
            row.connections = (i % 2 == 0).then_some(i as u32);
        }
        let sort = ListSort {
            column: ListColumn::Network,
            desc,
        };
        let list = sort_rows(list, sort, |_| Default::default());
        let measured = list.iter().take_while(|r| r.connections.is_some()).count();
        assert!(list[measured..].iter().all(|r| r.connections.is_none()));
        let values: Vec<_> = list[..measured].iter().map(|r| r.connections).collect();
        assert!(
            values
                .windows(2)
                .all(|v| if desc { v[0] >= v[1] } else { v[0] <= v[1] })
        );
    }
}

#[test]
fn the_resources_can_be_sorted() {
    for (column, value) in [
        (
            ListColumn::Cpu,
            (|r: &AppRow| f64::from(r.cpu_pct)) as fn(&AppRow) -> f64,
        ),
        (ListColumn::Memory, |r| r.mem_bytes as f64),
        (ListColumn::Disk, |r| r.disk_bps),
    ] {
        let values: Vec<f64> = sorted(column, true).iter().map(value).collect();
        assert!(values.windows(2).all(|v| v[0] >= v[1]), "{column:?}");
        assert!(values.first() > values.last(), "{column:?}");
    }
}

// ---------------------------------------------------------------------------------------------
// Access icons
// ---------------------------------------------------------------------------------------------

fn access(app: &str, kind: AccessKind, stopped: Option<f64>) -> AppAccess {
    AppAccess {
        app: app.into(),
        kind,
        last_start: Some(common::FIXTURE_TS - 90_000.0),
        last_stop: stopped,
        in_use: stopped.is_none(),
    }
}

fn with_access(records: Option<Vec<AppAccess>>) -> Harness<'static, App> {
    let app = simple_app();
    app.collector
        .shared
        .lock()
        .expect("shared")
        .snapshot
        .extras
        .access = records;
    run(app)
}

#[test]
fn an_access_is_shown_while_it_lasts_and_for_a_day() {
    let now = common::FIXTURE_TS;
    let harness = with_access(Some(vec![
        access("/usr/bin/cargo", AccessKind::Camera, None),
        access("/usr/bin/cargo", AccessKind::Microphone, Some(now - 3600.0)),
        access("/usr/bin/cargo", AccessKind::Location, Some(now - 90_000.0)),
    ]));
    assert_eq!(labels(&harness, "Camera: in use since ").len(), 1);
    assert_eq!(labels(&harness, "Microphone: last used ").len(), 1);
    assert!(labels(&harness, "Location").is_empty(), "older than a day");
}

#[test]
fn an_access_whose_end_is_unknown_says_so() {
    let now = common::FIXTURE_TS;
    let harness = with_access(Some(vec![AppAccess {
        last_start: Some(now - 3600.0),
        in_use: false,
        ..access("/usr/bin/cargo", AccessKind::Camera, None)
    }]));
    let said = labels(&harness, "Camera: ");
    assert_eq!(said.len(), 1);
    assert!(said[0].starts_with("Camera: started "), "{said:?}");
    assert!(said[0].ends_with(", end unknown"), "{said:?}");
}

/// What the header of the applications says about the accesses.
fn access_note(harness: &Harness<'static, App>) -> String {
    harness
        .get_by_role_and_label(Role::Button, "Application")
        .accesskit_node()
        .description()
        .expect("a description")
}

#[test]
fn an_access_belongs_to_the_full_path_not_to_the_name() {
    let harness = with_access(Some(vec![access("/tmp/cargo", AccessKind::Camera, None)]));
    assert!(labels(&harness, "Camera").is_empty());
}

#[test]
fn nothing_is_said_without_a_source() {
    let harness = with_access(None);
    for word in ["Camera", "Microphone", "Location", "No access"] {
        assert!(labels(&harness, word).is_empty(), "{word}");
    }
    assert!(access_note(&harness).contains("not measured"));
    // Measured, and nothing seen: that is not "no access" either.
    let note = access_note(&with_access(Some(Vec::new())));
    assert!(note.contains("may be missing"), "{note}");
}
