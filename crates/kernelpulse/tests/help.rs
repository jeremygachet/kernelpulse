//! The help system (U1): topic catalog, contextual "?" icon, Help panel (F1), the single table
//! of keyboard shortcuts, the Help menu, and the inertness of all of it.
//!
//! Reference screenshots live in `tests/snapshots/<os>/` (re-record with
//! `UPDATE_SNAPSHOTS=true cargo test --test help`); the Windows ones are recorded by T26.

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use eframe::egui::{self, Key, Modifiers, OutputCommand, accesskit::Role};
use egui_kittest::kittest::Queryable;
use egui_kittest::{Harness, SnapshotOptions};
use kernelpulse::i18n::{self, en, fr};
use kernelpulse::ui::help::shortcuts::{self, ShortcutAction, ShortcutScope};
use kernelpulse::ui::help::{self, DOC_URL, GeneralTopic, HelpTopic};
use kernelpulse::ui::{self, App, Tab, icons};
use kernelpulse_core::actions::Action;
use kernelpulse_core::config::{ThemePref, UiMode};
use kernelpulse_core::lang::Lang;

/// Every snapshot builds its own wgpu device; rendering them one at a time keeps the Vulkan
/// loader stable (same reason as in `ui_snapshots.rs`).
static RENDER_LOCK: Mutex<()> = Mutex::new(());

const HELP_DOMAINS: [&str; 5] = ["help", "help_table", "help_settings", "help_simple", "tour"];

fn app_in(lang: Lang, theme: ThemePref, mode: UiMode) -> App {
    let mut settings = common::test_settings(Some(theme));
    settings.language = Some(lang);
    settings.ui_mode = Some(mode);
    App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path())
}

fn advanced_app() -> App {
    app_in(Lang::En, ThemePref::Dark, UiMode::Advanced)
}

fn menu_label() -> String {
    format!("{} Help", icons::QUESTION)
}

/// Runs the harness one frame at a time and appends every command it emitted to `seen`.
fn settle(h: &mut Harness<'static, App>, seen: &mut Vec<OutputCommand>) {
    for _ in 0..4 {
        h.step();
        seen.extend(h.output().platform_output.commands.iter().cloned());
    }
}

