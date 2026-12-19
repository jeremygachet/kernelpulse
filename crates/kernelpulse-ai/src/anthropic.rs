//! Claude provider (Anthropic Messages API, raw HTTP, no official Rust SDK).

use anyhow::Result;
use serde_json::{Value, json};

use crate::provider::{
    AiError, AiProvider, AiReport, Analysis, Role, Timeouts, Turn, claude_input_tokens, http,
};
use crate::subject::effective_effort;

const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
const API_VERSION: &str = "2026-10-21";
/// Automatic server-side fallback if the main model declines the request.
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// Answer limit of a follow-up question, and of a request nobody told the kind of.
const MAX_TOKENS: u32 = 16000;

pub struct AnthropicProvider {
    api_key: String,
    model: String,
    effort: String,
    base_url: String,
    agent: ureq::Agent,
    /// What the requests are for; `None` keeps the effort of the settings and `MAX_TOKENS`.
    analysis: Option<Analysis>,
}

impl AnthropicProvider {
    /// `base_url` defaults to the public API; tests point it at a local server.
    pub fn new(
        api_key: String,
        model: String,
        effort: String,
        base_url: Option<String>,
        timeouts: Timeouts,
    ) -> Self {
        Self {
            api_key,
            model,
            effort,
            base_url: base_url
                .unwrap_or_else(|| DEFAULT_BASE_URL.to_string())
                .trim_end_matches('/')
                .to_string(),
            agent: http::build_agent(timeouts),
            analysis: None,
        }
    }

    /// The dossier is the same for the whole conversation, so it is the cached prefix: the next
    /// questions read it from the cache (within its lifetime) instead of paying for it again.
    fn request_body(&self, system_prompt: &str, dossier: &str, turns: &[Turn]) -> Value {
        let mut messages = vec![json!({
            "role": "user",
            "content": [{
                "type": "text",
                "text": dossier,
                "cache_control": { "type": "ephemeral" },
            }],
        })];
        messages.extend(turns.iter().map(|turn| {
            let role = match turn.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            json!({ "role": role, "content": turn.text })
        }));
        let (effort, max_tokens) = match self.analysis {
            Some(a) => (
                effective_effort(&self.effort, a.kind),
                if a.first {
                    a.kind.max_tokens()
                } else {
                    MAX_TOKENS
                },
            ),
            None => (self.effort.as_str(), MAX_TOKENS),
        };
        json!({
            "model": self.model,
            "max_tokens": max_tokens,
            "thinking": { "type": "adaptive" },
            "output_config": { "effort": effort },
            "fallbacks": "default",
            "system": system_prompt,
            "messages": messages,
        })
    }

    /// Sends `body` and returns the parsed JSON answer, or a typed error.
    fn post(&self, body: &Value) -> Result<Value> {
        http::post_json(
            &self.agent,
            &format!("{}/v1/messages", self.base_url),
            &[
                ("x-api-key", &self.api_key),
                ("anthropic-version", API_VERSION),
                ("anthropic-beta", FALLBACK_BETA),
            ],
            &self.api_key,
            body,
            |_, _| None,
        )
    }
}

/// Extracts the text and metadata of a Messages response.
pub fn parse_response(v: &Value) -> Result<AiReport> {
    if v.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
        let why = v
            .pointer("/stop_details/explanation")
            .and_then(Value::as_str)
            .unwrap_or("no explanation provided");
        return Err(AiError::Refused(format!("the model declined to answer ({why})")).into());
    }
    let text = v
        .get("content")
        .and_then(Value::as_array)
        .map(|blocks| {
            blocks
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default();
    if text.trim().is_empty() {
        return Err(AiError::Malformed("empty response from the model".into()).into());
    }
    let mut out = AiReport {
        text,
        model: v
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        input_tokens: claude_input_tokens(v.get("usage")),
        output_tokens: v
            .pointer("/usage/output_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    };
    if v.get("stop_reason").and_then(Value::as_str) == Some("max_tokens") {
        // Same English marker as the Gemini provider: no interface language leaks into the
        // report text.
        out.text
            .push_str("\n\n_(truncated response: length limit reached)_");
    }
    Ok(out)
}

impl AiProvider for AnthropicProvider {
    fn converse(&self, system: &str, dossier: &str, turns: &[Turn]) -> Result<AiReport> {
        let body = self.post(&self.request_body(system, dossier, turns))?;
        parse_response(&body)
    }

    fn set_analysis(&mut self, analysis: Analysis) {
        self.analysis = Some(analysis);
    }

    fn test_connection(&self) -> Result<String> {
        // Smallest possible request: no reasoning, a handful of output tokens.
        self.post(&json!({
            "model": self.model,
            "max_tokens": 8,
            "messages": [{ "role": "user", "content": "ping" }],
        }))?;
        Ok(self.model.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn parses_text_blocks_and_usage() {
        let v = json!({
            "model": "claude-opus-5-5",
            "stop_reason": "end_turn",
            "content": [
                {"type": "thinking", "thinking": ""},
                {"type": "text", "text": "## Identification\n"},
                {"type": "text", "text": "Serveur web."}
            ],
            "usage": {"input_tokens": 1200, "output_tokens": 300}
        });
        let r = parse_response(&v).unwrap();
        assert_eq!(r.text, "## Identification\nServeur web.");
        assert_eq!((r.input_tokens, r.output_tokens), (1200, 300));
    }

    #[test]
    fn refusal_is_an_error() {
        let v = json!({
            "stop_reason": "refusal",
            "stop_details": {"type": "refusal", "category": "cyber", "explanation": "non"},
            "content": []
        });
        assert!(
            parse_response(&v)
                .unwrap_err()
                .to_string()
                .contains("declined")
        );
    }

    #[test]
    fn refusal_is_a_typed_error() {
        // CR60: the interface translates `AiError`, not free text.
        let v = json!({
            "stop_reason": "refusal",
            "stop_details": {"explanation": "non"},
            "content": []
        });
        let e = parse_response(&v).unwrap_err();
        assert!(matches!(
            e.downcast_ref::<AiError>(),
            Some(AiError::Refused(why)) if why.contains("non")
        ));
    }

    #[test]
    fn empty_response_is_a_typed_error() {
        let v =
            json!({"stop_reason": "end_turn", "content": [{"type": "thinking", "thinking": ""}]});
        let e = parse_response(&v).unwrap_err();
        assert!(matches!(
            e.downcast_ref::<AiError>(),
            Some(AiError::Malformed(_))
        ));
    }

    #[test]
    fn truncation_notice_is_english_code_text() {
        // CR27: no French text is hard-coded in the report whatever the interface language.
        let v = json!({
            "stop_reason": "max_tokens",
            "content": [{"type": "text", "text": "partial"}],
        });
        let r = parse_response(&v).unwrap();
        assert!(r.text.starts_with("partial"));
        assert!(r.text.is_ascii(), "{}", r.text);
        assert!(r.text.contains("truncated"), "{}", r.text);
    }

    #[test]
    fn request_uses_adaptive_thinking_and_fallbacks() {
        let p = AnthropicProvider::new(
            "x".into(),
            "claude-opus-5-5".into(),
            "high".into(),
            None,
            Timeouts {
                connect: Duration::from_secs(10),
                global: Duration::from_secs(600),
            },
        );
        let b = p.request_body("sys", "ctx", &[]);
        assert_eq!(b["thinking"]["type"], "adaptive");
        assert_eq!(b["output_config"]["effort"], "high");
        assert_eq!(b["fallbacks"], "default");
        assert_eq!(b["messages"][0]["content"][0]["text"], "ctx");
    }
}
