//! Claude provider (Anthropic Messages API, raw HTTP, no official Rust SDK).

use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use serde_json::{Value, json};

use crate::provider::{AiError, AiProvider, AiReport, Timeouts};

const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
const API_VERSION: &str = "2026-10-21";
/// Automatic server-side fallback if the main model declines the request.
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

/// Adaptive reasoning: an analysis can take several minutes.
const PRODUCTION_TIMEOUTS: Timeouts = Timeouts {
    connect: Duration::from_secs(10),
    global: Duration::from_secs(600),
};

pub struct AnthropicProvider {
    api_key: String,
    model: String,
    effort: String,
    base_url: String,
    agent: ureq::Agent,
}

impl AnthropicProvider {
    pub fn from_env(model: &str, effort: &str) -> Result<Self> {
        let api_key = std::env::var("ANTHROPIC_API_KEY")
            .ok()
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| anyhow!("the ANTHROPIC_API_KEY environment variable is not set"))?;
        Ok(Self::new(
            api_key,
            model.to_string(),
            effort.to_string(),
            None,
            PRODUCTION_TIMEOUTS,
        ))
    }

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
            agent: build_agent(timeouts),
        }
    }

    fn request_body(&self, system_prompt: &str, context: &str) -> Value {
        json!({
            "model": self.model,
            "max_tokens": 16000,
            "thinking": { "type": "adaptive" },
            "output_config": { "effort": self.effort },
            "fallbacks": "default",
            "system": system_prompt,
            "messages": [{ "role": "user", "content": context }],
        })
    }

    /// Sends `body` and returns the parsed JSON answer, or a typed error.
    fn post(&self, body: &Value) -> Result<Value> {
        let mut resp = self
            .agent
            .post(format!("{}/v1/messages", self.base_url))
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", API_VERSION)
            .header("anthropic-beta", FALLBACK_BETA)
            .header("content-type", "application/json")
            .send(body.to_string())
            .map_err(map_transport_error)?;
        let status = resp.status().as_u16();
        let text = resp
            .body_mut()
            .read_to_string()
            .map_err(map_transport_error)?;
        if (200..300).contains(&status) {
            let json = serde_json::from_str(&text)
                .map_err(|_| AiError::Malformed("the response is not valid JSON".into()))?;
            return Ok(json);
        }
        let json: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        let message = json
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("unknown error")
            .replace(&self.api_key, "[redacted]");
        Err(match status {
            401 | 403 => AiError::InvalidKey,
            429 => AiError::RateLimited,
            _ => AiError::Refused(format!("HTTP {status}: {message}")),
        }
        .into())
    }
}

fn build_agent(timeouts: Timeouts) -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_connect(Some(timeouts.connect))
            .timeout_global(Some(timeouts.global))
            // Read the body of 4xx / 5xx answers: it carries the reason.
            .http_status_as_error(false)
            .build(),
    )
}

fn map_transport_error(e: ureq::Error) -> AiError {
    match e {
        ureq::Error::Timeout(_) => AiError::Timeout,
        other => AiError::Network(other.to_string()),
    }
}

/// Extracts the text and metadata of a Messages response.
pub fn parse_response(v: &Value) -> Result<AiReport> {
    if v.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
        let why = v
            .pointer("/stop_details/explanation")
            .and_then(Value::as_str)
            .unwrap_or("no explanation provided");
        bail!("the model declined the request: {why}");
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
        bail!("empty response from the model");
    }
    let mut out = AiReport {
        text,
        model: v
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        input_tokens: v
            .pointer("/usage/input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        output_tokens: v
            .pointer("/usage/output_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    };
    if v.get("stop_reason").and_then(Value::as_str) == Some("max_tokens") {
        out.text
            .push_str("\n\n_(réponse tronquée : limite de longueur atteinte)_");
    }
    Ok(out)
}

impl AiProvider for AnthropicProvider {
    fn analyze(&self, system_prompt: &str, context: &str) -> Result<AiReport> {
        let body = self.post(&self.request_body(system_prompt, context))?;
        parse_response(&body)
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
    fn request_uses_adaptive_thinking_and_fallbacks() {
        let p = AnthropicProvider::new(
            "x".into(),
            "claude-opus-5-5".into(),
            "high".into(),
            None,
            PRODUCTION_TIMEOUTS,
        );
        let b = p.request_body("sys", "ctx");
        assert_eq!(b["thinking"]["type"], "adaptive");
        assert_eq!(b["output_config"]["effort"], "high");
        assert_eq!(b["fallbacks"], "default");
        assert_eq!(b["messages"][0]["content"], "ctx");
    }
}
