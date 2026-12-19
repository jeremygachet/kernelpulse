//! English catalog, domain `period`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("period.axis.days", "{n} d"),
    ("period.axis.hours", "{n} h"),
    ("period.back_to_now", "Back to now"),
    ("period.custom", "Custom"),
    ("period.day", "1 day"),
    (
        "period.detail_hint",
        "The oldest measurements of this window are kept as averages, so a short spike can be flattened. The retention settings say how long each level of detail is kept.",
    ),
    ("period.five_minutes", "5 min"),
    ("period.fourteen_days", "14 days"),
    ("period.hour", "1 h"),
    ("period.list", "Displayed period"),
    ("period.now", "now"),
    ("period.open_retention", "Open the settings"),
    ("period.overview", "Displayed window: {window}"),
    (
        "period.overview_hint",
        "Drag the window to move it, or one of its edges to resize it. With the keyboard: left and right move it, Page up and Page down move it by its own length, up and down resize it, Home goes to the start of the history shown and End back to now.",
    ),
    ("period.per_hour", "averages per hour"),
    ("period.per_minute", "averages per minute"),
    (
        "period.programs_kept_one",
        "Programs are only kept for 1 day: the disk curve and everything about a program is blank before that.",
    ),
    (
        "period.programs_kept_other",
        "Programs are only kept for {n} days: the disk curve and everything about a program is blank before that.",
    ),
    ("period.read_error", "Cannot read the history: {error}"),
    ("period.reading", "Reading the history…"),
    ("period.thirty_days", "30 days"),
    ("period.three_days", "3 days"),
    ("period.three_hours", "3 h"),
    (
        "period.too_long",
        "Longer than the history kept ({n} d, see Retention in the settings).",
    ),
    ("period.window", "{from} to {to}"),
];
