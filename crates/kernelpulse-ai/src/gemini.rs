//! Gemini provider (Google Generative Language API, raw HTTP).

use std::time::Duration;

use anyhow::Result;
use serde_json::{Value, json};

use crate::provider::{AiError, AiProvider, AiReport, Role, Timeouts, Turn, http};

const DEFAULT_BASE_URL: &str = "https://generativelanguage.googleapis.com";

/// Long reasoning: an analysis can take a couple of minutes.
pub const PRODUCTION_TIMEOUTS: Timeouts = Timeouts {
    connect: Duration::from_secs(10),
    global: Duration::from_secs(120),
};

pub struct GeminiProvider {
    api_key: String,
    model: String,
    base_url: String,
    agent: ureq::Agent,
}

impl GeminiProvider {
    /// `base_url` defaults to the public API; tests point it at a local server.
    pub fn new(
        api_key: String,
        model: String,
        base_url: Option<String>,
        timeouts: Timeouts,
    ) -> Self {
        Self {
            api_key,
            model,
            base_url: base_url
                .unwrap_or_else(|| DEFAULT_BASE_URL.to_string())
                .trim_end_matches('/')
                .to_string(),
            agent: http::build_agent(timeouts),
        }
    }

    fn post(&self, body: &Value) -> Result<Value> {
        let url = format!(
            "{}/v1beta/models/{}:generateContent",
            self.base_url,
            path_segment(&self.model)
        );
        http::post_json(
            &self.agent,
            &url,
            &[("x-goog-api-key", &self.api_key)],
            &self.api_key,
            body,
            // Google answers 400 "API key not valid" for a bad key.
            |status, message| {
                (status == 400 && message.to_lowercase().contains("api key"))
                    .then_some(AiError::InvalidKey)
            },
        )
    }
}

/// `value` as one segment of a URL path: everything but the unreserved characters is percent
/// encoded, so that a model typed by the user cannot add a segment, a query or a fragment.
fn path_segment(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Extracts the text and metadata of a `generateContent` response.
pub fn parse_response(v: &Value) -> Result<AiReport> {
    if let Some(reason) = v
        .pointer("/promptFeedback/blockReason")
        .and_then(Value::as_str)
    {
        return Err(AiError::Refused(format!("prompt blocked ({reason})")).into());
    }
    let mut text = v
        .pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default();
    if text.trim().is_empty() {
        return Err(AiError::Malformed("empty response from the model".into()).into());
    }
    if v.pointer("/candidates/0/finishReason")
        .and_then(Value::as_str)
        == Some("MAX_TOKENS")
    {
        text.push_str("\n\n_(truncated response: length limit reached)_");
    }
    Ok(AiReport {
        text,
        model: v
            .get("modelVersion")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        input_tokens: v
            .pointer("/usageMetadata/promptTokenCount")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        output_tokens: v
            .pointer("/usageMetadata/candidatesTokenCount")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    })
}

impl AiProvider for GeminiProvider {
    fn converse(&self, system: &str, dossier: &str, turns: &[Turn]) -> Result<AiReport> {
        let message = |role: &str, text: &str| json!({ "role": role, "parts": [{ "text": text }] });
        let mut contents = vec![message("user", dossier)];
        contents.extend(turns.iter().map(|turn| {
            let role = match turn.role {
                Role::User => "user",
                Role::Assistant => "model",
            };
            message(role, &turn.text)
        }));
        let body = self.post(&json!({
            "systemInstruction": { "parts": [{ "text": system }] },
            "contents": contents,
        }))?;
        parse_response(&body)
    }

    fn test_connection(&self) -> Result<String> {
        self.post(&json!({
            "contents": [{ "role": "user", "parts": [{ "text": "ping" }] }],
            "generationConfig": { "maxOutputTokens": 8 },
        }))?;
        Ok(self.model.clone())
    }
}
