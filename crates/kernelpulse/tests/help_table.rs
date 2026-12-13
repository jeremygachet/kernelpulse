//! Contextual help of the advanced view (U2): columns, details panel, anomalies, the "ignore"
//! rule and the blocks of the Diagnostic tab.

mod common;

use std::sync::{Mutex, MutexGuard};

use eframe::egui::{Key, accesskit::Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use kernelpulse::i18n;
use kernelpulse::ui::columns::ColumnId;
use kernelpulse::ui::help::{HelpTopic, TableTopic};
use kernelpulse::ui::{App, SortKey};
use kernelpulse_core::analyzer::AnomalyKind;
use kernelpulse_core::config::Thresholds;
use kernelpulse_core::lang::Lang;

/// The language is process-wide: tests that read a text or draw the application take turns.
static LANG_LOCK: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn text(lang: Lang, key: &str) -> String {
    i18n::lookup(lang, key)
        .unwrap_or_else(|| panic!("{lang:?}: key {key} has no text"))
        .to_string()
}

/// Every topic of the table family, with its English title.
fn table_topics() -> Vec<TableTopic> {
    TableTopic::ALL.to_vec()
}

fn app_harness() -> Harness<'static, App> {
    let mut h = common::harness(common::test_app(None));
    h.run();
    h
}

/// Number of "?" help icons currently drawn.
fn help_icon_count(h: &Harness<'static, App>) -> usize {
    h.query_all_by_label_contains("Help: ")
        .filter(|n| n.accesskit_node().role() == Role::Button)
        .count()
}

fn tip(topic: TableTopic) -> String {
    format!(
        "Help: {}",
        text(Lang::En, HelpTopic::Table(topic).keys().title)
    )
}

fn assert_has_text(topic: TableTopic) {
    let keys = HelpTopic::Table(topic).keys();
    for lang in [Lang::En, Lang::Fr] {
        for key in [keys.title, keys.body] {
            assert!(
                !text(lang, key).trim().is_empty(),
                "{topic:?}: {lang:?} text of {key} is empty"
            );
        }
    }
}

#[test]
fn every_column_has_a_help_topic() {
    for column in ColumnId::ALL {
        let topic = TableTopic::Column(column);
        assert!(
            TableTopic::ALL.contains(&topic),
            "column {column:?} has no help topic in TableTopic::ALL"
        );
        assert_has_text(topic);
    }
    // One topic per column, and no two topics share a title.
    let titles: Vec<String> = table_topics()
        .into_iter()
        .map(|t| text(Lang::En, HelpTopic::Table(t).keys().title))
        .collect();
    let unique: std::collections::BTreeSet<_> = titles.iter().collect();
    assert_eq!(titles.len(), unique.len(), "two topics share a title");
}

#[test]
fn every_anomaly_kind_has_an_explanation() {
    let _guard = lock();
    for lang in [Lang::En, Lang::Fr] {
        i18n::set_lang(lang);
        for kind in AnomalyKind::ALL {
            let topic = TableTopic::Anomaly(*kind);
            assert!(
                TableTopic::ALL.contains(&topic),
                "{kind:?} has no help topic in TableTopic::ALL"
            );
            assert_has_text(topic);
            let body = HelpTopic::Table(topic).body();
            // The rule, then what to do: at least two paragraphs.
            assert!(
                body.split("\n\n").count() >= 2,
                "{lang:?} {kind:?}: the help gives no 'what to do' paragraph"
            );
        }
    }
    i18n::set_lang(Lang::En);
}

/// The numbers a kind of anomaly quotes, taken from the thresholds of the code.
fn expected_numbers(kind: AnomalyKind, t: &Thresholds) -> Vec<String> {
    const MIB: f64 = 1024.0 * 1024.0;
    let n = |v: f64| format!("{v:.0}");
    match kind {
        AnomalyKind::SustainedCpu => {
            vec![n(f64::from(t.cpu_sustained_pct)), n(t.cpu_sustained_secs)]
        }
        AnomalyKind::MemoryHog => vec![n(t.mem_share_warn * 100.0), n(t.mem_share_crit * 100.0)],
        AnomalyKind::MemoryLeak => vec![
            n(t.leak_min_bytes_per_min / MIB),
            n(t.leak_window_secs / 60.0),
        ],
        AnomalyKind::Zombie | AnomalyKind::StuckIo => vec![n(t.stuck_secs)],
        AnomalyKind::IoStorm => vec![n(t.io_bps / MIB), n(t.io_sustained_secs)],
        AnomalyKind::CrashLoop => vec![t.crash_loop_count.to_string(), n(t.crash_loop_window_secs)],
        AnomalyKind::ForkBomb => vec![t.max_children.to_string()],
        AnomalyKind::Impersonation | AnomalyKind::NewApplication => Vec::new(),
    }
}

#[test]
fn anomaly_help_threshold_matches_analyzer_constant() {
    let _guard = lock();
    let thresholds = Thresholds::default();
    for lang in [Lang::En, Lang::Fr] {
        i18n::set_lang(lang);
        for kind in AnomalyKind::ALL {
            let body = HelpTopic::Table(TableTopic::Anomaly(*kind)).body();
            assert!(
                !body.contains('{') && !body.contains('}'),
                "{lang:?} {kind:?}: a placeholder was left in the help: {body}"
            );
            let tokens: Vec<&str> = body
                .split_whitespace()
                .map(|w| w.trim_matches(|c: char| ".,;:()".contains(c)))
                .collect();
            for number in expected_numbers(*kind, &thresholds) {
                assert!(
                    tokens.contains(&number.as_str()),
                    "{lang:?} {kind:?}: the help does not quote the default threshold {number}: {body}"
                );
            }
        }
    }
    i18n::set_lang(Lang::En);
}

