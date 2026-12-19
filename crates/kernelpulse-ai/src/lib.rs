//! AI analysis of a process, a program, an alert or the machine ([`subject::AiSubject`]).
//!
//! 1. [`context::build`] (or `context_program`, `context_alert`, `context_machine`) assembles a
//!    text dossier (identity, redacted command line, history, anomalies); the user sees it
//!    before anything is sent.
//! 2. An [`AiProvider`] sends it to the model, with the turns of the conversation so far, and
//!    returns the next answer in Markdown. The first one is a short sheet ([`sheet`]).

#![forbid(unsafe_code)]

pub mod anthropic;
pub mod claude_cli;
pub mod context;
pub mod context_alert;
pub mod context_machine;
pub mod context_program;
pub mod factory;
pub mod gemini;
pub mod keys;
pub mod prompt;
pub mod provider;
pub mod redact;
pub mod sheet;
pub mod subject;

pub use prompt::system_prompt;
pub use provider::{AiError, AiProvider, AiReport, ProviderKind, Role, Timeouts, Turn};
pub use subject::{AiSubject, AlertRef, AnalysisKind};
