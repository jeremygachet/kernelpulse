//! HTTP providers against a scripted local server (no network, no real key).

#[path = "support/mock_server.rs"]
mod mock_server;

use std::time::{Duration, Instant};

use kernelpulse_ai::anthropic::AnthropicProvider;
use kernelpulse_ai::gemini::GeminiProvider;
use kernelpulse_ai::{AiError, AiProvider, Timeouts, Turn};
use mock_server::{MockServer, Reply};
use serde_json::{Value, json};

const KEY: &str = "sk-test-SECRET-1234567890";

fn fast() -> Timeouts {
    Timeouts {
        connect: Duration::from_secs(2),
        global: Duration::from_secs(5),
    }
}

fn claude(server: &MockServer, t: Timeouts) -> AnthropicProvider {
    AnthropicProvider::new(
        KEY.into(),
        "claude-test".into(),
        "high".into(),
        Some(server.base_url.clone()),
        t,
    )
}

fn gemini(server: &MockServer, t: Timeouts) -> GeminiProvider {
    GeminiProvider::new(
        KEY.into(),
        "gemini-test".into(),
        Some(server.base_url.clone()),
        t,
    )
}

fn claude_ok() -> String {
    json!({
        "model": "claude-test",
        "stop_reason": "end_turn",
        "content": [{"type": "text", "text": "diagnosis"}],
        "usage": {"input_tokens": 10, "output_tokens": 5}
    })
    .to_string()
}

fn err_of(r: anyhow::Result<impl std::fmt::Debug>) -> AiError {
    r.unwrap_err()
        .downcast_ref::<AiError>()
        .cloned()
        .expect("an AiError")
}

#[test]
fn claude_parses_ok() {
    let s = MockServer::start(vec![Reply::Json(200, claude_ok())]);
    let r = claude(&s, fast()).converse("sys", "ctx", &[]).unwrap();
    assert_eq!(r.text, "diagnosis");
    assert_eq!((r.input_tokens, r.output_tokens), (10, 5));
}

#[test]
fn claude_refusal_is_error() {
    let body = json!({
        "stop_reason": "refusal",
        "stop_details": {"explanation": "no"},
        "content": []
    })
    .to_string();
    let s = MockServer::start(vec![Reply::Json(200, body)]);
    let e = claude(&s, fast()).converse("sys", "ctx", &[]).unwrap_err();
    assert!(e.to_string().contains("declined"));
}

