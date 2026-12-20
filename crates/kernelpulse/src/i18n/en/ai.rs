//! English catalog, domain `ai`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("ai.analyze", "Analyze {name}"),
    (
        "ai.answer",
        "Answer — {model} — {input} input / {output} output tokens",
    ),
    ("ai.ask", "Ask another question about {name}"),
    (
        "ai.ask_disabled",
        "Type a question first. The provider must be set up in Settings, AI analysis.",
    ),
    ("ai.brief", "In short"),
    ("ai.copy", "Copy the answer"),
    ("ai.copy_code", "Copy"),
    (
        "ai.cost",
        "Question {n} of {max}. Each question sends the dossier and the whole conversation again (≈ {tokens} tokens), so the cost goes up with each one.",
    ),
    ("ai.details", "Details"),
    ("ai.dossier", "See what will be sent (≈ {n} tokens)"),
    (
        "ai.dossier_note",
        "This is the whole dossier, laid out for reading: the technical markers around the values copied from your computer are replaced by a highlight. KernelPulse adds its fixed instructions and, after the first analysis, the conversation. \"Exact text\" shows everything as it is sent.",
    ),
    (
        "ai.ended",
        "This process has ended. The dossier describes it as it was.",
    ),
    (
        "ai.error.cli_failed",
        "The Claude Code command failed: {detail}",
    ),
    ("ai.error.invalid_key", "The provider rejected the API key."),
    (
        "ai.error.malformed",
        "The provider sent an unexpected answer: {detail}",
    ),
    ("ai.error.network", "Network error: {detail}"),
    (
        "ai.error.no_key",
        "No API key is available for this provider.",
    ),
    (
        "ai.error.not_installed",
        "Claude Code is not installed (the claude command was not found).",
    ),
    (
        "ai.error.rate_limited",
        "The provider's rate limit was reached.",
    ),
    (
        "ai.error.refused",
        "The provider refused the request: {detail}",
    ),
    ("ai.error.timeout", "The provider did not answer in time."),
    ("ai.failed", "Analysis failed: {error}"),
    (
        "ai.gone",
        "Process {pid} no longer exists. Pick another process in the table.",
    ),
    ("ai.intro", "Provider: {provider}."),
    (
        "ai.limit",
        "The limit of {max} questions is reached: each question sends the whole conversation again, which costs more and more. Click \"New analysis\" to continue.",
    ),
    ("ai.model_default", "default"),
    ("ai.new_analysis", "New analysis"),
    (
        "ai.new_analysis_hint",
        "Reads the current figures again and empties the conversation. A request in progress is abandoned: its answer will not be shown. With an API provider (Claude, Gemini) it cannot be interrupted, so the next analysis may have to wait for it to end. Sends nothing.",
    ),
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
    ("ai.plan", "Model {model}, effort {effort}."),
    (
        "ai.plan_cli",
        "Model chosen by Claude Code; KernelPulse sets no effort for it.",
    ),
    (
        "ai.plan_no_effort",
        "Model {model}; KernelPulse sets no effort for this provider.",
    ),
    ("ai.preparing", "Preparing the dossier…"),
    (
        "ai.question_hint",
        "e.g. Why has it used so much memory since this morning?",
    ),
    ("ai.refresh", "Refresh the dossier"),
    (
        "ai.report",
        "Report for {who} — {model} — {input} input / {output} output tokens",
    ),
    ("ai.running", "Analysis in progress… {n} s"),
    ("ai.send", "Send"),
    (
        "ai.send_disabled",
        "The dossier must be ready and the provider set up in Settings, AI analysis.",
    ),
    ("ai.sent.answer", "Earlier answer"),
    ("ai.sent.dossier", "Dossier"),
    ("ai.sent.instructions", "Instructions of KernelPulse"),
    ("ai.sent.question", "Your question"),
    ("ai.stopping_previous", "Stopping the previous request…"),
    ("ai.subject_caption.machine", "the machine"),
    ("ai.suggest.close", "Can I close it safely?"),
    ("ai.suggest.memory", "Why so much memory?"),
    ("ai.suggest.startup", "How do I keep it from starting?"),
    (
        "ai.suggestion_hint",
        "Fills the question field. Sends nothing.",
    ),
    ("ai.suggestions", "Suggestions:"),
    ("ai.target", "Target: {label}"),
    ("ai.thread_stopped", "the analysis stopped unexpectedly"),
    ("ai.title", "AI analysis of a process"),
    ("ai.view.exact", "Exact text"),
    ("ai.view.readable", "Readable"),
    (
        "ai.waiting_previous",
        "The abandoned request cannot be interrupted. You can analyze again when it ends, in {minutes} minutes at most ({seconds} s so far).",
    ),
    ("ai.you", "You"),
];
