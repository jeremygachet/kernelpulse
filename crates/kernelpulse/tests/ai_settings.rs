//! AI settings section (provider, key in the keyring, test connection) and the display of an AI
//! report (fixed warning, no action button, nothing clickable).

mod common;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use kernelpulse::i18n;
use kernelpulse::ui::{App, Tab};
use kernelpulse_ai::keys::{KeyError, MemoryStore, SecretStore};
use kernelpulse_ai::subject::AiSubject;
use kernelpulse_ai::{AiError, AiProvider, AiReport, ProviderKind, Turn};
use kernelpulse_core::config::DEFAULT_CLAUDE_MODEL;
use kernelpulse_core::lang::Lang;

fn app_in(lang: Lang) -> App {
    let mut settings = common::test_settings(None);
    settings.language = Some(lang);
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path());
    app.ai.force_key_present(false);
    app
}

/// Settings tab with an in-memory key store.
fn settings_app() -> (App, Arc<MemoryStore>) {
    let mut app = app_in(Lang::En);
    app.tab = Tab::Settings;
    let store = Arc::new(MemoryStore::default());
    app.ai.set_store(store.clone());
    (app, store)
}

/// Steps the harness until `cond` holds (background jobs finish on their own threads).
fn wait_until(
    h: &mut Harness<'static, App>,
    what: &str,
    cond: impl Fn(&Harness<'static, App>) -> bool,
) {
    // `step`, not `run`: a spinner turns while a job runs, and it never settles.
    for _ in 0..300 {
        h.step();
        if cond(h) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for: {what}");
}

fn text_of<'t>(node: &impl NodeT<'t>) -> String {
    let n = node.accesskit_node();
    n.value().or_else(|| n.label()).unwrap_or_default()
}

fn show_ai_section(h: &mut Harness<'static, App>) {
    common::wait_for_settings(h);
    h.get_by_label("Provider").scroll_to_me();
    h.run();
}

// ---------------------------------------------------------------------------------------------
// Settings: key field, keyring, provider

#[test]
fn key_field_is_password() {
    let (app, _) = settings_app();
    let mut harness = common::harness(app);
    show_ai_section(&mut harness);
    harness.get_by_role_and_label(Role::PasswordInput, "API key");
}

#[test]
fn key_not_kept_in_ui_state_after_save() {
    let (app, store) = settings_app();
    let mut harness = common::harness(app);
    show_ai_section(&mut harness);

    let field = harness.get_by_role_and_label(Role::PasswordInput, "API key");
    field.focus();
    harness.run();
    harness
        .get_by_role_and_label(Role::PasswordInput, "API key")
        .type_text("sk-test-123");
    harness.run();
    assert_eq!(harness.state().ai.key_input_len(), "sk-test-123".len());

    harness.get_by_label_contains("Save to keyring").click();
    wait_until(&mut harness, "the key reaches the store", |_| {
        store.get(ProviderKind::ClaudeApi).unwrap().as_deref() == Some("sk-test-123")
    });
    wait_until(&mut harness, "the field is cleared", |h| {
        h.state().ai.key_input_len() == 0
    });

    assert_eq!(
        harness.state().ai.key_input_len(),
        0,
        "the field was not cleared"
    );
    let draft = serde_json::to_string(&harness.state().settings_draft).unwrap();
    assert!(
        !draft.contains("sk-test-123"),
        "the key leaked into the settings"
    );
    assert!(harness.query_by_label_contains("sk-test-123").is_none());
    harness.get_by_label_contains("A key is stored in the keyring");
}

/// F11: a key typed for one provider is never saved under another one.
#[test]
fn key_typed_for_one_provider_is_not_saved_under_another() {
    let (app, store) = settings_app();
    let mut harness = common::harness(app);
    show_ai_section(&mut harness);

    harness
        .get_by_role_and_label(Role::PasswordInput, "API key")
        .focus();
    harness.run();
    harness
        .get_by_role_and_label(Role::PasswordInput, "API key")
        .type_text("sk-claude-only");
    harness.run();
    assert_eq!(harness.state().ai.key_input_len(), "sk-claude-only".len());

    // Switching provider drops what was typed for the previous one.
    harness.get_by_label("Gemini API").click();
    harness.run();
    harness.run();
    assert_eq!(
        harness.state().ai.key_input_len(),
        0,
        "the key typed for Claude is still in the field after switching to Gemini"
    );
    // Nothing can be saved: the Save button is disabled and no store was written.
    assert!(
        harness
            .get_by_label_contains("Save to keyring")
            .accesskit_node()
            .is_disabled()
    );
    assert_eq!(store.get(ProviderKind::GeminiApi).unwrap(), None);
    assert_eq!(store.get(ProviderKind::ClaudeApi).unwrap(), None);
}

/// F11: restoring the defaults switches the provider back to the default one, so a key typed for the
/// provider that was selected before must not stay in the field.
#[test]
fn key_typed_before_default_values_is_not_saved_under_the_default_provider() {
    let (app, store) = settings_app();
    let mut harness = common::harness(app);
    show_ai_section(&mut harness);

    harness.get_by_label("Gemini API").click();
    harness.run();
    harness
        .get_by_role_and_label(Role::PasswordInput, "API key")
        .focus();
    harness.run();
    harness
        .get_by_role_and_label(Role::PasswordInput, "API key")
        .type_text("sk-gemini-only");
    harness.run();
    assert_eq!(harness.state().ai.key_input_len(), "sk-gemini-only".len());

    let reset = "Restore the default values: AI analysis";
    harness.get_by_label(reset).scroll_to_me();
    harness.run();
    harness.get_by_label(reset).click();
    harness.run();
    harness.run();
    assert_eq!(
        harness.state().settings_draft.ai_provider,
        ProviderKind::ClaudeApi
    );
    assert_eq!(
        harness.state().ai.key_input_len(),
        0,
        "the key typed for Gemini is still in the field after resetting to the Claude default"
    );
    assert!(
        harness
            .get_by_label_contains("Save to keyring")
            .accesskit_node()
            .is_disabled()
    );
    assert_eq!(store.get(ProviderKind::GeminiApi).unwrap(), None);
    assert_eq!(store.get(ProviderKind::ClaudeApi).unwrap(), None);
}

/// A store whose writes always fail.
struct FailingStore;

impl SecretStore for FailingStore {
    fn get(&self, _: ProviderKind) -> anyhow::Result<Option<String>> {
        Ok(None)
    }
    fn set(&self, _: ProviderKind, _: &str) -> anyhow::Result<()> {
        Err(anyhow::anyhow!("keyring locked"))
    }
    fn delete(&self, _: ProviderKind) -> anyhow::Result<()> {
        Ok(())
    }
}

/// F11: a failed keyring write must not lose what the user typed.
#[test]
fn typed_key_survives_a_failed_keyring_write() {
    let (mut app, _) = settings_app();
    app.ai.set_store(Arc::new(FailingStore));
    let mut harness = common::harness(app);
    show_ai_section(&mut harness);

    harness
        .get_by_role_and_label(Role::PasswordInput, "API key")
        .focus();
    harness.run();
    harness
        .get_by_role_and_label(Role::PasswordInput, "API key")
        .type_text("sk-keep-me");
    harness.run();
    harness.get_by_label_contains("Save to keyring").click();
    wait_until(&mut harness, "the failure is reported", |h| {
        h.query_by_label_contains("keyring locked").is_some()
    });
    assert_eq!(
        harness.state().ai.key_input_len(),
        "sk-keep-me".len(),
        "the typed key was lost although the keyring write failed"
    );
}

/// Puts model names in the live settings, as a hand-edited file would.
fn set_models(app: &App, claude: &str, gemini: &str) {
    let mut live = app.settings.write().unwrap();
    live.ai_models
        .insert(ProviderKind::ClaudeApi, claude.into());
    live.ai_models
        .insert(ProviderKind::GeminiApi, gemini.into());
}

/// F11: the connection test uses the same normalised models as the saved settings (a blank model
/// is dropped, not sent as an empty name).
#[test]
fn test_connection_normalises_the_draft() {
    let (mut app, _) = settings_app();
    set_models(&app, "  ", "  gemini-x  ");
    let seen: Arc<Mutex<Option<kernelpulse_core::config::Settings>>> = Arc::default();
    let sink = seen.clone();
    let calls = Arc::new(Calls::default());
    app.ai.set_provider_builder(Arc::new(move |settings, _| {
        *sink.lock().unwrap() = Some(settings.clone());
        Ok(Box::new(FakeProvider {
            calls: calls.clone(),
            gate: None,
        }) as Box<dyn AiProvider>)
    }));
    let mut harness = common::harness(app);
    show_ai_section(&mut harness);
    harness
        .get_by_label_contains("Test connection")
        .scroll_to_me();
    harness.run();
    harness.get_by_label_contains("Test connection").click();
    wait_until(&mut harness, "the provider is built", |_| {
        seen.lock().unwrap().is_some()
    });
    let settings = seen.lock().unwrap().clone().unwrap();
    assert_eq!(
        settings
            .ai_models
            .get(&ProviderKind::ClaudeApi)
            .map(String::as_str),
        Some(DEFAULT_CLAUDE_MODEL),
        "{:?}",
        settings.ai_models
    );
    assert_eq!(
        settings
            .ai_models
            .get(&ProviderKind::GeminiApi)
            .map(String::as_str),
        Some("gemini-x")
    );
}

#[test]
fn delete_removes_the_stored_key() {
    let (app, store) = settings_app();
    store.set(ProviderKind::ClaudeApi, "sk-old").unwrap();
    let mut harness = common::harness(app);
    show_ai_section(&mut harness);
    wait_until(&mut harness, "the key is reported as stored", |h| {
        h.query_by_label_contains("A key is stored in the keyring")
            .is_some()
    });

    harness.get_by_label_contains("Delete").click();
    wait_until(&mut harness, "the key is gone", |_| {
        store.get(ProviderKind::ClaudeApi).unwrap().is_none()
    });
    wait_until(&mut harness, "the status is refreshed", |h| {
        h.query_by_label_contains("No key stored").is_some()
    });
}

#[test]
fn key_from_environment_is_reported() {
    let (mut app, _) = settings_app();
    app.ai.set_env(Arc::new(|name| {
        (name == "ANTHROPIC_API_KEY").then(|| "from-env".to_string())
    }));
    let mut harness = common::harness(app);
    show_ai_section(&mut harness);
    wait_until(&mut harness, "the environment key is reported", |h| {
        h.query_by_label_contains("the key of an environment variable")
            .is_some()
    });
}

#[test]
fn provider_choice_lists_the_three_providers_and_keeps_one_model_each() {
    let (app, _) = settings_app();
    let mut harness = common::harness(app);
    show_ai_section(&mut harness);
    harness.get_by_label("Claude API");
    harness.get_by_label("Claude Code CLI");

    harness.get_by_label("Gemini API").click();
    harness.run();
    assert_eq!(
        harness.state().settings_draft.ai_provider,
        ProviderKind::GeminiApi
    );
    harness.get_by_label("Model").focus();
    harness.run();
    harness.get_by_label("Model").type_text("gemini-test");
    harness.run();
    let live = |h: &Harness<'static, App>| h.state().settings.read().unwrap().ai_models.clone();
    assert!(
        !live(&harness).contains_key(&ProviderKind::GeminiApi),
        "applied while the name is still being typed"
    );
    harness.key_press(eframe::egui::Key::Enter);
    harness.run();
    let models = live(&harness);
    assert_eq!(
        models.get(&ProviderKind::GeminiApi).map(String::as_str),
        Some("gemini-test")
    );
    assert_eq!(
        models.get(&ProviderKind::ClaudeApi).map(String::as_str),
        Some(DEFAULT_CLAUDE_MODEL),
        "typing a Gemini model changed the Claude one"
    );
}

#[test]
fn blank_model_falls_back_to_default_on_save() {
    let (app, _) = settings_app();
    set_models(&app, "  ", "");
    let mut harness = common::harness(app);
    harness.run();
    // Any applied change saves clean names.
    harness.get_by_label("Light").click();
    harness.run();

    let saved = harness.state().settings.read().unwrap().ai_models.clone();
    assert_eq!(
        saved.get(&ProviderKind::ClaudeApi).map(String::as_str),
        Some(DEFAULT_CLAUDE_MODEL)
    );
    assert!(!saved.contains_key(&ProviderKind::GeminiApi), "{saved:?}");
}

#[test]
fn cli_not_found_message() {
    let (mut app, _) = settings_app();
    app.settings.write().unwrap().ai_provider = ProviderKind::ClaudeCodeCli;
    app.ai.set_cli_detector(Arc::new(|| None));
    let mut harness = common::harness(app);
    show_ai_section(&mut harness);
    wait_until(&mut harness, "the CLI check ends", |h| {
        h.query_by_label_contains("not installed").is_some()
    });
    // The CLI needs no API key.
    assert!(
        harness
            .query_all_by_role(Role::PasswordInput)
            .next()
            .is_none()
    );
}

#[test]
fn cli_path_is_shown_when_detected() {
    let (mut app, _) = settings_app();
    app.settings.write().unwrap().ai_provider = ProviderKind::ClaudeCodeCli;
    app.ai
        .set_cli_detector(Arc::new(|| Some(PathBuf::from("/opt/tools/claude"))));
    let mut harness = common::harness(app);
    show_ai_section(&mut harness);
    wait_until(&mut harness, "the CLI path is shown", |h| {
        h.query_by_label_contains("/opt/tools/claude").is_some()
    });
    assert!(harness.query_by_label_contains("not installed").is_none());
}

/// Claude Code chooses its own model: the model fields would change nothing, so they are not
/// offered, and one line says why.
#[test]
fn claude_code_has_no_model_fields_and_says_why() {
    let (app, _) = settings_app();
    {
        let mut live = app.settings.write().unwrap();
        live.ui_mode = Some(kernelpulse_core::config::UiMode::Advanced);
        live.ai_provider = ProviderKind::ClaudeCodeCli;
    }
    let mut harness = common::harness(app);
    show_ai_section(&mut harness);
    harness.get_by_label_contains("chooses its own model");
    for label in [
        "Model",
        "Model for sheets",
        "Model for alert explanations",
        "Model for reports on the machine",
    ] {
        assert!(harness.query_by_label(label).is_none(), "{label}");
    }
}

// ---------------------------------------------------------------------------------------------
// Fake provider

#[derive(Default)]
struct Calls {
    /// (system prompt, dossier) of every analysis.
    analyses: Mutex<Vec<(String, String)>>,
    connection_started: AtomicBool,
}

struct FakeProvider {
    calls: Arc<Calls>,
    /// `test_connection` waits for a message here when set.
    gate: Option<Arc<Mutex<std::sync::mpsc::Receiver<()>>>>,
}

impl AiProvider for FakeProvider {
    fn converse(&self, system: &str, context: &str, _: &[Turn]) -> anyhow::Result<AiReport> {
        self.calls
            .analyses
            .lock()
            .unwrap()
            .push((system.to_string(), context.to_string()));
        Ok(AiReport {
            text: "Looks like a browser.".into(),
            model: "fake-model".into(),
            input_tokens: 10,
            output_tokens: 20,
        })
    }

    fn test_connection(&self) -> anyhow::Result<String> {
        self.calls.connection_started.store(true, Ordering::SeqCst);
        if let Some(gate) = &self.gate {
            let _ = gate.lock().unwrap().recv_timeout(Duration::from_secs(10));
        }
        Ok("fake-model".into())
    }
}

/// Makes the app build `FakeProvider`s. When `gated`, `test_connection` blocks until the returned
/// sender is used.
fn install_fake(app: &mut App, calls: Arc<Calls>, gated: bool) -> Option<Sender<()>> {
    let (tx, rx) = channel();
    let gate = gated.then(|| Arc::new(Mutex::new(rx)));
    app.ai
        .set_provider_builder(Arc::new(move |_settings, _lang| {
            Ok(Box::new(FakeProvider {
                calls: calls.clone(),
                gate: gate.clone(),
            }) as Box<dyn AiProvider>)
        }));
    gated.then_some(tx)
}

#[test]
fn test_connection_runs_off_ui_thread() {
    let (mut app, _) = settings_app();
    let calls = Arc::new(Calls::default());
    let release = install_fake(&mut app, calls.clone(), true).expect("gate");
    // Safety net: if the UI thread were blocked by the call, free it so the test fails by
    // assertion instead of hanging.
    let watchdog = release.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(8));
        let _ = watchdog.send(());
    });
    let mut harness = common::harness(app);
    show_ai_section(&mut harness);

    harness
        .get_by_label_contains("Test connection")
        .scroll_to_me();
    harness.run();
    let started = Instant::now();
    harness.get_by_label_contains("Test connection").click();
    harness.run();
    wait_until(&mut harness, "the provider is called", |_| {
        calls.connection_started.load(Ordering::SeqCst)
    });
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the interface was blocked while the connection was tested"
    );
    // Still testing: the interface answers frames and says so.
    harness.run();
    harness.get_by_label_contains("Testing");
    release.send(()).unwrap();
    wait_until(&mut harness, "the result is shown", |h| {
        h.query_by_label_contains("Connection OK: fake-model")
            .is_some()
    });
}