#[test]
fn claude_sends_adaptive_thinking_and_fallbacks() {
    let s = MockServer::start(vec![Reply::Json(200, claude_ok())]);
    claude(&s, fast()).converse("sys", "ctx", &[]).unwrap();
    let req = s.requests().remove(0);
    assert!(req.contains(r#""thinking":{"type":"adaptive"}"#), "{req}");
    assert!(req.contains(r#""fallbacks":"default""#), "{req}");
    assert!(req.to_lowercase().contains("x-api-key: "), "{req}");
}

#[test]
fn gemini_parses_candidates_text() {
    let body = json!({
        "candidates": [{"content": {"parts": [{"text": "hello "}, {"text": "world"}]}}],
        "usageMetadata": {"promptTokenCount": 7, "candidatesTokenCount": 3},
        "modelVersion": "gemini-test"
    })
    .to_string();
    let s = MockServer::start(vec![Reply::Json(200, body)]);
    let r = gemini(&s, fast()).converse("sys", "ctx", &[]).unwrap();
    assert_eq!(r.text, "hello world");
    assert_eq!((r.input_tokens, r.output_tokens), (7, 3));
    let req = s.requests().remove(0);
    assert!(
        req.starts_with("POST /v1beta/models/gemini-test:generateContent"),
        "{req}"
    );
    assert!(req.to_lowercase().contains("x-goog-api-key: "), "{req}");
    assert!(req.contains("systemInstruction"), "{req}");
    assert!(req.contains("contents"), "{req}");
}

/// The model is typed by the user: it is one segment of the path, whatever it holds.
#[test]
fn gemini_model_never_goes_unescaped_into_the_path() {
    let body = json!({
        "candidates": [{"content": {"parts": [{"text": "ok"}]}}],
        "modelVersion": "x"
    })
    .to_string();
    let s = MockServer::start(vec![Reply::Json(200, body)]);
    GeminiProvider::new(
        KEY.into(),
        "evil/../x?key=y#z w".into(),
        Some(s.base_url.clone()),
        fast(),
    )
    .converse("sys", "ctx", &[])
    .unwrap();
    let req = s.requests().remove(0);
    let line = req.lines().next().unwrap_or_default();
    assert_eq!(
        line.split(' ').nth(1),
        Some("/v1beta/models/evil%2F..%2Fx%3Fkey%3Dy%23z%20w:generateContent"),
        "{line}"
    );
}

#[test]
fn gemini_blocked_prompt_is_error() {
    let body = json!({"promptFeedback": {"blockReason": "SAFETY"}}).to_string();
    let s = MockServer::start(vec![Reply::Json(200, body)]);
    let e = gemini(&s, fast()).converse("sys", "ctx", &[]).unwrap_err();
    assert!(matches!(
        e.downcast_ref::<AiError>(),
        Some(AiError::Refused(m)) if m.contains("SAFETY")
    ));
}

#[test]
fn http_401_maps_to_invalid_key() {
    let body = json!({"error": {"message": "bad key"}}).to_string();
    let s = MockServer::start(vec![Reply::Json(401, body.clone()), Reply::Json(401, body)]);
    assert_eq!(
        err_of(claude(&s, fast()).converse("s", "c", &[])),
        AiError::InvalidKey
    );
    assert_eq!(
        err_of(gemini(&s, fast()).converse("s", "c", &[])),
        AiError::InvalidKey
    );
}

#[test]
fn http_429_maps_to_rate_limited() {
    let body = json!({"error": {"message": "slow down"}}).to_string();
    let s = MockServer::start(vec![Reply::Json(429, body.clone()), Reply::Json(429, body)]);
    assert_eq!(
        err_of(claude(&s, fast()).converse("s", "c", &[])),
        AiError::RateLimited
    );
    assert_eq!(
        err_of(gemini(&s, fast()).converse("s", "c", &[])),
        AiError::RateLimited
    );
}

#[test]
fn timeout_returns_error_without_hang() {
    let s = MockServer::start(vec![Reply::Mute(Duration::from_secs(6))]);
    let t = Timeouts {
        connect: Duration::from_secs(2),
        global: Duration::from_secs(2),
    };
    let start = Instant::now();
    let e = err_of(claude(&s, t).converse("s", "c", &[]));
    assert_eq!(e, AiError::Timeout);
    assert!(
        start.elapsed() < Duration::from_secs(3),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn key_never_in_error_messages() {
    // The key shows up in the server's error text: it must not leak into any AiError.
    let leaky = json!({"error": {"message": format!("invalid key {KEY}")}}).to_string();
    let s = MockServer::start(vec![
        Reply::Json(401, leaky.clone()),
        Reply::Json(429, leaky.clone()),
        Reply::Json(500, leaky.clone()),
        Reply::Json(500, leaky),
        Reply::Json(200, "not json".into()),
        Reply::Json(200, "not json".into()),
    ]);
    let c = claude(&s, fast());
    let g = gemini(&s, fast());
    let errors = [
        err_of(c.converse("s", "c", &[])),
        err_of(c.converse("s", "c", &[])),
        err_of(c.converse("s", "c", &[])),
        err_of(g.converse("s", "c", &[])),
        err_of(c.converse("s", "c", &[])),
        err_of(g.converse("s", "c", &[])),
    ];
    for e in errors {
        assert!(!e.to_string().contains(KEY), "{e}");
        assert!(!format!("{e:?}").contains(KEY), "{e:?}");
    }
    // Unreachable server: the transport error must not contain the key either.
    let dead = AnthropicProvider::new(
        KEY.into(),
        "m".into(),
        "high".into(),
        Some("http://127.0.0.1:1".into()),
        fast(),
    );
    let e = err_of(dead.converse("s", "c", &[]));
    assert!(!e.to_string().contains(KEY), "{e}");
}

/// The JSON body of a recorded request.
fn body_of(request: &str) -> Value {
    let (_, body) = request.split_once("\r\n\r\n").expect("a body");
    serde_json::from_str(body).expect("a JSON body")
}

fn conversation() -> Vec<Turn> {
    vec![
        Turn::assistant("the sheet"),
        Turn::user("first question"),
        Turn::assistant("first answer"),
        Turn::user("second question"),
    ]
}

#[test]
fn claude_receives_the_dossier_then_every_turn_in_order() {
    let s = MockServer::start(vec![Reply::Json(200, claude_ok())]);
    claude(&s, fast())
        .converse("sys", "the dossier", &conversation())
        .unwrap();
    let body = body_of(&s.requests()[0]);
    assert_eq!(
        body["messages"],
        json!([
            {"role": "user", "content": [{
                "type": "text",
                "text": "the dossier",
                "cache_control": {"type": "ephemeral"}
            }]},
            {"role": "assistant", "content": "the sheet"},
            {"role": "user", "content": "first question"},
            {"role": "assistant", "content": "first answer"},
            {"role": "user", "content": "second question"},
        ])
    );
    assert_eq!(body["system"], "sys");
}

/// `input_tokens` leaves out what went through the cache: the count shown to the user is the
/// whole input.
#[test]
fn claude_counts_the_cached_input_tokens() {
    let body = json!({
        "model": "claude-test",
        "stop_reason": "end_turn",
        "content": [{"type": "text", "text": "diagnosis"}],
        "usage": {
            "input_tokens": 10,
            "cache_read_input_tokens": 2000,
            "cache_creation_input_tokens": 300,
            "output_tokens": 5
        }
    })
    .to_string();
    let s = MockServer::start(vec![Reply::Json(200, body)]);
    let r = claude(&s, fast()).converse("sys", "ctx", &[]).unwrap();
    assert_eq!((r.input_tokens, r.output_tokens), (2310, 5));
}

#[test]
fn gemini_receives_the_dossier_then_every_turn_in_order() {
    let reply = json!({
        "candidates": [{"content": {"parts": [{"text": "ok"}]}}],
        "modelVersion": "gemini-test"
    })
    .to_string();
    let s = MockServer::start(vec![Reply::Json(200, reply)]);
    gemini(&s, fast())
        .converse("sys", "the dossier", &conversation())
        .unwrap();
    let body = body_of(&s.requests()[0]);
    assert_eq!(
        body["contents"],
        json!([
            {"role": "user", "parts": [{"text": "the dossier"}]},
            {"role": "model", "parts": [{"text": "the sheet"}]},
            {"role": "user", "parts": [{"text": "first question"}]},
            {"role": "model", "parts": [{"text": "first answer"}]},
            {"role": "user", "parts": [{"text": "second question"}]},
        ])
    );
}
