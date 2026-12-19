//! English catalog, domain `help_settings`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    (
        "help_settings.ai.body",
        "KernelPulse can ask an AI to explain a process. Choose a provider: the Claude API or the Gemini API (each needs an API key), or Claude Code, which uses the command-line tool installed on your computer.\n\nThe API key is kept in the keyring of your operating system. It is never written to a file on disk and never appears in the logs. An environment variable is only used when no key is stored.\n\nNothing is sent until you click \"Analyze\", then \"Send\" for each question. Before that you can read the dossier: it is the masked context, with secrets in command lines and user names hidden. \"Exact text\" shows exactly what is sent. Each question sends the same dossier and the whole conversation again.\n\nAI can be wrong. Treat its answer as an opinion to check, never as a verdict, and never disable a protection because of it. KernelPulse is not an antivirus.",
    ),
    (
        "help_settings.ai.helper",
        "Nothing is sent until you click. Only the masked dossier, which you can read first, and your questions leave your computer, and the API key stays in the system keyring. The AI may be mistaken.",
    ),
    ("help_settings.ai.title", "AI provider and key"),
    (
        "help_settings.appearance.body",
        "Language: Automatic follows your system; English and French apply at once, with no restart.\n\nTheme: System follows the light or dark setting of your computer; Light and Dark force one of them.\n\nText size: scales all the text of the application. Raise it if the interface is hard to read, then save.",
    ),
    (
        "help_settings.appearance.helper",
        "Language, theme and text size change how KernelPulse looks, never what it measures.",
    ),
    ("help_settings.appearance.title", "Look and language"),
    (
        "help_settings.collector.body",
        "The collector is the small background program that measures your computer. It starts with your session, so the history keeps growing even when the window is closed.\n\nRefresh interval: how often the window updates its live view. In-memory window: how many seconds of live graphs are kept. History write interval: how often one measurement is stored for the History tab. Processes recorded per sample: how many of the busiest processes are stored each time.\n\nShorter intervals and more processes give finer detail but use more processor and disk space. The defaults are chosen to stay light.",
    ),
    (
        "help_settings.collector.helper",
        "How often KernelPulse looks at your computer and what it keeps. The collector starts with your session; shorter intervals cost more processor and disk.",
    ),
    ("help_settings.collector.title", "Collector and sampling"),
    (
        "help_settings.flush.body",
        "The write delay is set in the \"Disk writes\" section of this tab (Advanced mode). That section explains the delay, what a crash can cost, and offers a Write now button. A link under the collection settings jumps straight to it.",
    ),
    ("help_settings.flush.title", "Writing to disk"),
    (
        "help_settings.notifications.body",
        "KernelPulse can show a desktop notification when it finds a problem, even with its window closed: the collector sends it.\n\nLevel: Silent only warns about suspicious program names (possible impersonation: a program that may not be what its name says) and security alerts at startup. Balanced adds critical problems, with a limit on the number of bubbles and one summary for the rest. Detailed also adds attention-level problems, with the same limit and summary.\n\nIn Advanced mode you can switch off one kind of problem. Suspicious program names cannot be switched off one by one.\n\nSnooze holds the notifications for an hour or until tomorrow. It never holds suspicious program names or security alerts at startup.\n\nThe general switch stops everything, impersonation and security alerts included: leave it on unless you really want no notification at all. The Problems tab always lists everything.\n\nA notification is a hint, not a verdict. KernelPulse is not an antivirus: scan a suspicious program with your antivirus.",
    ),
    (
        "help_settings.notifications.helper",
        "Choose how much KernelPulse interrupts you. Snoozing never holds suspicious program names or security alerts at startup; turning the general switch off stops them too.",
    ),
    ("help_settings.notifications.title", "Desktop notifications"),
    (
        "help_settings.retention.body",
        "The history is kept at three levels of detail, and each level has its own duration.\n\nRaw samples are the finest, taken every few seconds, and are kept for the shortest time. The per minute averages are condensed from the raw ones and kept longer. The per hour averages are the most compact and kept longest. Older detail is condensed, then removed, which keeps the file small.\n\nThe size ceiling is a hard limit: when the file would exceed it, the oldest data is removed first, whatever the durations say.\n\nThe estimate shows the size the history should reach once full with your settings. It is an estimate, not a promise. A preset is a starting point; changing any value switches to Custom.",
    ),
    (
        "help_settings.retention.helper",
        "How long each level of detail (raw, per minute, per hour) is kept, and the size ceiling. The estimate shows what the history will weigh.",
    ),
    ("help_settings.retention.title", "Keeping the history"),
];