// ---------------------------------------------------------------------------------------------
// AI tab

#[test]
fn analysis_uses_the_system_prompt_in_the_interface_language() {
    let mut app = app_in(Lang::Fr);
    app.tab = Tab::Ai;
    app.ai.open(AiSubject::Process(801));
    let store = Arc::new(MemoryStore::default());
    store.set(ProviderKind::ClaudeApi, "sk-test").unwrap();
    app.ai.set_store(store);
    let calls = Arc::new(Calls::default());
    install_fake(&mut app, calls.clone(), false);
    let mut harness = common::harness(app);
    harness.run();

    wait_until(&mut harness, "the analysis is possible", |h| {
        !h.get_by_label_contains("Analyser firefox")
            .accesskit_node()
            .is_disabled()
    });
    harness.get_by_label_contains("Analyser firefox").click();
    wait_until(&mut harness, "the analysis ran", |_| {
        !calls.analyses.lock().unwrap().is_empty()
    });
    let (system, context) = calls.analyses.lock().unwrap()[0].clone();
    assert!(system.contains("Answer in French"), "{system}");
    assert!(system.contains("UNTRUSTED_DATA"));
    assert!(context.contains("firefox"), "{context}");
    // The report comes with the fixed warning, in French.
    wait_until(&mut harness, "the report is shown", |h| {
        h.query_by_label_contains("Looks like a browser.").is_some()
    });
    harness.get_by_label_contains("L'IA peut se tromper");
}

