//! Gemini provider (Google Generative Language API, raw HTTP).

use std::time::Duration;

use anyhow::Result;
use serde_json::{Value, json};

use crate::provider::{AiError, AiProvider, AiReport, Timeouts};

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
            agent: ureq::Agent::new_with_config(
                ureq::Agent::config_builder()
                    .timeout_connect(Some(timeouts.connect))
                    .timeout_global(Some(timeouts.global))
                    // Read the body of 4xx / 5xx answers: it carries the reason.
                    .http_status_as_error(false)
                    .build(),
            ),
        }
    }

    fn post(&self, body: &Value) -> Result<Value> {
        let url = format!(
            "{}/v1beta/models/{}:generateContent",
            self.base_url, self.model
        );
        let mut resp = self
            .agent
            .post(url)
            .header("x-goog-api-key", &self.api_key)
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
            // Google answers 400 "API key not valid" for a bad key.
            400 if message.to_lowercase().contains("api key") => AiError::InvalidKey,
            401 | 403 => AiError::InvalidKey,
            429 => AiError::RateLimited,
            _ => AiError::Refused(format!("HTTP {status}: {message}")),
        }
        .into())
    }
}

fn map_transport_error(e: ureq::Error) -> AiError {
    match e {
        ureq::Error::Timeout(_) => AiError::Timeout,
        other => AiError::Network(other.to_string()),
    }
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
    fn analyze(&self, system: &str, context: &str) -> Result<AiReport> {
        let body = self.post(&json!({
            "systemInstruction": { "parts": [{ "text": system }] },
            "contents": [{ "role": "user", "parts": [{ "text": context }] }],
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
