//! English catalog, domain `help_simple`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    (
        "help_simple.badges.body",
        "Verified: the program carries a valid signature, so you know who published it. It does not mean the program is safe.\n\nUnsigned: the program carries no signature. That is common for small or home-made programs and is not a sign of danger by itself.\n\nPackaged: the program was installed through a software store of your system. Unknown: nothing is known about who published it.\n\nKernelPulse gives no verdict and is not an antivirus. If you doubt a program, scan it with your antivirus.",
    ),
    ("help_simple.badges.title", "Verified and Unsigned badges"),
    (
        "help_simple.empty.alerts_reminder",
        "Nothing to report does not mean everything is safe: KernelPulse is not an antivirus. Keep yours turned on.",
    ),
    (
        "help_simple.empty.apps",
        "No application to show yet: the list fills in as soon as the first reading is done.",
    ),
    (
        "help_simple.impact.body",
        "The impact tells how much an application weighs on your computer right now.\n\n<low>: it uses little. <medium>: it uses a noticeable share, from <cpu_medium> % of the processor or <mem_medium> % of the memory. <high>: it uses a lot, from <cpu_high> % of the processor or <mem_high> % of the memory.\n\nA high impact is not a problem in itself: a game or a video export is meant to use a lot. If your computer feels slow, look first at the applications marked <high>.",
    ),
    ("help_simple.impact.title", "Impact levels"),
    (
        "help_simple.next.action_failed",
        "Wait a moment and try again. If it keeps failing, close the program from its own window.",
    ),
    (
        "help_simple.next.action_needs_name",
        "Copy the name from the title of this window to avoid typing mistakes.",
    ),
    (
        "help_simple.next.action_permission_denied",
        "To act on it, start KernelPulse with administrator rights, or close the program from its own window.",
    ),
    (
        "help_simple.next.action_pid_reused",
        "The list updates by itself: check that the program is the one you want, then try again.",
    ),
    (
        "help_simple.next.action_process_gone",
        "Nothing to do: the program has already closed.",
    ),
    (
        "help_simple.next.action_unsupported",
        "Use the program's own window, or the task manager of your system.",
    ),
    (
        "help_simple.next.ai_cli_failed",
        "Check that the claude command works in a terminal, or choose another provider in Settings, AI analysis.",
    ),
    (
        "help_simple.next.ai_invalid_key",
        "Open Settings, AI analysis, and enter the key again.",
    ),
    (
        "help_simple.next.ai_malformed",
        "Try again in a moment. If it keeps happening, choose another provider in Settings, AI analysis.",
    ),
    (
        "help_simple.next.ai_network",
        "Check your internet connection, then try again.",
    ),
    (
        "help_simple.next.ai_no_key",
        "Add a key in Settings, AI analysis, or choose Claude Code, which needs none.",
    ),
    (
        "help_simple.next.ai_not_installed",
        "Install Claude Code, or choose another provider in Settings, AI analysis.",
    ),
    (
        "help_simple.next.ai_rate_limited",
        "Wait a minute, then try again.",
    ),
    (
        "help_simple.next.ai_refused",
        "Rephrase your question, or choose another provider in Settings, AI analysis.",
    ),
    (
        "help_simple.next.ai_thread_stopped",
        "Send your request again.",
    ),
    (
        "help_simple.next.ai_timeout",
        "Try again: a slow connection can cause this.",
    ),
    (
        "help_simple.next.collector_absent",
        "Click \"Start the collector\" at the top of the window.",
    ),
    (
        "help_simple.next.collector_rejected",
        "Another program answers where the collector should: close it, or reinstall KernelPulse from its official page, then restart KernelPulse.",
    ),
    (
        "help_simple.next.diagnostic_partial",
        "Normal use does not need administrator rights: these measures are optional, and some may not exist on this computer (for example, no temperature sensor). If you want them anyway, start KernelPulse as administrator for one session only; the collector keeps its own rights.",
    ),
    (
        "help_simple.next.history_unavailable",
        "Free some disk space and check that the history folder can be written to, then restart KernelPulse. The live view still works.",
    ),
    (
        "help_simple.next.ignore_failed",
        "Check that the settings file can be written to (free disk space, access rights), then try again.",
    ),
    (
        "help_simple.next.keyring_failed",
        "Check that your system keyring is unlocked and available, then try again. Until then you can set the key in an environment variable instead.",
    ),
    (
        "help_simple.next.partial_result",
        "Wait a moment and try again on the programs that remain: some of them may have closed, or may belong to another user.",
    ),
    (
        "help_simple.next.purge_failed",
        "Check that the history file is not in use by another program and that the disk is not full, then try again.",
    ),
    (
        "help_simple.next.retention_reload_failed",
        "Restart the collector so it picks up the new settings.",
    ),
    (
        "help_simple.next.settings_save_failed",
        "Check that the settings file can be written to (free disk space, access rights), then try again.",
    ),
    (
        "help_simple.timeline.body",
        "The timeline shows the period chosen in the list above it (one hour at first): processor, memory and disk (the network panel stays empty for now: no network history is recorded). Click to pick a moment, drag to pick a period, double-click to go back to the whole period. The list offers periods from 5 minutes to 30 days; a period longer than the history kept is greyed out. The strip next to the list shows more of the history: drag its frame to move the period, or the edges of the frame to resize it.\n\nThe collector fills it: a small background program that keeps recording even when the window is closed. If the timeline is empty, the collector is probably not running, and the screen tells you how to start it.",
    ),
    ("help_simple.timeline.title", "The timeline"),
];
