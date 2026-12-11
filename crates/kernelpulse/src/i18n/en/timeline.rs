//! Owned by T30.
//!
//! English catalog, domain `timeline`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("timeline.caused_by", "caused by {app} ({pct})"),
    ("timeline.chart", "Timeline (CPU, memory, disk, network)"),
    ("timeline.idle_legend", "Hatched: user away"),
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
    ("timeline.tooltip.value", "{metric}: {value}"),
];
