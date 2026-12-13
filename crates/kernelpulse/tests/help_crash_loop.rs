//! The help of the crash-loop rule says what the analyzer does (N3).

use std::sync::{Mutex, MutexGuard};

use kernelpulse::i18n;
use kernelpulse::ui::help::{HelpTopic, TableTopic};
use kernelpulse_core::analyzer::{AnomalyKind, Severity, crash_loop_severity};
use kernelpulse_core::config::{Os, Thresholds};
use kernelpulse_core::lang::Lang;

/// The language is process-wide: tests that read a text take turns.
static LANG_LOCK: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn label(lang: Lang, severity: Severity) -> String {
    i18n::lookup(lang, severity.label_key())
        .unwrap_or_else(|| panic!("{lang:?}: no name for {severity:?}"))
        .to_lowercase()
}

#[test]
fn crash_loop_help_text_matches_the_rule_fr_en() {
    let _guard = lock();
    let topic = HelpTopic::Table(TableTopic::Anomaly(AnomalyKind::CrashLoop));
    let t = Thresholds::default();
    // What each language must say: the cases of the rule and the list of known tools.
    let cases = [
        (
            Lang::En,
            [
                "shell",
                "build tool",
                "temporary",
                "service manager",
                "short-lived",
            ],
        ),
        (
            Lang::Fr,
            [
                "interpréteur",
                "compilation",
                "temporaire",
                "gestionnaire de services",
                "éphémères",
            ],
        ),
    ];
    for (lang, needles) in cases {
        i18n::set_lang(lang);
        let body = topic.body().to_lowercase();
        for needle in needles {
            assert!(
                body.contains(needle),
                "{lang:?}: the help never says {needle:?}: {body}"
            );
        }
        // The severities it names are the ones the rule gives.
        for severity in [Severity::Info, Severity::Warning] {
            let name = label(lang, severity);
            assert!(body.contains(&name), "{lang:?}: {name:?} is not named");
        }
        // The thresholds it quotes come from the code, and no placeholder is left.
        assert!(!body.contains('{') && !body.contains('}'), "{body}");
        assert!(body.contains(&t.crash_loop_count.to_string()), "{body}");
        // No verdict.
        assert!(!body.contains("malware") && !body.contains("malveillant"));
    }
    i18n::set_lang(Lang::En);
    // ... and the rule is what the text says.
    let outside = Some("/opt/tool/bin/tool");
    assert_eq!(
        crash_loop_severity(Os::Linux, outside, Some(500), Some("bash")),
        Severity::Info,
        "a shell repeating a command"
    );
    assert_eq!(
        crash_loop_severity(Os::Linux, Some("/tmp/tool"), Some(500), Some("bash")),
        Severity::Warning,
        "from a temporary folder"
    );
    assert_eq!(
        crash_loop_severity(Os::Linux, outside, Some(1), Some("systemd")),
        Severity::Warning,
        "restarted by a service manager"
    );
    assert_eq!(
        crash_loop_severity(Os::Linux, outside, None, None),
        Severity::Warning,
        "unknown parent"
    );
}