fn open_urls(commands: &[OutputCommand]) -> Vec<String> {
    commands
        .iter()
        .filter_map(|c| match c {
            OutputCommand::OpenUrl(open) => Some(open.url.clone()),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Catalog
// ---------------------------------------------------------------------------------------------

#[test]
fn every_topic_has_fr_and_en_text() {
    let topics = HelpTopic::all();
    assert!(
        topics.len() >= 9,
        "the nine pages of the panel are topics, got {}",
        topics.len()
    );
    for topic in topics {
        let keys = topic.keys();
        for lang in [Lang::En, Lang::Fr] {
            for key in [keys.title, keys.body] {
                let text = i18n::lookup(lang, key);
                assert!(
                    text.is_some_and(|t| !t.trim().is_empty()),
                    "{topic:?}: key {key} has no {lang:?} text"
                );
            }
        }
    }
}

#[test]
fn help_catalogs_have_same_keys_en_fr() {
    fn keys_of(domains: i18n::Domains, name: &str) -> BTreeSet<&'static str> {
        domains
            .iter()
            .filter(|(domain, _)| *domain == name)
            .flat_map(|(_, entries)| entries.iter().map(|(k, _)| *k))
            .collect()
    }
    for name in HELP_DOMAINS {
        assert!(
            en::DOMAINS.iter().any(|(d, _)| *d == name),
            "English domain {name} is not declared"
        );
        assert!(
            fr::DOMAINS.iter().any(|(d, _)| *d == name),
            "French domain {name} is not declared"
        );
        assert_eq!(
            keys_of(en::DOMAINS, name),
            keys_of(fr::DOMAINS, name),
            "domain {name}: English and French keys differ"
        );
    }
    assert!(
        !keys_of(en::DOMAINS, "help").is_empty(),
        "the help catalog is empty"
    );
}

#[test]
fn help_texts_have_no_process_data() {
    // Placeholders of the help texts: only the analyzer thresholds, never process data.
    const ALLOWED: [&str; 13] = [
        "topic",
        "cpu_pct",
        "cpu_secs",
        "mem_warn",
        "mem_crit",
        "leak_mib",
        "leak_mins",
        "io_mib",
        "io_secs",
        "stuck_secs",
        "crash_count",
        "crash_secs",
        "children",
    ];
    let names: Vec<String> = common::fixture_snapshot()
        .processes
        .iter()
        .map(|p| p.name.clone())
        .collect();
    for (lang, domains) in [(Lang::En, en::DOMAINS), (Lang::Fr, fr::DOMAINS)] {
        for (domain, entries) in domains {
            if !HELP_DOMAINS.contains(domain) {
                continue;
            }
            for (key, text) in *entries {
                let mut rest = *text;
                while let Some(open) = rest.find('{') {
                    let after = &rest[open + 1..];
                    let close = after.find('}').expect("unterminated placeholder");
                    let name = &after[..close];
                    assert!(
                        ALLOWED.contains(&name),
                        "{lang:?} {key}: placeholder {{{name}}} is not a threshold"
                    );
                    rest = &after[close + 1..];
                }
                for word in text.split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_') {
                    assert!(
                        !names.iter().any(|n| n == word),
                        "{lang:?} {key}: mentions the process name {word:?}"
                    );
                }
            }
        }
    }
    // The help code never reads a snapshot, a process or a command line.
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("ui")
        .join("help");
    let mut files = Vec::new();
    rust_files(&dir, &mut files);
    assert!(files.len() >= 8, "the help directory was not scanned");
    for file in files {
        let src = std::fs::read_to_string(&file).expect("read a help source");
        for banned in [
            "ProcInfo",
            "Snapshot",
            "snapshot",
            ".cmd",
            "reqwest",
            "TcpStream",
            "Command::new",
        ] {
            assert!(
                !src.contains(banned),
                "{} mentions {banned}: help must not touch process data, the network or commands",
                file.display()
            );
        }
    }
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read a directory") {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn search_filters_pages_case_insensitively() {
    i18n::set_lang(Lang::En);
    assert_eq!(help::search_pages("").len(), GeneralTopic::ALL.len());
    assert_eq!(help::search_pages("   ").len(), GeneralTopic::ALL.len());
    let lower = help::search_pages("zombie");
    assert!(!lower.is_empty(), "the glossary explains zombies");
    assert_eq!(lower, help::search_pages("ZOMBIE"));
    assert_eq!(lower, help::search_pages("ZoMbIe"));
    assert!(lower.contains(&GeneralTopic::Glossary));
    assert!(lower.len() < GeneralTopic::ALL.len(), "the filter filters");
    // Titles are searched too.
    assert!(help::search_pages("GETTING STARTED").contains(&GeneralTopic::GettingStarted));
    assert!(help::search_pages("no such words anywhere xyzzy").is_empty());
    // And so is the French text, in French.
    i18n::set_lang(Lang::Fr);
    assert!(help::search_pages("ANTIVIRUS").contains(&GeneralTopic::NotAntivirus));
    i18n::set_lang(Lang::En);
}

#[test]
fn search_box_narrows_the_page_list() {
    let mut h = common::harness(advanced_app());
    h.run();
    h.key_press(Key::F1);
    h.run();
    h.get_by_role_and_label(Role::Button, "Glossary");
    h.get_by_role_and_label(Role::Button, "Getting started");
    h.state_mut().help.search = "GLOSSARY".to_string();
    h.run();
    h.get_by_role_and_label(Role::Button, "Glossary");
    assert!(
        h.query_by_role_and_label(Role::Button, "Getting started")
            .is_none()
    );
}

// ---------------------------------------------------------------------------------------------
// Contextual icon
// ---------------------------------------------------------------------------------------------

fn icon_harness() -> Harness<'static, App> {
    Harness::builder()
        .with_context_setup(|ctx| ui::init_context(ctx, ThemePref::Dark, 1.0))
        .build_ui_state(
            |ui, app: &mut App| {
                i18n::set_lang(Lang::En);
                ui.horizontal(|ui| {
                    ui.label("Some control");
                    help::help_icon(ui, HelpTopic::General(GeneralTopic::Glossary));
                });
                help::show(app, ui.ctx());
            },
            advanced_app(),
        )
}