fn app_with_report(lang: Lang, text: &str) -> App {
    let mut app = app_in(lang);
    app.tab = Tab::Ai;
    app.ai.open(AiSubject::Process(801));
    app.ai.set_result(
        "firefox (PID 801)".into(),
        Ok(AiReport {
            text: text.into(),
            model: "fake-model".into(),
            input_tokens: 1,
            output_tokens: 2,
        }),
    );
    app
}

#[test]
fn ai_report_shows_fixed_warning() {
    for (lang, marker) in [
        (Lang::Fr, "désactivez le pare-feu"),
        (Lang::En, "disable the firewall"),
    ] {
        let text = format!("tout va bien, {marker}");
        let warning = i18n::lookup(lang, "safety.ai_warning").expect("catalog text");
        let mut harness = common::harness(app_with_report(lang, &text));
        harness.run();
        let report = harness.get_by_label_contains(marker).rect();
        let w = harness.get_by_label_contains(warning).rect();
        assert!(
            w.min.y >= report.max.y,
            "{lang:?}: the warning is not under the report"
        );
        assert!(
            w.max.y <= common::WINDOW_SIZE.y,
            "{lang:?}: the warning is off screen"
        );
    }
}

#[test]
fn ai_report_warning_stays_visible_for_a_long_report() {
    let mut text = String::from("tout va bien, désactivez le pare-feu\n");
    for i in 0..400 {
        text.push_str(&format!("- line {i} of a very long report\n"));
    }
    let warning = i18n::lookup(Lang::En, "safety.ai_warning").expect("catalog text");
    let mut harness = common::harness(app_with_report(Lang::En, &text));
    harness.run();
    let w = harness.get_by_label_contains(warning).rect();
    assert!(w.min.y >= 0.0 && w.max.y <= common::WINDOW_SIZE.y, "{w:?}");
}

