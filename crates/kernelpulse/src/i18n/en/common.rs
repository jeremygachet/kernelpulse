//! Owned by T02b; extended by T13, T17 and T22b.
//!
//! English catalog, domain `common`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    (
        "common.banner.collector_absent",
        "Collector not running: history is not being recorded.",
    ),
    (
        "common.banner.collector_rejected",
        "Collector refused: unexpected program. Local mode without history.",
    ),
    ("common.history_unavailable", "History unavailable: {error}"),
    ("common.key.delete", "Del"),
    ("common.key.kill", "Kill"),
    ("common.key.reverse_sort", "Reverse sort"),
    ("common.key.search", "Search"),
    ("common.key.terminate", "Terminate"),
    ("common.key.tree", "Tree"),
    ("common.lang.en", "EN"),
    ("common.lang.fr", "FR"),
    ("common.lang.tooltip", "Interface language"),
    ("common.pause", "Pause"),
    ("common.pause_tooltip", "Freeze the display (htop: Z)"),
    ("common.percent", "{n} %"),
    (
        "common.priority_tooltip",
        "Priority (nice), read only for the rows on screen. Rows not read yet sort last.",
    ),
    ("common.resume", "Resume"),
    ("common.seconds", "{n} s"),
    ("common.tab.ai", "AI analysis"),
    ("common.tab.history", "History"),
    ("common.tab.problems", "Problems"),
    ("common.tab.problems_count", "Problems ({n})"),
    ("common.tab.processes", "Processes"),
    ("common.tab.settings", "Settings"),
];
