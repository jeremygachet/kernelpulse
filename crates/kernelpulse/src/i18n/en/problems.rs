//! Owned by T02b; extended by T19 and T29.
//!
//! English catalog, domain `problems`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("problems.analyze", "Analyze (AI)"),
    ("problems.col.anomaly", "Anomaly"),
    ("problems.col.detail", "Detail"),
    ("problems.col.pid", "PID"),
    ("problems.col.program", "Program"),
    ("problems.col.severity", "Severity"),
    ("problems.col.since", "Since"),
    ("problems.kind.crash_loop", "Crash / restart loop"),
    ("problems.kind.fork_bomb", "Child process explosion"),
    ("problems.kind.impersonation", "Probable impersonation"),
    ("problems.kind.io_storm", "Disk I/O storm"),
    ("problems.kind.memory_hog", "Excessive memory"),
    ("problems.kind.memory_leak", "Probable memory leak"),
    ("problems.kind.new_application", "New application"),
    ("problems.kind.stuck_io", "Stuck in I/O"),
    ("problems.kind.sustained_cpu", "Sustained CPU"),
    ("problems.kind.zombie", "Zombie"),
    ("problems.none", "No active anomaly."),
    (
        "problems.rules",
        "Rules: sustained CPU, excessive memory, memory leak (linear regression), zombie, I/O block, I/O storm, crash loop, child process explosion. Thresholds can be adjusted in Settings.",
    ),
    ("problems.severity.critical", "Critical"),
    ("problems.severity.info", "Info"),
    ("problems.severity.warning", "Warning"),
    ("problems.title", "Problem processes (real-time detection)"),
    ("problems.view", "View"),
];