const ICON_TIP: &str = "Help: Glossary";

#[test]
fn help_icon_tooltip_shows_on_hover_and_focus() {
    // Hover.
    let mut h = icon_harness();
    h.run();
    assert!(
        h.query_by_role_and_label(Role::Label, ICON_TIP).is_none(),
        "the tooltip is shown without hover or focus"
    );
    h.get_by_role_and_label(Role::Button, ICON_TIP).hover();
    for _ in 0..8 {
        h.run();
    }
    h.get_by_role_and_label(Role::Label, ICON_TIP);

    // Keyboard focus, no pointer.
    let mut h = icon_harness();
    h.run();
    h.key_press(Key::Tab);
    h.run();
    h.run();
    assert!(
        h.get_by_role_and_label(Role::Button, ICON_TIP).is_focused(),
        "Tab did not reach the help icon"
    );
    h.get_by_role_and_label(Role::Label, ICON_TIP);
}

#[test]
fn help_icon_click_opens_topic() {
    let mut h = icon_harness();
    h.run();
    assert!(!h.state().help.open);
    h.get_by_role_and_label(Role::Button, ICON_TIP).click();
    h.run();
    h.run();
    let state = h.state();
    assert!(state.help.open, "the click did not open the panel");
    assert_eq!(state.help.topic, HelpTopic::General(GeneralTopic::Glossary));
    h.get_by_label("Help");
}

// ---------------------------------------------------------------------------------------------
// Panel
// ---------------------------------------------------------------------------------------------

#[test]
fn f1_opens_panel() {
    for mode in [UiMode::Advanced, UiMode::Simple] {
        let mut h = common::harness(app_in(Lang::En, ThemePref::Dark, mode));
        h.run();
        assert!(!h.state().help.open);
        assert!(h.query_by_label("Getting started").is_none());
        h.key_press(Key::F1);
        h.run();
        assert!(h.state().help.open, "F1 did not open the panel in {mode:?}");
        h.get_by_role_and_label(Role::Button, "Getting started");
    }
}

#[test]
fn help_panel_lists_the_nine_pages() {
    let mut h = common::harness(advanced_app());
    h.run();
    h.key_press(Key::F1);
    h.run();
    for title in [
        "Getting started",
        "Reading the table",
        "History",
        "Problems",
        "AI analysis",
        "Settings",
        "Keyboard shortcuts",
        "Glossary",
        "KernelPulse is not an antivirus",
    ] {
        // Some titles are also names of tabs: at least one button carries each of them.
        assert!(
            h.query_all_by_role_and_label(Role::Button, title).count() >= 1,
            "no page button {title:?}"
        );
    }
    assert_eq!(GeneralTopic::ALL.len(), 9);
}

#[test]
fn problems_page_quotes_the_analyzer_constants() {
    let t = kernelpulse_core::config::Thresholds::default();
    let mut h = common::harness(advanced_app());
    h.run();
    h.state_mut().help.open = true;
    h.state_mut().help.topic = HelpTopic::General(GeneralTopic::Problems);
    h.run();
    h.get_by_label_contains(&format!("{} %", t.cpu_sustained_pct));
    h.get_by_label_contains(&format!("{} s", t.cpu_sustained_secs));
}