#[test]
fn ignore_help_explains_path_and_publisher_binding() {
    let topic = TableTopic::Ignore;
    assert_has_text(topic);
    let keys = HelpTopic::Table(topic).keys();
    let en = text(Lang::En, keys.body).to_lowercase();
    for word in ["path", "publisher", "fingerprint", "never", "name alone"] {
        assert!(en.contains(word), "English ignore help lacks {word:?}");
    }
    let fr = text(Lang::Fr, keys.body).to_lowercase();
    for word in ["chemin", "éditeur", "empreinte", "jamais", "nom seul"] {
        assert!(fr.contains(word), "French ignore help lacks {word:?}");
    }
}

#[test]
fn diagnostic_blocks_have_help() {
    let blocks = [
        TableTopic::DiagInventory,
        TableTopic::DiagActivity,
        TableTopic::DiagCapabilities,
        TableTopic::DiagCollector,
        TableTopic::DiagDatabase,
        TableTopic::DiagNotifications,
        TableTopic::DiagAi,
    ];
    for block in blocks {
        assert!(TableTopic::ALL.contains(&block), "{block:?} is not listed");
        assert_has_text(block);
    }
    // The block that depends on the rights says so.
    let keys = HelpTopic::Table(TableTopic::DiagCapabilities).keys();
    assert!(
        text(Lang::En, keys.body)
            .to_lowercase()
            .contains("administrator")
    );
    assert!(
        text(Lang::Fr, keys.body)
            .to_lowercase()
            .contains("administrateur")
    );
}

#[test]
fn help_catalog_texts_exist_in_both_languages() {
    for topic in table_topics() {
        assert_has_text(topic);
    }
}

#[test]
fn no_verdict_words_in_table_help() {
    for topic in table_topics() {
        let keys = HelpTopic::Table(topic).keys();
        for (lang, banned) in [
            (Lang::En, ["safe", "malicious"]),
            (Lang::Fr, ["sûr", "malveillant"]),
        ] {
            for key in [keys.title, keys.body] {
                let t = text(lang, key).to_lowercase();
                for word in banned {
                    assert!(
                        !t.contains(word),
                        "{topic:?} {lang:?}: the text of {key} says {word:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn help_icons_are_keyboard_reachable() {
    let _guard = lock();
    let mut h = app_harness();
    for column in ColumnId::ALL {
        let label = tip(TableTopic::Column(column));
        h.get_by_role_and_label(Role::Button, &label).focus();
        h.run();
        assert!(
            h.get_by_role_and_label(Role::Button, &label).is_focused(),
            "the help icon of {column:?} cannot take the keyboard focus"
        );
    }
    // Enter on a focused icon opens the help on its topic.
    let label = tip(TableTopic::Column(ColumnId::Cpu));
    h.get_by_role_and_label(Role::Button, &label).focus();
    h.run();
    h.key_press(Key::Enter);
    h.run();
    h.run();
    let state = h.state();
    assert!(state.help.open, "Enter did not open the help");
    assert_eq!(
        state.help.topic,
        HelpTopic::Table(TableTopic::Column(ColumnId::Cpu))
    );
}

#[test]
fn column_headers_still_sort_when_help_icon_present() {
    let _guard = lock();
    let mut h = app_harness();
    assert_eq!(h.state().sort, SortKey::Cpu);
    h.get_by_role_and_label(Role::Button, "Mem").click();
    h.run();
    assert_eq!(
        h.state().sort,
        SortKey::Mem,
        "the header click no longer sorts"
    );
    assert!(!h.state().help.open, "sorting opened the help");

    // The icon next to it opens the help and leaves the sort alone.
    h.get_by_role_and_label(Role::Button, &tip(TableTopic::Column(ColumnId::Name)))
        .click();
    h.run();
    h.run();
    assert_eq!(
        h.state().sort,
        SortKey::Mem,
        "the help icon changed the sort"
    );
    assert!(h.state().help.open);
    assert_eq!(
        h.state().help.topic,
        HelpTopic::Table(TableTopic::Column(ColumnId::Name))
    );
}

#[test]
fn help_icons_are_not_added_to_process_rows() {
    let _guard = lock();
    let mut h = app_harness();
    // Rows are drawn (the fixture has dozens), yet the only icons are the 12 headers.
    assert!(h.query_all_by_label_contains("--fixture").count() > 5);
    assert_eq!(help_icon_count(&h), ColumnId::ALL.len());
    h.state_mut().group_by_program = true;
    h.run();
    assert_eq!(help_icon_count(&h), ColumnId::ALL.len());
}

/// N6: the notifications block has its help, which says when the figures are written and that
/// the anomaly history can lag behind.
#[test]
fn diagnostic_notifications_block_has_help() {
    assert!(TableTopic::ALL.contains(&TableTopic::DiagNotifications));
    assert_has_text(TableTopic::DiagNotifications);
    let keys = HelpTopic::Table(TableTopic::DiagNotifications).keys();
    let en = text(Lang::En, keys.body).to_lowercase();
    for word in ["hour", "collector", "delay", "name"] {
        assert!(en.contains(word), "English help lacks {word:?}: {en}");
    }
    let fr = text(Lang::Fr, keys.body).to_lowercase();
    for word in ["heure", "collecteur", "délai", "nom"] {
        assert!(fr.contains(word), "French help lacks {word:?}: {fr}");
    }
}
