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
