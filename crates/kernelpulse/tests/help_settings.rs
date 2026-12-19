//! Contextual help of the settings (U3): a permanent helper under each complex field or section,
//! a "?" icon that opens the full explanation, and the inertness of all of it.
//!
//! The Disk writes section belongs to W3: its help is only pointed to, never copied.

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use kernelpulse::i18n::{self, en, fr};
use kernelpulse::ui::help::{HelpTopic, SettingsTopic};
use kernelpulse::ui::{App, Tab};
use kernelpulse_ai::keys::{MemoryStore, SecretStore};
use kernelpulse_ai::{AiProvider, AiReport, ProviderKind, Turn};
use kernelpulse_core::config::UiMode;
use kernelpulse_core::lang::Lang;

fn app_on(tab: Tab, lang: Lang) -> App {
    let mut settings = common::test_settings(None);
    settings.language = Some(lang);
    settings.ui_mode = Some(UiMode::Advanced);
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path());
    app.ai.force_key_present(false);
    app.ai.set_store(Arc::new(MemoryStore::default()));
    app.tab = tab;
    app
}

fn text(lang: Lang, key: &str) -> &'static str {
    i18n::lookup(lang, key).unwrap_or_else(|| panic!("{lang:?}: missing catalog key {key}"))
}

fn body(lang: Lang, topic: SettingsTopic) -> String {
    text(lang, topic.keys().body).to_lowercase()
}

fn count_labels(h: &Harness<'static, App>, needle: &str) -> usize {
    h.query_all_by_label_contains(needle).count()
}

/// The part of a text before its first placeholder.
fn before_placeholder(s: &str) -> &str {
    s.split('{').next().unwrap_or(s)
}

#[test]
fn every_settings_section_has_a_persistent_helper() {
    assert_eq!(SettingsTopic::ALL.len(), 6, "six subjects are explained");
    let mut h = common::harness(app_on(Tab::Settings, Lang::En));
    h.run();
    for &topic in SettingsTopic::ALL {
        let helper = before_placeholder(text(Lang::En, topic.helper_key())).trim();
        assert!(!helper.is_empty(), "{topic:?}: empty helper");
        assert!(
            count_labels(&h, helper) >= 1,
            "{topic:?}: the helper is not shown under its section: {helper}"
        );
        // And the "?" icon opens the full explanation.
        let icon = format!("Help: {}", text(Lang::En, topic.keys().title));
        h.get_by_role_and_label(Role::Button, &icon);
    }
}

#[test]
fn ai_help_states_key_is_in_keyring_and_nothing_is_sent_without_click() {
    let en_body = body(Lang::En, SettingsTopic::Ai);
    for needle in [
        "keyring",
        "never",
        "log",
        "click",
        "masked",
        "can be wrong",
        "claude",
        "gemini",
    ] {
        assert!(en_body.contains(needle), "EN AI help lacks {needle:?}");
    }
    let fr_body = body(Lang::Fr, SettingsTopic::Ai);
    for needle in [
        "trousseau",
        "jamais",
        "journaux",
        "cliquez",
        "masqu",
        "se tromper",
        "claude",
        "gemini",
    ] {
        assert!(fr_body.contains(needle), "FR AI help lacks {needle:?}");
    }
    // The AI tab carries the same permanent helper.
    let mut h = common::harness(app_on(Tab::Ai, Lang::En));
    h.run();
    let helper = before_placeholder(text(Lang::En, SettingsTopic::Ai.helper_key())).trim();
    assert!(count_labels(&h, helper) >= 1, "AI tab: no helper");
}

#[test]
fn retention_help_explains_the_three_tiers() {
    let en_body = body(Lang::En, SettingsTopic::Retention);
    for needle in ["raw", "per minute", "per hour", "ceiling", "estimate"] {
        assert!(
            en_body.contains(needle),
            "EN retention help lacks {needle:?}"
        );
    }
    let fr_body = body(Lang::Fr, SettingsTopic::Retention);
    for needle in ["brut", "par minute", "par heure", "plafond", "estimation"] {
        assert!(
            fr_body.contains(needle),
            "FR retention help lacks {needle:?}"
        );
    }
}

