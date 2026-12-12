//! Owned by T14.
//!
//! English catalog, domain `retention`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("retention.anomalies", "Anomalies (days)"),
    ("retention.confirm.cancel", "Cancel"),
    ("retention.confirm.ok", "Purge"),
    (
        "retention.confirm.text",
        "Data older than the retention durations will be deleted now, and the oldest data too if the history is above its size ceiling. This cannot be undone.",
    ),
    ("retention.confirm.title", "Purge the history?"),
    ("retention.current", "Current size: {size}"),
    (
        "retention.current_unknown",
        "Current size: no history file yet",
    ),
    ("retention.estimate", "Estimated size when full: {size}"),
    (
        "retention.estimate_capped",
        "Above the size ceiling: the oldest data will be removed first.",
    ),
    ("retention.events", "Events (days)"),
    (
        "retention.intro",
        "How long the history is kept. Short durations keep the file small and the tool light.",
    ),
    ("retention.max_db", "Size ceiling (MB)"),
    ("retention.preset", "Preset"),
    ("retention.preset.custom", "Custom"),
    ("retention.preset.light", "Lightweight"),
    ("retention.preset.long_term", "Long-term"),
    ("retention.preset.standard", "Standard"),
    ("retention.process", "Per-process measures"),
    ("retention.purge", "Purge now"),
    ("retention.purge_failed", "Purge failed: {error}"),
    (
        "retention.purge_hint",
        "Applies the saved durations and the size ceiling right away.",
    ),
    (
        "retention.purged",
        "Purge done: {rows} rows removed, history is now {size}",
    ),
    ("retention.purging", "Purge in progress…"),
    (
        "retention.reload_failed",
        "Settings saved, but the history writer could not be told: {error}",
    ),
    ("retention.system", "System measures"),
    ("retention.tier.hour", "Per hour (kept)"),
    ("retention.tier.minute", "Per minute (kept)"),
    ("retention.tier.raw", "Raw samples (kept)"),
    ("retention.title", "History retention"),
    ("retention.unit.days", " days"),
    ("retention.unit.hours", " h"),
];
