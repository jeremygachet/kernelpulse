English | [Français](USER-GUIDE.fr.md)

# KernelPulse user guide

KernelPulse shows what every program on your computer is doing, names it in plain language and keeps a local history so you can look back at what happened. This guide takes you from the first launch to the settings, and lists what to try when something does not work.

> **KernelPulse is not an antivirus.** It watches your computer's activity and helps you understand it, but it does not detect, block or remove malware. Keep your antivirus turned on.

## Quick start

KernelPulse is made of two programs:

- **`kernelpulse-collector`**: a small background program without a window. It measures your computer every few seconds, records the history, detects problems and sends desktop notifications. It keeps working when the window is closed.
- **`kernelpulse`**: the window. It shows the live view and reads the history recorded by the collector.

1. Start the collector with your session, once: run `kernelpulse-collector --install-autostart` in a terminal. (`--autostart-status` tells whether it is installed, `--uninstall-autostart` removes it.) Without a collector the window still works, but nothing is recorded: a banner tells you so.
2. Start `kernelpulse`. At first launch it shows the not-an-antivirus notice, then offers a **guided tour** of about two minutes ("Take the guided tour (2 min)" / "Later" / "Don't offer again"). You can replay it at any time from the **Help** menu.
3. Pick a language (English or French) and a mode (Simple or Advanced) in the top bar. Both can be changed in one click, whenever you like.

Press `F1` at any time to open the help. The `?` icons next to titles and columns explain each part of the screen.

## Simple and Advanced modes

- **Simple mode** is for looking at your computer without the jargon. A **timeline** shows the last hour (processor, memory, disk, network): click to pick a moment, drag to pick a period, double-click to go back to the whole hour. Below it, one row per **application** with a card: what it is, who publishes it and its **impact** (Low, Medium, High). A feed of **alerts** lists what needs your attention, or says that nothing does.
- **Advanced mode** is the full view: per-core processor gauges, memory, swap, load, uptime, a sortable **process table**, the details panel, the History view, the Problems tab, the Diagnostic tab and the settings. It has keyboard shortcuts (see below).

A high impact is not a problem in itself: a game or a video export is meant to use a lot. If the computer feels slow, look first at the applications with the highest impact.

## Reading the process table

Advanced mode, Processes tab. One row per process: PID, user, nice (priority), state, processor, memory, threads, disk reads and writes, duration, name and command line. Click a header to sort (`F6` reverses the order), type in the search field (`F3` or `Ctrl+F`) to filter, press `F5` for the parent / child tree. Each column header has a `?` icon that explains it. Select a row to see its **details panel**.

Badges tell what is known about the publisher of a program:

- **Verified**: the program carries a valid publisher signature. This does not guarantee that the program is safe.
- **Packaged**: a package manager of your system owns the file.
- **Unsigned**: no valid signature and no package owns it.
- **Unknown**: KernelPulse has no information.

Names, paths and command lines come from the programs themselves. KernelPulse shows them as plain text, never as instructions, and masks secrets (passwords, tokens) in command lines before storing or sending them anywhere.

## Closing a process safely

Right-click a row for the action menu, or use `Del` (end, polite request) and `F9` (kill, immediate) on the Processes tab. In simple mode each application card has a Kill button.

- **Every action asks for confirmation** and says what will happen. **Terminate** asks the program to close itself and lets it save its work; **Kill** stops it at once and unsaved work is lost. Try Terminate first.
- **Protected programs** (essential system programs) need you to **type the name** of the program to confirm, so that a stray click cannot stop them.
- Before acting, KernelPulse checks again that the number still belongs to the same program, so a number reused by another program is never hit by mistake.
- You can act on a whole process tree or on all instances of a program. Closing a program may close what depends on it: read the confirmation window.

## History, retention and disk writes

The collector records the history in a local database (SQLite) in your user data folder. Nothing is sent anywhere. In Advanced mode the **History** view shows curves, the biggest consumers, the start and stop log and past problems.

