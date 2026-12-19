//! English catalog, domain `insights`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("insights.above", "Above the usual range of this program"),
    (
        "insights.far_above",
        "Far above the usual range of this program",
    ),
    (
        "insights.triage.header.many",
        "{n} alerts lowered to information: within the usual range of their program",
    ),
    (
        "insights.triage.header.one",
        "1 alert lowered to information: within the usual range of its program",
    ),
    ("insights.unknown", "Not enough history to say"),
    ("insights.usual.days.many", "{n} days"),
    ("insights.usual.days.one", "1 day"),
    (
        "insights.usual.line",
        "Usual: processor {cpu_from} to {cpu_to} % of one core, memory {mem_from} to {mem_to}, over {days}",
    ),
    ("insights.usual.unknown", "Usual: not enough history"),
    (
        "insights.within_usual",
        "Within the usual range of this program",
    ),
];