#[test]
fn help_panel_is_keyboard_navigable() {
    let mut h = common::harness(advanced_app());
    h.run();
    h.key_press(Key::F1);
    h.run();
    // Tab walks over the controls of the panel until it reaches the Glossary entry.
    let mut reached = false;
    for _ in 0..40 {
        h.key_press(Key::Tab);
        h.run();
        if h.query_by_role_and_label(Role::Button, "Glossary")
            .is_some_and(|n| n.is_focused())
        {
            reached = true;
            break;
        }
    }
    assert!(reached, "Tab never reached the Glossary entry");
    h.key_press(Key::Enter);
    h.run();
    assert_eq!(
        h.state().help.topic,
        HelpTopic::General(GeneralTopic::Glossary),
        "Enter did not open the focused page"
    );
    // Escape closes the panel.
    h.key_press(Key::Escape);
    h.run();
    assert!(!h.state().help.open, "Escape did not close the panel");
}

#[test]
fn help_panel_costs_nothing_when_closed() {
    let mut h = Harness::builder().build_ui_state(
        |ui, app: &mut App| {
            help::show(app, ui.ctx());
        },
        advanced_app(),
    );
    for _ in 0..3 {
        h.step();
    }
    assert!(!h.state().help.open);
    assert!(
        !h.ctx.has_requested_repaint(),
        "a closed help panel asked for a repaint"
    );
    assert_eq!(
        h.output().viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        std::time::Duration::MAX,
        "a closed help panel scheduled a repaint"
    );
    // It draws nothing either: no window layer at all.
    assert!(h.query_by_label("Getting started").is_none());
}

// ---------------------------------------------------------------------------------------------
// Shortcuts table
// ---------------------------------------------------------------------------------------------

fn press(h: &mut Harness<'static, App>, s: &shortcuts::Shortcut) {
    if s.command {
        h.key_press_modifiers(Modifiers::COMMAND, s.key);
    } else {
        h.key_press(s.key);
    }
    h.run();
}

#[test]
fn every_shortcut_in_table_triggers_its_action() {
    for s in shortcuts::ALL {
        if s.scope == ShortcutScope::TourActive {
            continue; // behaviour posed by G2, keys checked below
        }
        let mut app = advanced_app();
        app.selected = Some(801);
        app.tab = Tab::Processes;
        match s.action {
            ShortcutAction::FocusSearch => app.tab = Tab::History,
            ShortcutAction::CloseHelp => app.help.open = true,
            _ => {}
        }
        let (tree, desc) = (app.tree, app.sort_desc);
        let mut h = common::harness(app);
        h.run();
        press(&mut h, s);
        let state = h.state();
        let fired = match s.action {
            ShortcutAction::OpenHelp => state.help.open,
            ShortcutAction::CloseHelp => !state.help.open,
            ShortcutAction::FocusSearch => state.tab == Tab::Processes,
            ShortcutAction::ToggleTree => state.tree != tree,
            ShortcutAction::ReverseSort => state.sort_desc != desc,
            ShortcutAction::Terminate => state
                .pending
                .as_ref()
                .is_some_and(|p| p.action == Action::Terminate),
            ShortcutAction::Kill => state
                .pending
                .as_ref()
                .is_some_and(|p| p.action == Action::Kill),
            ShortcutAction::TourNext | ShortcutAction::TourPrevious | ShortcutAction::TourSkip => {
                unreachable!("tour actions have the tour scope")
            }
        };
        assert!(
            fired,
            "{:?} (key {:?}, command {}) did not trigger its action",
            s.action, s.key, s.command
        );
    }
}

#[test]
fn shortcuts_of_the_table_are_unique_and_labelled() {
    let mut seen = BTreeSet::new();
    for s in shortcuts::ALL {
        assert!(
            seen.insert(format!("{:?}/{}/{:?}", s.key, s.command, s.scope)),
            "{:?} is declared twice in the same scope",
            s.key
        );
        for lang in [Lang::En, Lang::Fr] {
            assert!(
                i18n::lookup(lang, s.label).is_some(),
                "shortcut label {} has no {lang:?} text",
                s.label
            );
        }
    }
}

