//! Help of the simple mode, empty states and "what to do" sentences of the error messages (U4).
//!
//! Every known error has a sentence that says what to do (`help::next_step`), in both languages;
//! the screens that show those errors carry the sentence; the simple mode never shows a blank
//! panel; its help speaks plainly and quotes the thresholds of the code, never copies of them.

mod common;

use eframe::egui;
use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use kernelpulse::i18n::{self, set_lang};
use kernelpulse::ui::confirm::error_text as action_error_text;
use kernelpulse::ui::help::next_step::{ErrorKind, next_step};
use kernelpulse::ui::help::{HelpTopic, SimpleTopic};
use kernelpulse::ui::live::{FallbackReason, SourceMode};
use kernelpulse::ui::simple::AUTOSTART_COMMAND;
use kernelpulse::ui::simple::app_list::Impact;
use kernelpulse::ui::{App, Tab};
use kernelpulse_ai::AiError;
use kernelpulse_ai::ProviderKind;
use kernelpulse_ai::keys::KeyError;
use kernelpulse_ai::subject::AiSubject;
use kernelpulse_core::actions::ActionError;
use kernelpulse_core::config::{Settings, UiMode};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::Snapshot;

const LANGS: [Lang; 2] = [Lang::En, Lang::Fr];

fn text(lang: Lang, key: &str) -> &'static str {
    i18n::lookup(lang, key).unwrap_or_else(|| panic!("{lang:?}: missing catalog key {key}"))
}

fn step(lang: Lang, kind: ErrorKind) -> String {
    set_lang(lang);
    next_step(kind)
}

fn settings(mode: UiMode, lang: Lang) -> Settings {
    Settings {
        ui_mode: Some(mode),
        language: Some(lang),
        not_antivirus_notice_seen: true,
        ..Settings::default()
    }
}

fn app_with(snapshot: Snapshot, mode: UiMode, lang: Lang) -> App {
    let mut app = App::new_for_test(settings(mode, lang), snapshot, common::temp_db_path());
    app.ai.force_key_present(false);
    app
}

fn run(app: App) -> Harness<'static, App> {
    let mut harness = common::harness(app);
    harness.run();
    harness
}

fn count(h: &Harness<'static, App>, needle: &str) -> usize {
    h.query_all_by_label_contains(needle).count()
}

/// The first copy command of the last frame.
fn copied(h: &Harness<'static, App>) -> Option<String> {
    h.output()
        .platform_output
        .commands
        .iter()
        .find_map(|c| match c {
            egui::OutputCommand::CopyText(t) => Some(t.clone()),
            _ => None,
        })
}

/// Words a person who is not an expert should never meet in the simple mode.
const JARGON: &[&str] = &[
    "rss", "wal", "ipc", "pid", "sqlite", "daemon", "socket", "thread", "mutex", "syscall",
    "kernel", "heap", "inode",
];

fn assert_plain(what: &str, text: &str) {
    for word in text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        assert!(!JARGON.contains(&word), "{what}: jargon {word:?} in {text}");
    }
}

// ---------------------------------------------------------------------------------------------
// The "what to do" sentences
// ---------------------------------------------------------------------------------------------