**Retention.** The retention settings choose how long each kind of data is kept (presets Lightweight, Standard, Long-term, or custom durations) and a **size ceiling**. Old detail is aggregated progressively (raw, per minute, per hour). "Purge now" applies the durations and the ceiling right away; it cannot be undone.

**Disk writes.** To spare your disk, the collector does not write every measurement at once: it keeps them in memory and writes them to disk together, in one all-or-nothing operation, every **write delay**. The section "Disk writes" of the Retention settings lets you choose:

| Preset | Write delay |
|---|---|
| Real time | 30 s |
| Balanced (default) | 5 min |
| Disk saver | 15 min |
| Custom | 30 s to 60 min |

The longer the delay, the less the disk works. The section shows an estimate of the daily writes, how many measurements are waiting and when the next write is due. **Write now** writes at once. The change applies without restarting the collector. If a write fails (disk full, database locked), the measurements stay in memory and the collector tries again by itself; if it cannot keep up, the oldest ones are dropped, counted and reported.

What this means for you:

- **Maximum loss on a crash: one write delay.** After a sudden stop (power cut, `kill -9`, crash), up to one write delay of history can be missing: up to 5 minutes at the default setting. A normal stop (closing the session, reboot, Ctrl+C, `kill`) writes everything first.
- **The History lists, the timeline of the simple mode and the AI analysis read the database**: they can lag by up to one write delay behind what just happened. The History view says so. The history curves also show the measurements still in memory, so they are up to date.
- **Notifications and alerts are not delayed.** Only the recording waits.

## Problems and "Ignore in future"

The Problems tab (and the alert feed of the simple mode) lists what looked unusual: a program that uses a lot of processor or memory for a long time, a memory that keeps growing, a blocked or zombie process, heavy disk activity, a program that keeps restarting, a program that starts many subprocesses, a program seen for the first time on this computer, or a program that carries the name of a well-known program but does not run from its usual place or is not signed by its usual publisher. The `?` icon of each problem gives the rule and its threshold, and what to do.

An alert is a hint, not a verdict: it does not mean that a program is harmful, and the absence of an alert does not mean that it is not. If you are unsure about a program, **scan it with your antivirus**.

**Ignore in future** stops alerts for one program that you know and trust. The rule is bound to the **location of the program and its publisher** (or its fingerprint), not to its name alone: another program that merely has the same name is still reported. Ignore rules are kept in the settings.

Desktop notifications can be tuned or turned off in the settings. They are sent by the collector, never contain a command line, and are limited to one per program every 15 minutes.

## AI analysis

KernelPulse can ask an AI to explain a process. It is optional and never automatic.

- **Providers**: the Claude API, the Gemini API (each needs an API key) or Claude Code (uses the `claude` command-line tool installed on your computer). Choose one in Settings, "AI analysis".
- **Keys**: the API key is kept in the keyring of your operating system. It is never written to a file, to the history or to a log. The environment variables `ANTHROPIC_API_KEY` and `GEMINI_API_KEY` are used only when no key is stored.
- **Privacy**: nothing is sent until you click "Send for analysis". Before that you prepare a **dossier** and can read it: it is exactly what is sent, with secrets in command lines and user names masked. Process names and paths are treated as untrusted text, not as instructions. The dossier is built from the history database, so it can lag by up to one write delay.
- **Limits**: the AI can be wrong. Treat its answer as an opinion to check. Never disable a protection based only on this analysis, and no button is generated from a report.

## Keyboard shortcuts

The list comes from the same table as the status bar and the help sheet (`F1`).

