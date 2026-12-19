//! English catalog, domain `timeline`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("timeline.caused_by", "caused by {app} ({pct})"),
    (
        "timeline.chart",
        "Timeline (CPU, memory, disk; network not recorded yet)",
    ),
    (
        "timeline.empty.command",
        "To start it with your session, copy this command and run it in a terminal:",
    ),
    ("timeline.empty.copy", "Copy the command"),
    (
        "timeline.empty.start",
        "To start the collector, the button \"Start the collector\" is at the top of the window.",
    ),
    (
        "timeline.empty.title",
        "No history yet: the collector is not running.",
    ),
    ("timeline.idle_legend", "User-away bands: not recorded yet"),
    (
        "timeline.idle_unavailable",
        "Away periods are not detected on this system",
    ),
    ("timeline.metric.cpu", "CPU"),
    ("timeline.metric.disk", "Disk"),
    ("timeline.metric.memory", "Memory"),
    ("timeline.metric.network", "Network"),
    ("timeline.no_data", "No data recorded"),
    ("timeline.reset_zoom", "Reset zoom"),
    ("timeline.selected_instant", "Selected: {time}"),
    ("timeline.selected_range", "Selected: {from} to {to}"),
    ("timeline.simple_title", "Timeline"),
    ("timeline.tooltip.value", "{metric}: {value}"),
];
