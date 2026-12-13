//! The "what to do" sentence of every error message the interface can show.
//!
//! [`ErrorKind`] has one variant per known error and [`ErrorKind::key`] is an exhaustive `match`:
//! an error added later cannot compile without its catalog key (the French and English texts are
//! checked by the `error_next_step_is_translated_fr_en` test). The sentences are static texts,
//! never built from process data.

use kernelpulse_ai::AiError;
use kernelpulse_core::actions::ActionError;

use crate::i18n;

/// A known error, for which the interface says what to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    /// The confirmation was not given the exact process name.
    ActionNeedsName,
    /// The action failed for a reason given by the system.
    ActionFailed,
    /// The process belongs to another user, or the system protects it.
    ActionPermissionDenied,
    /// The number of the process now belongs to another program.
    ActionPidReused,
    /// The process already closed.
    ActionProcessGone,
    /// The system has no such action.
    ActionUnsupported,
    /// The Claude Code command failed.
    AiCliFailed,
    /// The provider rejected the API key.
    AiInvalidKey,
    /// The provider sent an unexpected answer.
    AiMalformed,
    /// The provider could not be reached.
    AiNetwork,
    /// No API key is available.
    AiNoKey,
    /// Claude Code is not installed.
    AiNotInstalled,
    /// The provider's rate limit was reached.
    AiRateLimited,
    /// The provider refused the request.
    AiRefused,
    /// The analysis stopped without an answer.
    AiThreadStopped,
    /// The provider did not answer in time.
    AiTimeout,
    /// The collector is not running.
    CollectorAbsent,
    /// Something answers where the collector should, and it is not the collector.
    CollectorRejected,
    /// Some measures of the diagnostic are limited on this system.
    DiagnosticPartial,
    /// The history cannot be written.
    HistoryUnavailable,
}

impl ErrorKind {
    /// Every known error, in alphabetical order of its key.
    pub const ALL: &'static [ErrorKind] = &[
        ErrorKind::ActionFailed,
        ErrorKind::ActionNeedsName,
        ErrorKind::ActionPermissionDenied,
        ErrorKind::ActionPidReused,
        ErrorKind::ActionProcessGone,
        ErrorKind::ActionUnsupported,
        ErrorKind::AiCliFailed,
        ErrorKind::AiInvalidKey,
        ErrorKind::AiMalformed,
        ErrorKind::AiNetwork,
        ErrorKind::AiNoKey,
        ErrorKind::AiNotInstalled,
        ErrorKind::AiRateLimited,
        ErrorKind::AiRefused,
        ErrorKind::AiThreadStopped,
        ErrorKind::AiTimeout,
        ErrorKind::CollectorAbsent,
        ErrorKind::CollectorRejected,
        ErrorKind::DiagnosticPartial,
        ErrorKind::HistoryUnavailable,
    ];

    /// Catalog key (domain `help_simple`) of the sentence.
    pub const fn key(self) -> &'static str {
        match self {
            ErrorKind::ActionFailed => "help_simple.next.action_failed",
            ErrorKind::ActionNeedsName => "help_simple.next.action_needs_name",
            ErrorKind::ActionPermissionDenied => "help_simple.next.action_permission_denied",
            ErrorKind::ActionPidReused => "help_simple.next.action_pid_reused",
            ErrorKind::ActionProcessGone => "help_simple.next.action_process_gone",
            ErrorKind::ActionUnsupported => "help_simple.next.action_unsupported",
            ErrorKind::AiCliFailed => "help_simple.next.ai_cli_failed",
            ErrorKind::AiInvalidKey => "help_simple.next.ai_invalid_key",
            ErrorKind::AiMalformed => "help_simple.next.ai_malformed",
            ErrorKind::AiNetwork => "help_simple.next.ai_network",
            ErrorKind::AiNoKey => "help_simple.next.ai_no_key",
            ErrorKind::AiNotInstalled => "help_simple.next.ai_not_installed",
            ErrorKind::AiRateLimited => "help_simple.next.ai_rate_limited",
            ErrorKind::AiRefused => "help_simple.next.ai_refused",
            ErrorKind::AiThreadStopped => "help_simple.next.ai_thread_stopped",
            ErrorKind::AiTimeout => "help_simple.next.ai_timeout",
            ErrorKind::CollectorAbsent => "help_simple.next.collector_absent",
            ErrorKind::CollectorRejected => "help_simple.next.collector_rejected",
            ErrorKind::DiagnosticPartial => "help_simple.next.diagnostic_partial",
            ErrorKind::HistoryUnavailable => "help_simple.next.history_unavailable",
        }
    }

    /// The kind of an error of an AI provider.
    pub const fn from_ai(error: &AiError) -> Self {
        match error {
            AiError::InvalidKey => ErrorKind::AiInvalidKey,
            AiError::RateLimited => ErrorKind::AiRateLimited,
            AiError::Timeout => ErrorKind::AiTimeout,
            AiError::Network(_) => ErrorKind::AiNetwork,
            AiError::Refused(_) => ErrorKind::AiRefused,
            AiError::Malformed(_) => ErrorKind::AiMalformed,
            AiError::NotInstalled => ErrorKind::AiNotInstalled,
            AiError::CliFailed(_) => ErrorKind::AiCliFailed,
        }
    }

    /// The kind of an error of an action on a process.
    pub const fn from_action(error: &ActionError) -> Self {
        match error {
            ActionError::NeedsTypedName => ErrorKind::ActionNeedsName,
            ActionError::ProcessGone => ErrorKind::ActionProcessGone,
            ActionError::PidReused => ErrorKind::ActionPidReused,
            ActionError::PermissionDenied => ErrorKind::ActionPermissionDenied,
            ActionError::Unsupported => ErrorKind::ActionUnsupported,
            ActionError::Failed(_) => ErrorKind::ActionFailed,
        }
    }
}

/// The "what to do" sentence of `kind`, in the current language.
pub fn next_step(kind: ErrorKind) -> String {
    i18n::tr_key(kind.key()).to_string()
}

/// `message` followed by the sentence that says what to do.
pub fn with_next_step(message: &str, kind: ErrorKind) -> String {
    format!("{message} {}", next_step(kind))
}