| Key | Action | Where |
|---|---|---|
| `F1` | Open the help | Everywhere |
| `Esc` | Close the help | While the help is open |
| `F3` | Search | Advanced mode |
| `Ctrl+F` | Search | Advanced mode |
| `F5` | Tree | Advanced mode |
| `F6` | Reverse sort | Advanced mode |
| `Del` | Terminate (end the selected process) | Processes tab |
| `F9` | Kill (stop the selected process at once) | Processes tab |
| `Enter` | Next step of the tour | While the guided tour runs |
| `Right arrow` | Next step of the tour | While the guided tour runs |
| `Left arrow` | Previous step of the tour | While the guided tour runs |
| `Esc` | Leave the tour | While the guided tour runs |

`Del` and `F9` are ignored while you type in a text field.

## Command line

Both programs answer `--help` (`-h`) and `--version` (`-V`); the help is written in the language of your system.

| Program | Option | What it does |
|---|---|---|
| `kernelpulse` | `--help`, `--version` | Print the help or the version, then exit. |
| `kernelpulse-collector` | `--foreground` | Stay attached to the terminal (Linux: log on stderr). |
| `kernelpulse-collector` | `--once` | Take one sample, write it to the history and exit. |
| `kernelpulse-collector` | `--install-autostart` | Start with your session (refused from a temporary or downloads folder). |
| `kernelpulse-collector` | `--uninstall-autostart` | Remove the automatic start. |
| `kernelpulse-collector` | `--autostart-status` | Tell whether the automatic start is installed and the binary unchanged. |
| `kernelpulse-collector` | `--help`, `--version` | Print the help or the version, then exit. |

An unknown option prints the help and exits with an error.

## FAQ

**Is my data sent anywhere?** No. The history stays in a local database that only your user can read. The only thing that can leave your computer is an AI dossier that you read and send yourself.

**Does it slow my computer down?** It is designed to be light: the collector samples slowly and groups its writes. Measured figures and the current status of the budgets are in the README.

**Is a "Verified" program safe?** Not necessarily. The badge only says that the publisher's signature is valid.

**Why is the history empty?** The collector is probably not running. The window says so and tells how to start it (`kernelpulse-collector --install-autostart`).

**Can I lose history?** After a sudden stop, up to one write delay (5 minutes by default). You can lower the delay in the settings at the cost of more disk writes.

**Where is my data?** In the user data folder of your system (the history database and the collector log) and the configuration folder (settings). Deleting them resets KernelPulse.

## Troubleshooting

- **Banner saying that the collector is not running**: start it with `kernelpulse-collector --install-autostart`, then close and reopen your session, or run `kernelpulse-collector` once.
- **Banner "The collector running is from another version of KernelPulse: local mode, history curves from the database only." (version mismatch)**: the window and the collector must be the same version. Restart the collector: close your session and open it again, or stop `kernelpulse-collector` and start it again. Meanwhile the window works on its own and the curves come from the database only.
- **Banner saying that the collector was refused as an unexpected program**: another program answers where the collector should. Close it, or reinstall KernelPulse from its official page, then restart KernelPulse.
- **A process cannot be closed**: you may lack the rights (a program of another user or of the system). The confirmation or the error window says so; do not run KernelPulse with more rights than needed.
- **Writing to disk fails**: the measurements stay in memory and the collector retries by itself. Free some disk space, check that the history folder can be written to, or press **Write now** once it is fixed.
- **AI analysis fails**: check the provider and the key in Settings, "AI analysis", your network connection, and that `claude` is installed if you use Claude Code.
- **A recent event is missing from the History lists**: it may still be waiting in memory; wait for the next write or press **Write now**.

## KernelPulse is not an antivirus

KernelPulse is not an antivirus. It watches your computer's activity and helps you understand it, but it does not detect, block or remove malware. Keep your antivirus turned on.

- A **valid publisher signature** ("Verified" badge) does not guarantee that a program is safe.
- The AI report **can be wrong**: never disable a protection based only on it.
- Faced with a suspicious program, **scan it with your antivirus** rather than relying on KernelPulse. No screen of KernelPulse tells you that a program is "safe" or "malicious".
