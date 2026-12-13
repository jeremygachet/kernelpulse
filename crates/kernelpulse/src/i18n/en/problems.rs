//! English catalog, domain `problems`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("problems.analyze", "Analyze (AI)"),
    ("problems.col.anomaly", "Anomaly"),
    ("problems.col.detail", "Detail"),
    ("problems.col.pid", "PID"),
    ("problems.col.program", "Program"),
    ("problems.col.severity", "Severity"),
    ("problems.col.since", "Since"),
    (
        "problems.detail.impersonation",
        "carries the name of {name} but does not run from its usual location or is not signed by its usual publisher",
    ),
    (
        "problems.detail.new_application",
        "first time this program is seen on this computer",
    ),
    (
        "problems.detail.new_application_unsigned",
        "first time this program is seen on this computer; it carries no valid signature and no package manager owns it",
    ),
    ("problems.episodes.many", "{n} episodes"),
    ("problems.episodes.one", "1 episode"),
    (
        "problems.group.span",
        "First detected {first}, last detected {last}",
    ),
    ("problems.ignore", "Ignore…"),
    (
        "problems.ignore.all_kinds",
        "Ignore every anomaly of this program, except name-impersonation alerts",
    ),
    (
        "problems.ignore.failed",
        "Could not ignore this program: {error} Check that the settings file can be written to (free disk space, access rights), then try again.",
    ),
    (
        "problems.ignore.no_path",
        "The path of this program is unknown: it may have ended, or the rights are not sufficient.",
    ),
    (
        "problems.ignore.this_kind",
        "Ignore this kind of anomaly for this program",
    ),
    (
        "problems.ignored.all_kinds",
        "any anomaly except impersonation",
    ),
    ("problems.ignored.bound_publisher", "signed by {publisher}"),
    (
        "problems.ignored.bound_sha256",
        "this exact file (SHA-256 {hash}…)",
    ),
    ("problems.ignored.remove", "Stop ignoring"),
    ("problems.ignored.title", "Ignored programs"),
    ("problems.info.hide", "Hide info alerts ({n})"),
    ("problems.info.show", "Show info alerts ({n})"),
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
    ("problems.none", "No problem detected."),
    (
        "problems.none_reminder",
        "This does not mean your computer is safe: KernelPulse is not an antivirus. Keep yours turned on.",
    ),
    (
        "problems.none_serious",
        "No warning or critical alert. Information alerts are hidden.",
    ),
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
