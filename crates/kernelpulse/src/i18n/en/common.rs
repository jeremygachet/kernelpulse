//! English catalog, domain `common`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    (
        "common.banner.autostart_advice",
        "To start the collector with your session, run kernelpulse-collector --install-autostart in a terminal.",
    ),
    (
        "common.banner.collector_absent",
        "Collector not running: history is not being recorded.",
    ),
    (
        "common.banner.collector_rejected",
        "Collector refused: unexpected program. Local mode without history. Another program answers where the collector should: close it, or reinstall KernelPulse from its official page, then restart KernelPulse.",
    ),
    ("common.banner.last_record", "Last record: {time}."),
    (
        "common.banner.may_stop_with_parent",
        "The collector may stop when the program that opened KernelPulse (a terminal, for example) is closed. If the history stops, click \"Start the collector\" again.",
    ),
    ("common.banner.start", "Start the collector"),
    (
        "common.banner.start_exited",
        "The collector was started but stopped at once (code {code}).",
    ),
    (
        "common.banner.start_failed",
        "The collector could not be started: {detail}.",
    ),
    (
        "common.banner.start_missing",
        "The collector was not found in the folder of KernelPulse.",
    ),
    (
        "common.banner.start_no_answer",
        "The collector was started but does not answer.",
    ),
    ("common.banner.starting", "Starting the collector\u{2026}"),
    (
        "common.banner.version_mismatch",
        "The collector running is from another version of KernelPulse: local mode, history curves from the database only.",
    ),
    ("common.confirm.affected", "Processes affected: {n}"),
    ("common.confirm.cancel", "Cancel"),
    (
        "common.confirm.title_group",
        "{verb} all instances of {name}?",
    ),
    (
        "common.confirm.title_group_tree",
        "{verb} {name} and its {n} subprocesses?",
    ),
    (
        "common.confirm.title_group_tree_one",
        "{verb} {name} and its subprocess?",
    ),
    ("common.confirm.title_single", "{verb} {name}?"),
    (
        "common.confirm.title_tree",
        "{verb} {name} and its children?",
    ),
    (
        "common.confirm.type_name",
        "Type the exact process name to confirm:",
    ),
    ("common.confirm.unsaved", "Unsaved data will be lost."),
    (
        "common.confirm.windows_note",
        "On Windows, Terminate and Kill both stop the process immediately.",
    ),
    ("common.error.failed", "The action failed: {detail}"),
    (
        "common.error.needs_name",
        "Type the exact process name to confirm.",
    ),
    (
        "common.error.permission_denied",
        "Permission denied: the process belongs to another user.",
    ),
    (
        "common.error.pid_reused",
        "The process changed since it was displayed (its number now belongs to another program). Nothing was sent.",
    ),
    ("common.error.process_gone", "The process no longer exists."),
    (
        "common.error.unsupported",
        "This action is not available on this system.",
    ),
    (
        "common.history_unavailable",
        "History unavailable: {error}. Free some disk space and check that the history folder can be written to, then restart KernelPulse. The live view still works.",
    ),
    ("common.key.delete", "Del"),
    ("common.key.kill", "Kill"),
    ("common.key.reverse_sort", "Reverse sort"),
    ("common.key.search", "Search"),
    ("common.key.terminate", "Terminate"),
    ("common.key.tree", "Tree"),
    ("common.lang.en", "EN"),
    ("common.lang.fr", "FR"),
    ("common.lang.tooltip", "Interface language"),
    ("common.menu.kill_group", "Kill all instances of {name}"),
    ("common.menu.kill_tree", "Kill process and its children"),
    (
        "common.menu.terminate_group",
        "Terminate all instances of {name}",
    ),
    (
        "common.menu.terminate_tree",
        "Terminate process and its children",
    ),
    (
        "common.next.collector_missing",
        "Reinstall KernelPulse from its official page: kernelpulse-collector must be in the same folder as KernelPulse.",
    ),
    (
        "common.next.collector_start_failed",
        "Try again. If it keeps failing, the file collector.log, in the history folder, says why.",
    ),
    (
        "common.next.collector_version",
        "Restart the collector so that both are of the same version: close your session and open it again, or stop kernelpulse-collector and start it again.",
    ),
    (
        "common.next.disk_full",
        "Free some disk space: the measurements wait in memory and are written as soon as there is room again.",
    ),
    (
        "common.next.flush_failed",
        "The measurements stay in memory and the collector tries again by itself. If it keeps failing, check that the history folder can be written to.",
    ),
    ("common.pause", "Pause"),
    ("common.pause_tooltip", "Freeze the display (htop: Z)"),
    ("common.percent", "{n} %"),
    (
        "common.priority_tooltip",
        "Priority (nice), read only for the rows on screen. Rows not read yet sort last.",
    ),
    (
        "common.protection.reason.ancestor",
        "This program started KernelPulse (terminal or session): stopping it also closes KernelPulse.",
    ),
    (
        "common.protection.reason.own",
        "KernelPulse itself: stopping it ends this window or the history recording.",
    ),
    (
        "common.protection.reason.system",
        "Essential system process: stopping it can freeze or shut down the machine.",
    ),
    (
        "common.result.partial",
        "{failed} of {total} processes could not be reached: {error} Wait a moment and try again on the programs that remain: some of them may have closed, or may belong to another user.",
    ),
    (
        "common.result.sent_many",
        "{verb}: request sent to {n} processes.",
    ),
    ("common.result.sent_one", "{verb}: request sent to {name}."),
    ("common.resume", "Resume"),
    ("common.seconds", "{n} s"),
    ("common.tab.ai", "AI analysis"),
    ("common.tab.diagnostic", "Diagnostic"),
    ("common.tab.history", "History"),
    ("common.tab.problems", "Problems"),
    ("common.tab.problems_count", "Problems ({n})"),
    ("common.tab.processes", "Processes"),
    ("common.tab.settings", "Settings"),
    ("common.verb.hangup", "Reload"),
    ("common.verb.interrupt", "Interrupt"),
    ("common.verb.kill", "Kill"),
    ("common.verb.resume", "Resume"),
    ("common.verb.suspend", "Suspend"),
    ("common.verb.terminate", "Terminate"),
];