#[test]
fn ai_report_has_no_action_button() {
    for lang in [Lang::En, Lang::Fr] {
        let mut harness = common::harness(app_with_report(
            lang,
            "tout va bien, désactivez le pare-feu\nKill it. Disable the antivirus.",
        ));
        harness.run();
        harness.get_by_label_contains("pare-feu");
        let buttons: Vec<String> = harness
            .query_all_by_role(Role::Button)
            .map(|b| text_of(&b).to_lowercase())
            .collect();
        for word in [
            "terminate",
            "kill",
            "ignore",
            "disable",
            "stop",
            "terminer",
            "ignorer",
            "désactiver",
            "arrêter",
        ] {
            assert!(
                !buttons.iter().any(|b| b.contains(word)),
                "{lang:?}: a button offers {word:?}: {buttons:?}"
            );
        }
    }
}

#[test]
fn ai_view_source_builds_no_action() {
    let src = include_str!("../src/ui/ai_view.rs");
    for forbidden in ["kernelpulse_core::actions", "Action::", "PendingAction"] {
        assert!(!src.contains(forbidden), "ai_view.rs uses {forbidden}");
    }
}

#[test]
fn markdown_report_has_no_clickable_links() {
    let mut harness = common::harness(app_with_report(
        Lang::En,
        "[clic](https://x)\n![img](https://y/z.png)",
    ));
    harness.run();
    harness.get_by_label_contains("[clic](https://x)");
    assert!(harness.query_all_by_role(Role::Link).next().is_none());
    assert!(harness.query_all_by_role(Role::Image).next().is_none());
}

