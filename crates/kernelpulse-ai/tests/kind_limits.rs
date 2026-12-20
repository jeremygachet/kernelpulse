//! Model, effort and answer length of each kind of analysis, against a scripted local server
//! (no network, no real key).

#[path = "support/mock_server.rs"]
#[allow(dead_code)]
mod mock_server;

use std::time::Duration;

use kernelpulse_ai::anthropic::AnthropicProvider;
use kernelpulse_ai::factory::{self, DEFAULT_GEMINI_MODEL};
use kernelpulse_ai::provider::Analysis;
use kernelpulse_ai::subject::{AnalysisKind, effective_effort};
use kernelpulse_ai::{AiProvider, ProviderKind, Timeouts};
use kernelpulse_core::config::{DEFAULT_CLAUDE_MODEL, Settings};
use mock_server::{MockServer, Reply};
use serde_json::{Value, json};

fn claude_ok() -> String {
    json!({
        "model": "claude-test",
        "stop_reason": "end_turn",
        "content": [{"type": "text", "text": "diagnosis"}],
        "usage": {"input_tokens": 10, "output_tokens": 5}
    })
    .to_string()
}

fn provider(server: &MockServer, effort: &str) -> AnthropicProvider {
    AnthropicProvider::new(
        "sk-test".into(),
        "claude-test".into(),
        effort.into(),
        Some(server.base_url.clone()),
        Timeouts {
            connect: Duration::from_secs(2),
            global: Duration::from_secs(5),
        },
    )
}

/// The JSON body of the only request the server saw.
fn sent(server: &MockServer) -> Value {
    let raw = server.requests().remove(0);
    let (_, body) = raw.split_once("\r\n\r\n").expect("a body");
    serde_json::from_str(body).expect("a JSON body")
}

/// Sends one analysis of `kind` and returns what reached the server.
fn send(effort: &str, kind: AnalysisKind, first: bool) -> Value {
    let server = MockServer::start(vec![Reply::Json(200, claude_ok())]);
    let mut p = provider(&server, effort);
    p.set_analysis(Analysis { kind, first });
    p.converse("sys", "ctx", &[]).unwrap();
    sent(&server)
}

#[test]
fn effort_is_the_lower_of_the_setting_and_the_kind() {
    // The setting caps what the kind recommends, and the kind caps the setting.
    assert_eq!(effective_effort("max", AnalysisKind::Alert), "low");
    assert_eq!(effective_effort("high", AnalysisKind::Sheet), "medium");
    assert_eq!(effective_effort("xhigh", AnalysisKind::Report), "high");
    assert_eq!(effective_effort("low", AnalysisKind::Report), "low");
    assert_eq!(effective_effort("medium", AnalysisKind::Report), "medium");
    assert_eq!(effective_effort("low", AnalysisKind::Sheet), "low");
    // A word nobody knows is not trusted: the recommended effort applies.
    assert_eq!(effective_effort("turbo", AnalysisKind::Report), "high");
    assert_eq!(effective_effort("", AnalysisKind::Alert), "low");
}

#[test]
fn the_first_answer_is_limited_by_kind() {
    for (kind, tokens) in [
        (AnalysisKind::Sheet, 4000),
        (AnalysisKind::Alert, 1500),
        (AnalysisKind::Report, 6000),
    ] {
        let body = send("max", kind, true);
        assert_eq!(body["max_tokens"], tokens, "{kind:?}");
        assert_eq!(
            body["output_config"]["effort"],
            effective_effort("max", kind),
            "{kind:?}"
        );
        // What the request already did stays.
        assert_eq!(body["thinking"]["type"], "adaptive");
        assert_eq!(body["fallbacks"], "default");
        assert_eq!(
            body["messages"][0]["content"][0]["cache_control"]["type"],
            "ephemeral"
        );
    }
}

#[test]
fn a_follow_up_keeps_the_limit_it_had() {
    let body = send("max", AnalysisKind::Alert, false);
    assert_eq!(body["max_tokens"], 16000);
    assert_eq!(body["output_config"]["effort"], "low");
}

#[test]
fn a_provider_told_nothing_behaves_as_before() {
    let server = MockServer::start(vec![Reply::Json(200, claude_ok())]);
    provider(&server, "xhigh")
        .converse("sys", "ctx", &[])
        .unwrap();
    let body = sent(&server);
    assert_eq!(body["max_tokens"], 16000);
    assert_eq!(body["output_config"]["effort"], "xhigh");
}

