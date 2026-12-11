//! Owned by T02b; extended by T16.
//!
//! English catalog, domain `settings`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("settings.ai", "AI analysis"),
    ("settings.ai_effort", "Reasoning effort"),
    (
        "settings.ai_key_note",
        "The API key is read from the ANTHROPIC_API_KEY environment variable (never written to disk).",
    ),
    ("settings.ai_model", "Claude model"),
    ("settings.appearance", "Appearance"),
    ("settings.collect", "Collection and history"),
    ("settings.cpu_pct", "Sustained CPU (% of a core)"),
    ("settings.crash_count", "Crash loop: quick exits"),
    ("settings.crash_window", "… within a window of (s)"),
    ("settings.for_at_least", "… for at least (s)"),
    ("settings.io_rate", "I/O storm: throughput (MiB/s)"),
    ("settings.language", "Language"),
    ("settings.language.auto", "Automatic (system)"),
    ("settings.language.en", "English"),
    ("settings.language.fr", "Français"),
    (
        "settings.leak_growth",
        "Memory leak: minimum growth (MiB/min)",
    ),
    (
        "settings.leak_window",
        "Memory leak: observation window (s)",
    ),
    ("settings.max_children", "Maximum direct children"),
    ("settings.mem_crit", "Memory: critical (share of the RAM)"),
    ("settings.mem_warn", "Memory: warning (share of the RAM)"),
    ("settings.memory_window", "In-memory window (graphs, s)"),
    ("settings.persist_every", "History write interval (s)"),
    (
        "settings.persist_top",
        "Processes recorded per sample (top CPU + top memory)",
    ),
    ("settings.refresh", "Refresh interval (ms)"),
    ("settings.reset", "Default values"),
    ("settings.retention", "Retention (days)"),
    ("settings.save", "Apply and save"),
    ("settings.save_failed", "Could not save: {error}"),
    ("settings.saved", "Settings saved"),
    ("settings.stuck", "Zombie / stuck I/O after (s)"),
    ("settings.text_size", "Text size"),
    ("settings.theme", "Theme"),
    ("settings.theme.dark", "Dark"),
    ("settings.theme.light", "Light"),
    ("settings.theme.system", "System"),
    ("settings.thresholds", "Detection thresholds"),
];