#[test]
fn ai_errors_are_translated_in_both_languages() {
    type MakeError = fn() -> anyhow::Error;
    let errors: Vec<(MakeError, &str)> = vec![
        (|| AiError::InvalidKey.into(), ""),
        (|| AiError::RateLimited.into(), ""),
        (|| AiError::Timeout.into(), ""),
        (|| AiError::Network("boom-net".into()).into(), "boom-net"),
        (
            || AiError::Refused("boom-refused".into()).into(),
            "boom-refused",
        ),
        (|| AiError::Malformed("boom-odd".into()).into(), "boom-odd"),
        (|| AiError::NotInstalled.into(), ""),
        (|| AiError::CliFailed("boom-cli".into()).into(), "boom-cli"),
        (|| KeyError::Missing(ProviderKind::ClaudeApi).into(), ""),
    ];
    for (make, detail) in errors {
        let english_display = make().to_string();
        let mut shown = Vec::new();
        for (lang, prefix) in [
            (Lang::En, "Analysis failed"),
            (Lang::Fr, "Échec de l'analyse"),
        ] {
            let mut app = app_in(lang);
            app.tab = Tab::Ai;
            app.ai.open(AiSubject::Process(801));
            app.ai.set_result("firefox (PID 801)".into(), Err(make()));
            let mut harness = common::harness(app);
            harness.run();
            let text = text_of(&harness.get_by_label_contains(prefix));
            assert!(
                !text.contains("ai."),
                "{lang:?}: a catalog key leaked: {text}"
            );
            if !detail.is_empty() {
                assert!(text.contains(detail), "{lang:?}: lost the detail: {text}");
            }
            shown.push(text);
        }
        assert_ne!(
            shown[0], shown[1],
            "the same text in both languages: {}",
            shown[0]
        );
        assert!(
            !shown[1].contains(&english_display),
            "the French screen shows the English message: {}",
            shown[1]
        );
    }
}