#[test]
fn tour_keys_are_in_the_table_with_tour_scope() {
    let tour: Vec<_> = shortcuts::ALL
        .iter()
        .filter(|s| s.scope == ShortcutScope::TourActive)
        .map(|s| (s.key, s.action))
        .collect();
    for expected in [
        (Key::Enter, ShortcutAction::TourNext),
        (Key::ArrowRight, ShortcutAction::TourNext),
        (Key::ArrowLeft, ShortcutAction::TourPrevious),
        (Key::Escape, ShortcutAction::TourSkip),
    ] {
        assert!(tour.contains(&expected), "{expected:?} is missing");
    }
    assert_eq!(tour.len(), 4, "only the four tour keys have the tour scope");
    // Without a tour running they do nothing: Enter and the arrows change nothing here.
    let mut h = common::harness(advanced_app());
    h.run();
    for key in [Key::Enter, Key::ArrowLeft, Key::ArrowRight] {
        h.key_press(key);
        h.run();
    }
    assert!(!h.state().help.open);
}

#[test]
fn shortcut_sheet_lists_exactly_the_table() {
    i18n::set_lang(Lang::En);
    let rows = shortcuts::sheet_rows();
    assert_eq!(rows.len(), shortcuts::ALL.len());
    for (row, s) in rows.iter().zip(shortcuts::ALL) {
        assert_eq!(row.action, i18n::tr_key(s.label));
        assert_eq!(row.key, s.key_text());
    }
    // And the page draws every row.
    let mut h = common::harness(advanced_app());
    h.run();
    h.state_mut().help.open = true;
    h.state_mut().help.topic = HelpTopic::General(GeneralTopic::Shortcuts);
    h.run();
    for row in &rows {
        assert!(
            h.query_all_by_label(row.action.as_str()).count() >= 1,
            "the sheet does not show {:?}",
            row.action
        );
        assert!(
            h.query_all_by_label(row.key.as_str()).count() >= 1,
            "the sheet does not show the key {:?}",
            row.key
        );
    }
}

#[test]
fn status_bar_lists_only_table_shortcuts() {
    i18n::set_lang(Lang::En);
    let mut h = common::harness(advanced_app());
    h.run();
    let listed: Vec<_> = shortcuts::ALL.iter().filter(|s| s.in_status_bar).collect();
    assert!(
        listed.iter().any(|s| s.action == ShortcutAction::OpenHelp),
        "F1 is on the status bar"
    );
    for s in &listed {
        h.get_by_label(&s.key_text());
        h.get_by_label(i18n::tr_key(s.label));
    }
    // The keys that are not flagged are not advertised there.
    for s in shortcuts::ALL.iter().filter(|s| !s.in_status_bar) {
        assert!(
            h.query_by_label(&s.key_text()).is_none(),
            "{} is on the status bar but not flagged in the table",
            s.key_text()
        );
    }
}

#[test]
fn shortcuts_do_not_fire_while_typing_in_a_text_field() {
    let mut app = advanced_app();
    app.selected = Some(801);
    let mut h = common::harness(app);
    h.run();
    h.key_press(Key::F3);
    h.run();
    h.run();
    assert!(
        h.ctx.egui_wants_keyboard_input(),
        "the filter has the focus"
    );
    for key in [Key::Delete, Key::F9] {
        h.key_press(key);
        h.run();
        assert!(
            h.state().pending.is_none(),
            "{key:?} opened a confirmation while typing"
        );
    }
    // The other F-keys keep their current behaviour (they still act).
    let tree = h.state().tree;
    h.key_press(Key::F5);
    h.run();
    assert_ne!(h.state().tree, tree);
    h.key_press(Key::F1);
    h.run();
    assert!(h.state().help.open);
}

// ---------------------------------------------------------------------------------------------
// Menu and documentation link
// ---------------------------------------------------------------------------------------------