#[test]
fn settings_help_fr_en_present() {
    for &topic in SettingsTopic::ALL {
        let keys = topic.keys();
        for key in [keys.title, keys.body, topic.helper_key()] {
            let (e, f) = (text(Lang::En, key), text(Lang::Fr, key));
            assert!(!e.trim().is_empty() && !f.trim().is_empty(), "{key}: empty");
            assert_ne!(e, f, "{key}: the French text is the English one");
        }
        assert!(keys.title.starts_with("help_settings."), "{keys:?}");
        assert!(keys.body.starts_with("help_settings."), "{keys:?}");
    }
    for entries in [en::help_settings::ENTRIES, fr::help_settings::ENTRIES] {
        assert!(entries.windows(2).all(|w| w[0].0 < w[1].0), "unsorted");
    }
    // Every topic is reachable from the Help panel's catalog.
    for &topic in SettingsTopic::ALL {
        assert!(HelpTopic::all().contains(&HelpTopic::Settings(topic)));
    }
}

#[test]
fn write_help_points_to_the_flush_section_without_duplicating_it() {
    for lang in [Lang::En, Lang::Fr] {
        let flush_body = text(lang, SettingsTopic::Flush.keys().body);
        let section = text(lang, "retention.flush.title");
        assert!(flush_body.contains(section), "{lang:?}: no pointer");
        let w3_help = before_placeholder(text(lang, "retention.flush.help")).trim();
        assert!(!flush_body.contains(w3_help), "{lang:?}: copies W3's help");
    }
    // The permanent helper of the section is W3's own text, not a second one.
    assert!(
        SettingsTopic::Flush
            .helper_key()
            .starts_with("retention.flush.")
    );
    let mut h = common::harness(app_on(Tab::Settings, Lang::En));
    h.run();
    let w3 = before_placeholder(text(Lang::En, "retention.flush.help")).trim();
    assert_eq!(count_labels(&h, w3), 1, "the explanation appears once");
}

struct Fake {
    calls: Arc<AtomicUsize>,
}

impl AiProvider for Fake {
    fn converse(&self, _: &str, _: &str, _: &[Turn]) -> anyhow::Result<AiReport> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        anyhow::bail!("must not be called")
    }

    fn test_connection(&self) -> anyhow::Result<String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        anyhow::bail!("must not be called")
    }
}

#[test]
fn settings_help_does_not_trigger_any_provider_call() {
    let builds = Arc::new(AtomicUsize::new(0));
    let calls = Arc::new(AtomicUsize::new(0));
    let mut app = app_on(Tab::Settings, Lang::En);
    let store = Arc::new(MemoryStore::default());
    store.set(ProviderKind::ClaudeApi, "sk-test").unwrap();
    app.ai.set_store(store);
    {
        let (builds, calls) = (builds.clone(), calls.clone());
        app.ai
            .set_provider_builder(Arc::new(move |_settings, _lang| {
                builds.fetch_add(1, Ordering::SeqCst);
                Ok(Box::new(Fake {
                    calls: calls.clone(),
                }) as Box<dyn AiProvider>)
            }));
    }
    let mut h = common::harness(app);
    h.run();
    let mut clicked = 0;
    for tab in [Tab::Settings, Tab::Ai] {
        h.state_mut().tab = tab;
        h.run();
        for &topic in SettingsTopic::ALL {
            let icon = format!("Help: {}", text(Lang::En, topic.keys().title));
            if let Some(button) = h.query_by_role_and_label(Role::Button, &icon) {
                button.click();
                h.run();
                h.run();
                assert!(h.state().help.open, "{topic:?}: the panel did not open");
                clicked += 1;
            }
        }
    }
    assert!(clicked >= 5, "the help icons were not exercised");
    assert_eq!(builds.load(Ordering::SeqCst), 0, "a provider was built");
    assert_eq!(calls.load(Ordering::SeqCst), 0, "a provider was called");
}

#[test]
fn settings_help_has_no_process_data() {
    let names: Vec<String> = common::fixture_snapshot()
        .processes
        .iter()
        .map(|p| p.name.clone())
        .collect();
    for lang in [Lang::En, Lang::Fr] {
        for &topic in SettingsTopic::ALL {
            let keys = topic.keys();
            for key in [keys.title, keys.body, topic.helper_key()] {
                let t = text(lang, key);
                if key.starts_with("help_settings.") {
                    assert!(
                        !t.contains('{'),
                        "{lang:?} {key}: placeholder in a static text"
                    );
                }
                for word in t.split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_') {
                    assert!(
                        !names.iter().any(|n| n == word),
                        "{lang:?} {key}: mentions the process name {word:?}"
                    );
                }
            }
        }
    }
}