#[test]
fn every_error_kind_has_a_next_step() {
    assert!(
        ErrorKind::ALL.len() >= 20,
        "the known errors are enumerated"
    );
    let mut keys = std::collections::BTreeSet::new();
    for &kind in ErrorKind::ALL {
        assert!(
            keys.insert(kind.key()),
            "{kind:?}: key shared with another kind"
        );
        for lang in LANGS {
            let sentence = step(lang, kind);
            assert!(!sentence.trim().is_empty(), "{kind:?} {lang:?}: empty");
            assert_ne!(sentence, kind.key(), "{kind:?} {lang:?}: key leaked");
        }
    }

    // Every error the interface knows maps to an enumerated kind.
    let ai_errors = [
        AiError::InvalidKey,
        AiError::RateLimited,
        AiError::Timeout,
        AiError::Network("x".into()),
        AiError::Refused("x".into()),
        AiError::Malformed("x".into()),
        AiError::NotInstalled,
        AiError::CliFailed("x".into()),
    ];
    let mut seen = Vec::new();
    for e in &ai_errors {
        let kind = ErrorKind::from_ai(e);
        assert!(ErrorKind::ALL.contains(&kind), "{e:?}: {kind:?} not listed");
        assert!(
            !seen.contains(&kind),
            "{e:?}: kind shared with another error"
        );
        seen.push(kind);
    }
    let action_errors = [
        ActionError::NeedsTypedName,
        ActionError::ProcessGone,
        ActionError::PidReused,
        ActionError::PermissionDenied,
        ActionError::Unsupported,
        ActionError::Failed("x".into()),
    ];
    for e in &action_errors {
        let kind = ErrorKind::from_action(e);
        assert!(ErrorKind::ALL.contains(&kind), "{e:?}: {kind:?} not listed");
        assert!(
            !seen.contains(&kind),
            "{e:?}: kind shared with another error"
        );
        seen.push(kind);
    }
    // The context errors (no collector, refused collector, history, partial diagnostic, no key,
    // stopped analysis) are enumerated too.
    for kind in [
        ErrorKind::CollectorAbsent,
        ErrorKind::CollectorRejected,
        ErrorKind::HistoryUnavailable,
        ErrorKind::DiagnosticPartial,
        ErrorKind::AiNoKey,
        ErrorKind::AiThreadStopped,
    ] {
        assert!(ErrorKind::ALL.contains(&kind), "{kind:?} not listed");
    }
}

#[test]
fn error_next_step_is_translated_fr_en() {
    for &kind in ErrorKind::ALL {
        let en = text(Lang::En, kind.key());
        let fr = text(Lang::Fr, kind.key());
        assert!(!en.trim().is_empty() && !fr.trim().is_empty(), "{kind:?}");
        assert_ne!(en, fr, "{kind:?}: same text in both languages");
        assert_plain(&format!("{kind:?} EN"), en);
        assert_plain(&format!("{kind:?} FR"), fr);
    }
}

#[test]
fn collector_next_step_points_to_the_start_button() {
    assert_eq!(
        AUTOSTART_COMMAND,
        "kernelpulse-collector --install-autostart"
    );
    for lang in LANGS {
        // The command is an advice of the banner, shown only when it is of use.
        let sentence = step(lang, ErrorKind::CollectorAbsent);
        assert!(!sentence.contains(AUTOSTART_COMMAND), "{lang:?}");
        assert!(
            sentence.contains(text(lang, "common.banner.start")),
            "{lang:?}: {sentence}"
        );
        assert!(
            text(lang, "common.banner.autostart_advice").contains(AUTOSTART_COMMAND),
            "{lang:?}"
        );
    }
}

