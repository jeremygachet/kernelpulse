//! English catalog, domain `insights`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("insights.above", "Above the usual range of this program"),
    (
        "insights.far_above",
        "Far above the usual range of this program",
    ),
    ("insights.incident.alerts.many", "{n} alerts"),
    ("insights.incident.alerts.one", "1 alert"),
    ("insights.incident.cause", "probably restarted by {parent}"),
    (
        "insights.incident.not_listed",
        "{n} more alerts of this incident are not listed here",
    ),
    ("insights.incidents.by_incident", "By incident"),
    ("insights.incidents.by_program", "By program"),
    (
        "insights.incidents.count",
        "{alerts} alerts in {incidents} incidents",
    ),
    ("insights.incidents.count.one", "1 alert in 1 incident"),
    (
        "insights.incidents.count.one_incident",
        "{alerts} alerts in 1 incident",
    ),
    (
        "insights.incidents.error",
        "The history could not be read: {error}",
    ),
    ("insights.incidents.loading", "Reading the history..."),
    ("insights.incidents.none", "No alert in the last 24 hours."),
    (
        "insights.incidents.period",
        "Last 24 hours. Alerts of the same program, or of programs started by the same parent, less than 10 minutes apart form one incident. The cause is a hint taken from the history, not a verdict.",
    ),
    (
        "insights.incidents.truncated",
        "Only the {n} most recent incidents are listed.",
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
        "insights.usual.hint",
        "Worked out from the history of this PC only. The history keeps the biggest consumers of each period (by default the 30 by processor and the 30 by memory), so the minutes counted here are the ones this program was among them: the range describes the program when it is among the heaviest. At least 240 of those minutes are needed.",
    ),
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
