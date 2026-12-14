//! The user guide (U5) and the shortcut line of the READMEs: they must say what the
//! application does, in both languages.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use kernelpulse::i18n;
use kernelpulse::ui::help::shortcuts::{self, ShortcutScope};
use kernelpulse_core::lang::Lang;

/// `set_lang` is per thread, but the tests read the catalogs: take turns, as the other help tests.
static LANG_LOCK: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn read(relative: &str) -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(relative))
        .unwrap_or_else(|e| panic!("cannot read {relative}: {e}"))
}

fn guide(lang: Lang) -> String {
    match lang {
        Lang::En => read("docs/USER-GUIDE.md"),
        Lang::Fr => read("docs/USER-GUIDE.fr.md"),
    }
}

/// Heading levels, in order, ignoring fenced code blocks.
fn heading_levels(text: &str) -> Vec<usize> {
    let mut in_code = false;
    let mut levels = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
        } else if !in_code && line.starts_with('#') {
            levels.push(line.chars().take_while(|c| *c == '#').count());
        }
    }
    levels
}

/// Backticked spans of one line.
fn code_spans(line: &str) -> Vec<String> {
    line.split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_string)
        .collect()
}

/// First cell of every table row of the section whose heading contains `marker`.
fn section_row_keys(text: &str, marker: &str) -> Vec<String> {
    let mut inside = false;
    let mut keys = Vec::new();
    for line in text.lines() {
        if line.starts_with("## ") {
            inside = line.contains(marker);
        } else if inside
            && line.starts_with("| `")
            && let Some(first) = code_spans(line).into_iter().next()
        {
            keys.push(first);
        }
    }
    keys
}

fn key_texts(lang: Lang, keep: impl Fn(ShortcutScope) -> bool) -> Vec<String> {
    i18n::set_lang(lang);
    shortcuts::ALL
        .iter()
        .filter(|s| keep(s.scope))
        .map(shortcuts::Shortcut::key_text)
        .collect()
}

#[test]
fn guide_exists_in_both_languages_with_same_headings() {
    let en = guide(Lang::En);
    let fr = guide(Lang::Fr);
    let (en_levels, fr_levels) = (heading_levels(&en), heading_levels(&fr));
    assert!(
        en_levels.iter().filter(|l| **l == 2).count() >= 10,
        "the guide covers at least ten topics"
    );
    assert_eq!(en_levels, fr_levels, "same heading structure in EN and FR");
}

#[test]
fn guide_lists_every_shortcut() {
    let _g = lock();
    for (lang, marker) in [
        (Lang::En, "Keyboard shortcuts"),
        (Lang::Fr, "Raccourcis clavier"),
    ] {
        let listed = section_row_keys(&guide(lang), marker);
        assert_eq!(
            listed,
            key_texts(lang, |_| true),
            "{lang:?}: shortcuts of the guide"
        );
    }
    i18n::set_lang(Lang::En);
}

#[test]
fn guide_states_the_maximum_loss_on_crash() {
    for (lang, needles) in [
        (
            Lang::En,
            [
                "maximum loss",
                "one write delay",
                "History",
                "timeline",
                "AI analysis",
            ],
        ),
        (
            Lang::Fr,
            [
                "perte maximale",
                "un délai d'écriture",
                "Historique",
                "ligne de temps",
                "analyse IA",
            ],
        ),
    ] {
        let text = guide(lang);
        for needle in needles {
            assert!(
                text.to_lowercase().contains(&needle.to_lowercase()),
                "{lang:?}: the guide must mention `{needle}`"
            );
        }
        assert!(
            !text.contains("50 MB") && !text.contains("50 Mo"),
            "{lang:?}: the former write budget must not be restated"
        );
    }
}

#[test]
fn guide_troubleshooting_covers_protocol_version_mismatch() {
    for (lang, needle) in [
        (Lang::En, "restart the collector"),
        (Lang::Fr, "redémarrez le collecteur"),
    ] {
        assert!(
            guide(lang).to_lowercase().contains(needle),
            "{lang:?}: troubleshooting must say `{needle}`"
        );
    }
}

#[test]
fn guide_says_it_is_not_an_antivirus() {
    assert!(guide(Lang::En).contains("not an antivirus"));
    assert!(guide(Lang::Fr).contains("n'est pas un antivirus"));
}

#[test]
fn readme_links_the_user_guide() {
    assert!(read("README.md").contains("docs/USER-GUIDE.md"));
    assert!(read("README.fr.md").contains("docs/USER-GUIDE.fr.md"));
}

#[test]
fn readme_shortcuts_match_the_table() {
    let _g = lock();
    for (lang, file, prefix) in [
        (Lang::En, "README.md", "Shortcuts:"),
        (Lang::Fr, "README.fr.md", "Raccourcis :"),
    ] {
        let readme = read(file);
        let line = readme
            .lines()
            .find(|l| l.starts_with(prefix))
            .unwrap_or_else(|| panic!("{file}: no `{prefix}` line"));
        let mut listed = code_spans(line);
        listed.sort();
        // The keys of the application; Escape (help) and the tour keys belong to a popup and
        // are in the guide only.
        let mut expected = key_texts(lang, |scope| {
            matches!(
                scope,
                ShortcutScope::Always | ShortcutScope::Advanced | ShortcutScope::Processes
            )
        });
        expected.sort();
        assert_eq!(listed, expected, "{file}");
    }
    i18n::set_lang(Lang::En);
}
