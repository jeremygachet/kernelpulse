//! English catalog, domain `jobs`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("jobs.kind.baseline_refresh", "Update of the usual ranges"),
    ("jobs.kind.history_scan", "Scan of the history"),
    ("jobs.kind.scheduled_analysis", "Scheduled AI analysis"),
    ("jobs.state.cancelled", "Cancelled"),
    ("jobs.state.done", "Done"),
    ("jobs.state.failed", "Failed"),
    ("jobs.state.running", "Running"),
    ("jobs.state.scheduled", "Scheduled"),
    ("jobs.state.suspended", "Suspended"),
    ("jobs.state.waiting", "Waiting"),
    ("jobs.wait.not_idle", "The PC is in use"),
    ("jobs.wait.not_yet", "It is not time yet"),
    ("jobs.wait.on_battery", "The PC is on battery"),
];