#[test]
fn help_menu_lists_the_five_entries() {
    let mut h = common::harness(advanced_app());
    h.run();
    h.get_by_label(&menu_label()).click();
    h.run();
    for entry in [
        "Help panel",
        "Keyboard shortcuts",
        "Replay the guided tour",
        "About KernelPulse",
        "Open the documentation",
    ] {
        h.get_by_label_contains(entry);
    }
}

#[test]
fn help_menu_entries_open_their_targets() {
    let mut h = common::harness(advanced_app());
    h.run();
    h.get_by_label(&menu_label()).click();
    h.run();
    h.get_by_label_contains("Keyboard shortcuts").click();
    h.run();
    h.run();
    assert!(h.state().help.open);
    assert_eq!(
        h.state().help.topic,
        HelpTopic::General(GeneralTopic::Shortcuts)
    );
    h.get_by_label(&menu_label()).click();
    h.run();
    h.get_by_label_contains("About KernelPulse").click();
    h.run();
    h.run();
    h.get_by_label_contains("Version");
    h.get_by_label(&menu_label()).click();
    h.run();
    h.get_by_label_contains("Replay the guided tour").click();
    h.run();
    assert!(
        h.state().tour.is_active(),
        "the tour entry raises the request that the application turns into a tour"
    );
}

#[test]
fn doc_url_is_constant_https_without_query() {
    assert_eq!(DOC_URL, "https://github.com/jeremygachet/kernelpulse");
    assert!(DOC_URL.starts_with("https://"));
    assert!(!DOC_URL.contains(['?', '#', ' ', '{', '}']));
    // The click on the menu entry opens exactly this URL.
    let mut h = common::harness(advanced_app());
    let mut seen = Vec::new();
    settle(&mut h, &mut seen);
    h.get_by_label(&menu_label()).click();
    settle(&mut h, &mut seen);
    assert!(open_urls(&seen).is_empty(), "opening the menu opened a URL");
    h.get_by_label_contains("Open the documentation").click();
    settle(&mut h, &mut seen);
    assert_eq!(open_urls(&seen), vec![DOC_URL.to_string()]);
}

#[test]
fn no_open_url_without_explicit_click() {
    let mut h = common::harness(advanced_app());
    let mut seen = Vec::new();
    settle(&mut h, &mut seen);
    h.key_press(Key::F1);
    settle(&mut h, &mut seen);
    // Visit every page of the panel, hover the icons, use the menu (except the docs entry).
    for topic in GeneralTopic::ALL {
        h.state_mut().help.topic = HelpTopic::General(*topic);
        settle(&mut h, &mut seen);
    }
    h.key_press(Key::Escape);
    settle(&mut h, &mut seen);
    h.get_by_label(&menu_label()).click();
    settle(&mut h, &mut seen);
    h.get_by_label_contains("Replay the guided tour").hover();
    settle(&mut h, &mut seen);
    h.get_by_label_contains("Help panel").click();
    settle(&mut h, &mut seen);
    assert!(
        open_urls(&seen).is_empty(),
        "a URL was opened without a click on the documentation entry: {:?}",
        open_urls(&seen)
    );
}

// ---------------------------------------------------------------------------------------------
// Screenshots
// ---------------------------------------------------------------------------------------------

fn shot(name: &str, theme: ThemePref, lang: Lang) {
    let _render = RENDER_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut app = app_in(lang, theme, UiMode::Advanced);
    app.help.open = true;
    let mut h = common::harness(app);
    h.run();
    let options = SnapshotOptions::new().output_path(common::snapshot_dir());
    h.snapshot_options(name, &options);
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn help_panel_light() {
    shot("help_panel_light", ThemePref::Light, Lang::En);
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn help_panel_dark() {
    shot("help_panel_dark", ThemePref::Dark, Lang::En);
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn help_panel_fr_light() {
    shot("help_panel_fr_light", ThemePref::Light, Lang::Fr);
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn help_panel_fr_dark() {
    shot("help_panel_fr_dark", ThemePref::Dark, Lang::Fr);
}
