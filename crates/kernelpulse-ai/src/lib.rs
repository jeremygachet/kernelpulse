//! AI analysis of a process.
//!
//! 1. [`context::build`] assembles a text dossier (identity, redacted command line, history,
//!    anomalies); the user sees it before anything is sent.
//! 2. An [`AiProvider`] sends it to the model and returns a Markdown diagnosis.

#![forbid(unsafe_code)]

pub mod anthropic;
pub mod claude_cli;
pub mod context;
pub mod factory;
pub mod gemini;
pub mod keys;
pub mod prompt;
pub mod provider;
pub mod redact;

pub use prompt::system_prompt;
pub use provider::{AiError, AiProvider, AiReport, ProviderKind, Timeouts};
