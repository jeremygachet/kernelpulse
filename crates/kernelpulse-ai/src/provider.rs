//! Contract of an AI provider, shared by the Claude API, Gemini API and Claude Code CLI
//! implementations.

use std::time::Duration;

use anyhow::Result;

pub use kernelpulse_core::config::ProviderKind;

/// An AI provider: sends a dossier to a model and returns its diagnosis.
pub trait AiProvider: Send + Sync {
    /// Sends `context` (the dossier) with `system` (the system prompt) and returns the report.
    fn analyze(&self, system: &str, context: &str) -> Result<AiReport>;
    /// Checks that the provider is reachable and the credentials are accepted, as cheaply as
    /// possible. Returns a short description of what was reached (for example the model).
    fn test_connection(&self) -> Result<String>;
}

#[derive(Debug, Clone)]
pub struct AiReport {
    pub text: String,
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

/// Time limits of an HTTP provider. Production values are constants of each provider; tests
/// inject short ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    pub connect: Duration,
    pub global: Duration,
}

/// Failure of a provider. The interface recognizes it with `downcast_ref` and translates it.
/// The messages never contain an API key or a personal path.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AiError {
    #[error("the API key was rejected")]
    InvalidKey,
    #[error("rate limit reached")]
    RateLimited,
    #[error("the provider did not answer in time")]
    Timeout,
    #[error("network error: {0}")]
    Network(String),
    #[error("the provider refused the request: {0}")]
    Refused(String),
    #[error("unexpected response: {0}")]
    Malformed(String),
    #[error("the command line tool is not installed")]
    NotInstalled,
    #[error("the command line tool failed: {0}")]
    CliFailed(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ai_error_is_recognized_by_downcast() {
        let err: anyhow::Error = AiError::RateLimited.into();
        assert_eq!(err.downcast_ref::<AiError>(), Some(&AiError::RateLimited));
    }
}

/// Shared HTTP plumbing of the raw-HTTP providers (Claude, Gemini).
pub(crate) mod http {
    use anyhow::Result;
    use serde_json::Value;

    use super::{AiError, Timeouts};

    pub(crate) fn build_agent(timeouts: Timeouts) -> ureq::Agent {
        ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                .timeout_connect(Some(timeouts.connect))
                .timeout_global(Some(timeouts.global))
                // Read the body of 4xx / 5xx answers: it carries the reason.
                .http_status_as_error(false)
                .build(),
        )
    }

    pub(crate) fn map_transport_error(e: ureq::Error) -> AiError {
        match e {
            ureq::Error::Timeout(_) => AiError::Timeout,
            other => AiError::Network(other.to_string()),
        }
    }

    /// POSTs `body` as JSON and returns the parsed answer. On a non-2xx status,
    /// `classify(status, message)` may return a specific error; otherwise the
    /// default mapping applies (401/403 invalid key, 429 rate limited, else refused).
    /// The API key is redacted from server messages.
    pub(crate) fn post_json(
        agent: &ureq::Agent,
        url: &str,
        headers: &[(&str, &str)],
        api_key: &str,
        body: &Value,
        classify: fn(u16, &str) -> Option<AiError>,
    ) -> Result<Value> {
        let mut req = agent.post(url).header("content-type", "application/json");
        for (name, value) in headers {
            req = req.header(*name, *value);
        }
        let mut resp = req.send(body.to_string()).map_err(map_transport_error)?;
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
            .replace(api_key, "[redacted]");
        Err(classify(status, &message)
            .unwrap_or_else(|| match status {
                401 | 403 => AiError::InvalidKey,
                429 => AiError::RateLimited,
                _ => AiError::Refused(format!("HTTP {status}: {message}")),
            })
            .into())
    }
}