#[test]
fn the_connection_test_does_not_change() {
    let server = MockServer::start(vec![Reply::Json(200, claude_ok())]);
    let mut p = provider(&server, "high");
    p.set_analysis(Analysis {
        kind: AnalysisKind::Report,
        first: true,
    });
    p.test_connection().unwrap();
    let body = sent(&server);
    assert_eq!(body["max_tokens"], 8);
    assert!(body.get("output_config").is_none());
}

fn with_kind_model(kind: AnalysisKind, model: &str) -> Settings {
    let mut s = Settings::default();
    s.ai_kind_models.insert(
        Settings::kind_model_key(s.ai_provider, kind.key()),
        model.into(),
    );
    s
}

/// The model typed for a kind belongs to the provider it was typed for: after a switch of
/// provider it is not sent to the other one.
#[test]
fn the_model_of_a_kind_follows_its_provider() {
    let mut s = with_kind_model(AnalysisKind::Alert, "claude-small");
    s.ai_provider = ProviderKind::GeminiApi;
    let plan = factory::call_plan(&s, AnalysisKind::Alert);
    assert_eq!(plan.model.as_deref(), Some(DEFAULT_GEMINI_MODEL));
    let alert = factory::for_kind(&s, AnalysisKind::Alert);
    assert!(
        !alert.ai_models.values().any(|m| m == "claude-small"),
        "{:?}",
        alert.ai_models
    );
    // Its own model for Gemini is used for Gemini, and the Claude one stays Claude's.
    s.ai_kind_models.insert(
        Settings::kind_model_key(ProviderKind::GeminiApi, "alert"),
        "gemini-flash".into(),
    );
    let plan = factory::call_plan(&s, AnalysisKind::Alert);
    assert_eq!(plan.model.as_deref(), Some("gemini-flash"));
    s.ai_provider = ProviderKind::ClaudeApi;
    let plan = factory::call_plan(&s, AnalysisKind::Alert);
    assert_eq!(plan.model.as_deref(), Some("claude-small"));
}

/// A name that is not a model name is ignored when it is used, whatever put it there.
#[test]
fn a_model_name_that_is_not_one_is_ignored() {
    for bad in ["two words", "../../v1/other", "m?key=x", "a/b", ""] {
        let s = with_kind_model(AnalysisKind::Alert, bad);
        let plan = factory::call_plan(&s, AnalysisKind::Alert);
        assert_eq!(plan.model.as_deref(), Some(DEFAULT_CLAUDE_MODEL), "{bad:?}");
    }
}

#[test]
fn a_model_set_for_a_kind_replaces_the_provider_model_for_that_kind_only() {
    let s = with_kind_model(AnalysisKind::Alert, "claude-small");
    let alert = factory::for_kind(&s, AnalysisKind::Alert);
    assert_eq!(alert.ai_models[&ProviderKind::ClaudeApi], "claude-small");
    let sheet = factory::for_kind(&s, AnalysisKind::Sheet);
    assert_eq!(
        sheet.ai_models[&ProviderKind::ClaudeApi],
        DEFAULT_CLAUDE_MODEL
    );
    // A blank entry means the provider's model.
    let blank = with_kind_model(AnalysisKind::Alert, "   ");
    let alert = factory::for_kind(&blank, AnalysisKind::Alert);
    assert_eq!(
        alert.ai_models[&ProviderKind::ClaudeApi],
        DEFAULT_CLAUDE_MODEL
    );
}

#[test]
fn the_plan_says_model_and_effort_before_anything_is_sent() {
    let s = Settings {
        ai_effort: "xhigh".into(),
        ..Settings::default()
    };
    let plan = factory::call_plan(&s, AnalysisKind::Alert);
    assert_eq!(plan.model.as_deref(), Some(DEFAULT_CLAUDE_MODEL));
    assert_eq!(plan.effort, Some("low"));

    let s = with_kind_model(AnalysisKind::Report, "claude-big");
    let plan = factory::call_plan(&s, AnalysisKind::Report);
    assert_eq!(plan.model.as_deref(), Some("claude-big"));
    assert_eq!(plan.effort, Some("high"));

    // Gemini and Claude Code have no effort the program can set: the plan says so with `None`.
    let mut s = Settings {
        ai_provider: ProviderKind::GeminiApi,
        ..Settings::default()
    };
    let plan = factory::call_plan(&s, AnalysisKind::Sheet);
    assert_eq!(plan.model.as_deref(), Some(DEFAULT_GEMINI_MODEL));
    assert_eq!(plan.effort, None);
    s.ai_provider = ProviderKind::ClaudeCodeCli;
    let plan = factory::call_plan(&s, AnalysisKind::Sheet);
    assert_eq!(plan.model, None);
    assert_eq!(plan.effort, None);
}
