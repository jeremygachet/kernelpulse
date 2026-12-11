//! Owned by T02b; extended by T16.
//!
//! English catalog, domain `ai`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("ai.copy", "Copy the report"),
    ("ai.dossier", "Dossier sent to the model"),
    ("ai.failed", "Analysis failed: {error}"),
    ("ai.gone", "Process {pid} no longer exists."),
    (
        "ai.intro",
        "Model: {model} (effort {effort}). Nothing is sent without your click: the dossier sent is shown below, with command-line secrets and user names masked.",
    ),
    (
        "ai.no_key",
        "Set the ANTHROPIC_API_KEY environment variable then restart the application to enable the analysis.",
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
    ("ai.send", "Send to Claude"),
    (
        "ai.send_disabled",
        "Prepare the dossier first (and set the API key).",
    ),
    ("ai.target", "Target: {label}"),
    ("ai.thread_stopped", "the analysis thread stopped"),
    ("ai.title", "AI analysis of a process"),
];