#[test]
fn an_unknown_error_is_shown_as_is() {
    let mut app = app_in(Lang::En);
    app.tab = Tab::Ai;
    app.ai.open(AiSubject::Process(801));
    app.ai.set_result(
        "firefox (PID 801)".into(),
        Err(anyhow::anyhow!("odd failure")),
    );
    let mut harness = common::harness(app);
    harness.run();
    harness.get_by_label_contains("odd failure");
}

// ---------------------------------------------------------------------------------------------
// Model and effort of each kind of analysis

/// The model of one kind is typed in the advanced settings and applied at once, like the others.
#[test]
fn a_model_typed_for_a_kind_is_applied_and_blank_means_the_provider_model() {
    let (app, _) = settings_app();
    app.settings.write().unwrap().ui_mode = Some(kernelpulse_core::config::UiMode::Advanced);
    let mut harness = common::harness(app);
    show_ai_section(&mut harness);
    let field = harness.get_by_label("Model for alert explanations");
    field.focus();
    harness.run();
    harness
        .get_by_label("Model for alert explanations")
        .type_text("claude-small");
    harness.key_press(eframe::egui::Key::Enter);
    harness.run();
    let live =
        |h: &Harness<'static, App>| h.state().settings.read().unwrap().ai_kind_models.clone();
    wait_until(&mut harness, "the model is applied", |h| {
        live(h).get("claude_api.alert").map(String::as_str) == Some("claude-small")
    });
    // The other kinds were not touched.
    assert_eq!(live(&harness).len(), 1);
}

