//! English catalog, domain `tour`: (key, text) pairs sorted by key.
//!
//! Every text of a step is at most 240 characters (a test checks it, in both languages). The
//! texts are static: never built from process data.

pub const ENTRIES: &[(&str, &str)] = &[
    ("tour.card.name", "Guided tour, step"),
    ("tour.card.of", "of"),
    ("tour.finish", "Finish"),
    ("tour.next", "Next"),
    (
        "tour.offer.body",
        "KernelPulse can show you around in about 2 minutes. The tour only points at things on screen: it closes no program and sends nothing. You can replay it any time from the Help menu.",
    ),
    ("tour.offer.later", "Later"),
    ("tour.offer.never", "Don't offer again"),
    ("tour.offer.start", "Take the guided tour (2 min)"),
    ("tour.offer.title", "Take a quick tour?"),
    ("tour.previous", "Previous"),
    ("tour.skip", "Skip"),
    (
        "tour.step.ai.body",
        "An AI can explain a process: one click gives a short sheet, then you can ask more. The API key stays in your system keychain and nothing is sent until you click Analyze. You can read the dossier first.",
    ),
    ("tour.step.ai.title", "AI analysis (optional)"),
    (
        "tour.step.alerts.body",
        "Unusual behavior appears here in plain words. Use Ignore in future for what you know is fine. KernelPulse is not an antivirus: keep yours turned on.",
    ),
    ("tour.step.alerts.title", "Alerts"),
    (
        "tour.step.apps.body",
        "Applications are listed with their impact (processor and memory). Click a header to sort, click a row to see who makes it and what it does, or open the row's menu for priority, events and more.",
    ),
    ("tour.step.apps.title", "Your applications"),
    (
        "tour.step.close.body",
        "Click an application, then press Close in its card. A confirmation always comes first. This tour never closes anything.",
    ),
    ("tour.step.close.title", "Closing an application"),
    (
        "tour.step.help.body",
        "Press F1 or open the Help menu for an explanation of every screen. The ? icons next to titles explain each part, and the menu replays this tour.",
    ),
    ("tour.step.help.title", "Help is one key away"),
    (
        "tour.step.history.body",
        "Curves of CPU and memory, from the last 5 minutes to the last 30 days. Measurements still waiting in memory are included, so the graph reaches up to now. Pick a period at the top.",
    ),
    ("tour.step.history.title", "History and graphs"),
    (
        "tour.step.kill.body",
        "Select a line, then press Terminate. A confirmation always comes first, and for a protected system process you must type its name. This tour never closes anything.",
    ),
    ("tour.step.kill.title", "Closing a process safely"),
    (
        "tour.step.meters.body",
        "At the top, the processor (per core), memory and swap are drawn live, with a graph of the last minutes. These are readings only: nothing here changes your computer.",
    ),
    ("tour.step.meters.title", "Live system gauges"),
    (
        "tour.step.problems.body",
        "Unusual behavior is listed here, with the reason. Use Ignore… to stop alerts about a program you know. KernelPulse is not an antivirus: it never says a program is safe or malicious.",
    ),
    ("tour.step.problems.title", "Problems"),
    (
        "tour.step.retention.body",
        "In Settings, choose how long the history is kept and how often measurements are written to disk. Press F1 anywhere for help, and replay this tour from the Help menu.",
    ),
    (
        "tour.step.retention.title",
        "Disk writes, retention and help",
    ),
    (
        "tour.step.table.body",
        "Each line is a running program. Click a column header to sort, type in the filter box to search, open Columns to choose what is shown. The ? icons explain each column.",
    ),
    ("tour.step.table.title", "The process table"),
    (
        "tour.step.timeline.body",
        "A chart of how busy the computer was, and when, over the period you choose (one hour at first). Point at it to see which application used the most at that moment.",
    ),
    ("tour.step.timeline.title", "The timeline"),
    (
        "tour.step.welcome.body",
        "KernelPulse shows what your computer is doing. Choose your language (FR | EN) and your mode (Simple | Advanced) in the top bar: the tour adapts. The tour changes nothing on your computer.",
    ),
    ("tour.step.welcome.title", "Welcome to KernelPulse"),
];