#[test]
fn displayed_errors_carry_their_next_step() {
    for lang in LANGS {
        // AI errors, on the AI tab.
        let cases: Vec<(anyhow::Error, ErrorKind)> = vec![
            (AiError::Timeout.into(), ErrorKind::AiTimeout),
            (AiError::InvalidKey.into(), ErrorKind::AiInvalidKey),
            (AiError::NotInstalled.into(), ErrorKind::AiNotInstalled),
            (
                KeyError::Missing(ProviderKind::ClaudeApi).into(),
                ErrorKind::AiNoKey,
            ),
        ];
        for (error, kind) in cases {
            let mut app = app_with(common::fixture_snapshot(), UiMode::Advanced, lang);
            app.tab = Tab::Ai;
            app.ai.open(AiSubject::Process(801));
            app.ai.set_result("firefox (PID 801)".into(), Err(error));
            let h = run(app);
            let expected = step(lang, kind);
            assert!(
                count(&h, &expected) >= 1,
                "{lang:?} {kind:?}: the AI error lacks its sentence: {expected}"
            );
        }

        // Action errors, as the confirmation and the notifications show them.
        set_lang(lang);
        for (error, kind) in [
            (
                ActionError::PermissionDenied,
                ErrorKind::ActionPermissionDenied,
            ),
            (ActionError::ProcessGone, ErrorKind::ActionProcessGone),
            (ActionError::Failed("boom".into()), ErrorKind::ActionFailed),
        ] {
            let shown = action_error_text(&error);
            assert!(
                shown.contains(&step(lang, kind)),
                "{lang:?} {kind:?}: {shown}"
            );
            set_lang(lang);
        }

        // The history that cannot be written, in the status line.
        let app = app_with(common::fixture_snapshot(), UiMode::Advanced, lang);
        app.collector.shared.lock().expect("shared").store_error = Some("disk full".into());
        let h = run(app);
        let expected = step(lang, ErrorKind::HistoryUnavailable);
        assert!(
            count(&h, &expected) >= 1,
            "{lang:?}: history error lacks {expected}"
        );

        // The collector banner, absent then refused, in both modes.
        for mode in [UiMode::Advanced, UiMode::Simple] {
            for (reason, expected) in [
                // The button itself, instead of the sentence that points to it.
                (
                    FallbackReason::NoCollector,
                    text(lang, "common.banner.start").to_string(),
                ),
                (
                    FallbackReason::PeerRejected,
                    step(lang, ErrorKind::CollectorRejected),
                ),
            ] {
                let app = app_with(common::fixture_snapshot(), mode, lang);
                app.collector.shared.lock().expect("shared").mode = SourceMode::InProcess(reason);
                let h = run(app);
                assert!(
                    count(&h, &expected) >= 1,
                    "{lang:?} {mode:?} {reason:?}: the banner lacks {expected}"
                );
            }
        }
    }
}