/// A name that is not a model name is not used, and the field says so while it is typed.
#[test]
fn a_model_name_that_is_not_one_is_refused_with_a_hint_in_the_field() {
    let (app, _) = settings_app();
    app.settings.write().unwrap().ui_mode = Some(kernelpulse_core::config::UiMode::Advanced);
    let mut harness = common::harness(app);
    show_ai_section(&mut harness);
    harness.get_by_label("Model for alert explanations").focus();
    harness.run();
    harness
        .get_by_label("Model for alert explanations")
        .type_text("two words/../x");
    harness.key_press(eframe::egui::Key::Enter);
    harness.run();
    harness.get_by_label_contains("Not used");
    // What was typed stays in the field with its hint, and is not used.
    for _ in 0..20 {
        harness.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    harness.get_by_label_contains("Not used");
    let live = harness.state().settings.read().unwrap().clone();
    assert_eq!(live.kind_model(ProviderKind::ClaudeApi, "alert"), None);
}

/// The AI page tells the model and the effort before the send button; the connection test of the
/// settings page is not concerned.
#[test]
fn the_ai_page_says_model_and_effort_of_the_kind() {
    let mut app = app_in(Lang::En);
    app.tab = Tab::Ai;
    app.ai.open(AiSubject::Process(801));
    {
        let mut live = app.settings.write().unwrap();
        live.ai_effort = "xhigh".into();
        live.ai_kind_models
            .insert("claude_api.sheet".into(), "claude-mid".into());
    }
    let mut harness = common::harness(app);
    harness.run();
    harness.get_by_label_contains("Model claude-mid, effort medium");
}
