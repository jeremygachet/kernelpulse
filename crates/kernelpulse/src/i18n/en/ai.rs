//! Owned by T02b; extended by T16.
//!
//! English catalog, domain `ai`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("ai.copy", "Copy the report"),
    ("ai.dossier", "Dossier sent to the model"),
    (
        "ai.error.cli_failed",
        "The Claude Code command failed: {detail}",
    ),
    (
        "ai.error.invalid_key",
        "The provider rejected the API key. Check it in Settings, AI analysis.",
    ),
    (
        "ai.error.malformed",
        "The provider sent an unexpected answer: {detail}",
    ),
    ("ai.error.network", "Network error: {detail}"),
    (
        "ai.error.no_key",
        "No API key is available for this provider. Add one in Settings, AI analysis.",
    ),
    (
        "ai.error.not_installed",
        "Claude Code is not installed (the claude command was not found).",
    ),
    (
        "ai.error.rate_limited",
        "The provider's rate limit was reached. Try again in a moment.",
    ),
    (
        "ai.error.refused",
        "The provider refused the request: {detail}",
    ),
    ("ai.error.timeout", "The provider did not answer in time."),
    ("ai.failed", "Analysis failed: {error}"),
    ("ai.gone", "Process {pid} no longer exists."),
    (
        "ai.intro",
        "Provider: {provider}. Nothing is sent without your click: the dossier sent is shown below, with command-line secrets and user names masked.",
    ),
    ("ai.model_default", "default"),
    (
        "ai.no_cli",
        "Claude Code is not installed. Install it or pick another provider in Settings, AI analysis.",
    ),
    (
        "ai.no_key",
        "No API key is available for this provider. Add one in Settings, AI analysis.",
    ),
    (
        "ai.pick",
        "Pick a process: right-click in the table then 'Analyze with AI', or use the button of the details panel.",
    ),
    ("ai.prepare", "Prepare / refresh the dossier"),
    ("ai.question", "Question (optional):"),
    (
        "ai.question_hint",
        "e.g. Why has it used so much memory since this morning?",
    ),
    (
        "ai.report",
        "Report for {who} — {model} — {input} input / {output} output tokens",
    ),
    ("ai.running", "Analysis in progress… {n} s"),
    ("ai.send", "Send for analysis"),
    (
        "ai.send_disabled",
        "Prepare the dossier first, and set the provider up in Settings, AI analysis.",
    ),
    ("ai.target", "Target: {label}"),
    ("ai.thread_stopped", "the analysis thread stopped"),
    ("ai.title", "AI analysis of a process"),
];
