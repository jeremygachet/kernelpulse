//! English catalog, domain `ai_alert`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("ai_alert.explain", "Explain this alert"),
    (
        "ai_alert.explain_hint",
        "Explains this alert from the history, even when the program no longer runs. Nothing is sent until you choose to send it.",
    ),
    ("ai_alert.label", "Alert: {kind} on {name}"),
];