/// Every failure message that was written before U4 ends with the sentence of its kind (the
/// catalogs repeat the sentence where the screen that raises the message is not U4's to edit).
#[test]
fn every_failure_message_shows_its_next_step() {
    let messages: [(&str, ErrorKind); 8] = [
        ("problems.ignore.failed", ErrorKind::IgnoreFailed),
        ("simple.alerts.ignore_failed", ErrorKind::IgnoreFailed),
        ("common.result.partial", ErrorKind::PartialResult),
        ("settings.ai_key_save_failed", ErrorKind::KeyringFailed),
        ("settings.ai_key_delete_failed", ErrorKind::KeyringFailed),
        ("settings.save_failed", ErrorKind::SettingsSaveFailed),
        ("retention.reload_failed", ErrorKind::RetentionReloadFailed),
        ("retention.purge_failed", ErrorKind::PurgeFailed),
    ];
    for lang in LANGS {
        for (key, kind) in messages {
            let message = text(lang, key);
            let sentence = step(lang, kind);
            assert!(
                message.contains(&sentence),
                "{lang:?} {key}: does not carry the sentence of {kind:?}: {sentence}"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Empty states
// ---------------------------------------------------------------------------------------------

#[test]
fn empty_history_offers_to_start_collector() {
    for (lang, sentence, button) in [
        (
            Lang::En,
            "No history yet: the collector is not running",
            "Copy the command",
        ),
        (
            Lang::Fr,
            "Pas encore d'historique : le collecteur n'est pas lancé",
            "Copier la commande",
        ),
    ] {
        let app = app_with(common::fixture_snapshot(), UiMode::Simple, lang);
        let mut h = run(app);
        h.get_by_label_contains(sentence);
        h.get_by_label_contains(AUTOSTART_COMMAND);
        h.get_by_role_and_label(Role::Button, button).click();
        h.step();
        assert_eq!(copied(&h).as_deref(), Some(AUTOSTART_COMMAND), "{lang:?}");
    }

    // Nothing is spawned by the simple mode or the timeline: the one program the interface
    // starts is the collector, from its banner (`ui/collector_start.rs`).
    for (name, source) in [
        ("simple/mod.rs", include_str!("../src/ui/simple/mod.rs")),
        (
            "simple/alerts_feed.rs",
            include_str!("../src/ui/simple/alerts_feed.rs"),
        ),
        (
            "simple/app_card.rs",
            include_str!("../src/ui/simple/app_card.rs"),
        ),
        (
            "simple/app_list.rs",
            include_str!("../src/ui/simple/app_list.rs"),
        ),
        (
            "simple/row_menu.rs",
            include_str!("../src/ui/simple/row_menu.rs"),
        ),
        (
            "simple/preview.rs",
            include_str!("../src/ui/simple/preview.rs"),
        ),
        (
            "simple/access_icons.rs",
            include_str!("../src/ui/simple/access_icons.rs"),
        ),
        (
            "simple/events_window.rs",
            include_str!("../src/ui/simple/events_window.rs"),
        ),
        ("timeline.rs", include_str!("../src/ui/timeline.rs")),
        (
            "help/next_step.rs",
            include_str!("../src/ui/help/next_step.rs"),
        ),
    ] {
        for forbidden in ["Command::new", "std::process", "open_url"] {
            assert!(!source.contains(forbidden), "{name} uses {forbidden}");
        }
    }
}

#[test]
fn no_problems_state_repeats_not_an_antivirus() {
    for (lang, none, reminder) in [
        (Lang::En, "No problem detected", "not an antivirus"),
        (Lang::Fr, "Aucun problème détecté", "n'est pas un antivirus"),
    ] {
        // Advanced view.
        let mut app = app_with(common::fixture_snapshot(), UiMode::Advanced, lang);
        app.tab = Tab::Problems;
        let h = run(app);
        h.get_by_label_contains(none);
        assert!(
            count(&h, reminder) >= 1,
            "{lang:?} problems view: no reminder"
        );

        // Feed of the simple mode.
        let h = run(app_with(common::fixture_snapshot(), UiMode::Simple, lang));
        assert!(count(&h, reminder) >= 1, "{lang:?} alert feed: no reminder");
    }
}

#[test]
fn empty_states_are_never_a_blank_panel() {
    for lang in LANGS {
        // No application, no alert, no history: every part of the simple mode says what is
        // missing and offers something to do.
        let h = run(app_with(Snapshot::default(), UiMode::Simple, lang));
        set_lang(lang);
        let apps_sentence = text(lang, "help_simple.empty.apps");
        assert!(
            count(&h, apps_sentence) >= 1,
            "{lang:?}: empty application list"
        );
        let timeline_title = text(lang, "timeline.empty.title");
        assert!(count(&h, timeline_title) >= 1, "{lang:?}: empty timeline");
        let alerts_reminder = text(lang, "help_simple.empty.alerts_reminder");
        assert!(
            count(&h, alerts_reminder) >= 1,
            "{lang:?}: empty alert feed"
        );
        // The actions: copy the command, and the help icons of the two other states.
        h.get_by_role_and_label(Role::Button, text(lang, "timeline.empty.copy"));
        for topic in [
            HelpTopic::General(kernelpulse::ui::help::GeneralTopic::GettingStarted),
            HelpTopic::General(kernelpulse::ui::help::GeneralTopic::NotAntivirus),
        ] {
            let label = i18n::format_template(
                text(lang, "help.icon.tooltip"),
                &[("topic", topic.title().to_string())],
            );
            assert!(
                count(&h, &label) >= 1,
                "{lang:?}: no help action {label} in the empty states"
            );
        }
    }
}

#[test]
fn first_launch_notice_still_shown_once() {
    let mut first = settings(UiMode::Simple, Lang::En);
    first.not_antivirus_notice_seen = false;
    let mut h = run(App::new_for_test(
        first,
        common::fixture_snapshot(),
        common::temp_db_path(),
    ));
    h.get_by_label("KernelPulse is not an antivirus");
    h.get_by_role_and_label(Role::Button, "Got it").click();
    h.run();
    assert!(
        h.query_by_label("KernelPulse is not an antivirus")
            .is_none()
    );
    let remembered = h.state().settings.read().expect("settings").clone();
    assert!(remembered.not_antivirus_notice_seen);
    let h = run(App::new_for_test(
        remembered,
        common::fixture_snapshot(),
        common::temp_db_path(),
    ));
    assert!(
        h.query_by_label("KernelPulse is not an antivirus")
            .is_none()
    );
}

// ---------------------------------------------------------------------------------------------
// The help topics
// ---------------------------------------------------------------------------------------------

#[test]
fn simple_mode_help_uses_plain_wording() {
    assert!(SimpleTopic::ALL.len() >= 3, "impact, badges, timeline");
    for lang in LANGS {
        set_lang(lang);
        for &topic in SimpleTopic::ALL {
            let help = HelpTopic::Simple(topic);
            let (title, body) = (help.title(), help.body());
            assert!(!title.trim().is_empty() && !body.trim().is_empty());
            assert!(
                !body.contains('{'),
                "{topic:?} {lang:?}: placeholder left: {body}"
            );
            assert_plain(&format!("{topic:?} {lang:?}"), &format!("{title} {body}"));
        }
    }
    // The badges page says what a signature does not mean, and that this is not an antivirus.
    set_lang(Lang::En);
    let badges = HelpTopic::Simple(SimpleTopic::Badges).body().to_lowercase();
    for needle in ["verified", "unsigned", "not an antivirus"] {
        assert!(badges.contains(needle), "badges help lacks {needle:?}");
    }
    set_lang(Lang::Fr);
    let badges = HelpTopic::Simple(SimpleTopic::Badges).body().to_lowercase();
    for needle in ["vérifié", "non signé", "n'est pas un antivirus"] {
        assert!(badges.contains(needle), "FR badges help lacks {needle:?}");
    }
}

/// The smallest whole percentage at which `classify` returns at least `level`, looking at one
/// resource at a time.
fn threshold(level: Impact, cpu: bool) -> u32 {
    (0..=100)
        .find(|&n| {
            let n = n as f32;
            let impact = if cpu {
                Impact::classify(n, 0.0)
            } else {
                Impact::classify(0.0, n)
            };
            impact >= level
        })
        .expect("a threshold below 100 %")
}

#[test]
fn impact_help_thresholds_match_code_constants() {
    let cpu_high = threshold(Impact::High, true);
    let cpu_medium = threshold(Impact::Medium, true);
    let mem_high = threshold(Impact::High, false);
    let mem_medium = threshold(Impact::Medium, false);
    assert!(cpu_medium < cpu_high && mem_medium < mem_high);
    for lang in LANGS {
        set_lang(lang);
        let body = HelpTopic::Simple(SimpleTopic::Impact).body();
        for n in [cpu_high, cpu_medium, mem_high, mem_medium] {
            assert!(
                body.contains(&format!("{n} %")),
                "{lang:?}: the threshold {n} % is not in the impact help: {body}"
            );
        }
        // The words of the three levels are those the list shows.
        for key in [
            "simple.impact.low",
            "simple.impact.medium",
            "simple.impact.high",
        ] {
            assert!(body.contains(text(lang, key)), "{lang:?}: {key} missing");
        }
    }
}

#[test]
fn simple_mode_help_icons_are_reachable() {
    // The list, the card (badges) and the timeline each carry the "?" of their topic.
    let mut app = app_with(common::fixture_snapshot(), UiMode::Simple, Lang::En);
    app.simple.selected = Some("firefox".into());
    let h = run(app);
    set_lang(Lang::En);
    for topic in SimpleTopic::ALL {
        let label = format!("Help: {}", HelpTopic::Simple(*topic).title());
        assert!(
            h.query_all_by_label_contains(&label).count() >= 1,
            "no help icon for {topic:?}"
        );
    }
}
