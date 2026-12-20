English | [Français](USER-GUIDE.fr.md)

# KernelPulse user guide

KernelPulse shows what every program on your computer is doing, names it in plain language and keeps a local history so you can look back at what happened. This guide takes you from the first launch to the settings, and lists what to try when something does not work.

> **KernelPulse is not an antivirus.** It watches your computer's activity and helps you understand it, but it does not detect, block or remove malware. Keep your antivirus turned on.

## Quick start

KernelPulse is made of two programs:

- **`kernelpulse-collector`**: a small background program without a window. It measures your computer every few seconds, records the history, detects problems and sends desktop notifications. It keeps working when the window is closed.
- **`kernelpulse`**: the window. It shows the live view and reads the history recorded by the collector.

1. Install the two programs (see "Installing and uninstalling" below), then start the collector with your session, once: run `kernelpulse-collector --install-autostart` in a terminal, or run the install script with `-Autostart` (Windows) or `--autostart` (Linux): a plain install only refreshes an autostart that already exists. (`--autostart-status` tells whether it is installed, `--uninstall-autostart` removes it.) Without a collector the window still works, but nothing is recorded: a banner tells you so, gives the time of the last record and offers a **Start the collector** button, which starts it at once. The collector it starts goes on when you close the window; if you opened KernelPulse from a terminal, closing that terminal may stop it.
2. Start `kernelpulse`. At first launch it shows the not-an-antivirus notice, then offers a **guided tour** of about two minutes ("Take the guided tour (2 min)" / "Later" / "Don't offer again"). You can replay it at any time from the **Help** menu.
3. Pick a language (English or French) and a mode (Simple or Advanced) in the top bar. Both can be changed in one click, whenever you like.

Press `F1` at any time to open the help. The `?` icons next to titles and columns explain each part of the screen.

## Simple and Advanced modes

- **Simple mode** is for looking at your computer without the jargon. A **timeline** shows the processor, memory and disk over the period you choose (one hour at first; the network panel stays empty for now, and the moments when you were away are not marked yet): click to pick a moment, drag to pick a period, double-click to go back to the whole period. Below it, one row per **application** with a card: what it is, who publishes it and its **impact** (Low, Medium, High). A feed of **alerts** lists what needs your attention, or says that nothing does.
- **Advanced mode** is the full view: per-core processor gauges, memory, swap, GPU, load, uptime, a sortable **process table**, the details panel, the History view, the Problems tab, the Diagnostic tab and the settings. It has keyboard shortcuts (see below).

A high impact is not a problem in itself: a game or a video export is meant to use a lot. If the computer feels slow, look first at the applications with the highest impact.

## The application list (Simple mode)

One row per application (all the processes of a program together, heaviest first). Each row shows the name and publisher, the signature badge, the impact, and for the processor, the memory and the disk a small **curve of the last minutes** with the current value (highlighted when it is high). The curves come from what the window keeps in memory, one point per collection, and do not read the history. The **Network** column is a **number of connections** (established TCP connections and open UDP endpoints), not a speed: no system gives the traffic of each program without administrator rights.

- **Sorting**: click a header to sort by that column, click again to reverse. The order is remembered.
- **Selecting**: a click anywhere on a row opens the application's card (see below).
- **Row menu**: the **...** button of a row, or a right click, opens the same menu: **Kill** (with its confirmation, see "Closing a process safely"), **Priority** (Higher, Normal, Lower), **Events...**, **Details...** and **Open file location**. An entry that cannot be used is greyed out and says why.
- **Events** opens a window with what was recorded about the program over the last 7 days: starts, stops and alerts (200 lines at most, newest first). It is the only part of the list that reads the history database, and it reads it once, when the window opens.
- **Camera, microphone and location**: a small icon on a row says that the application was **seen** using one of them in the last 24 hours (filled on a tinted badge when it is in use now). This is a hint, not a verdict: the system does not show every access, so some may be missing (see "What is measured, and its limits"). When the computer gives no source at all, no icon is shown and the list says that use is not measured.
- **Narrow window**: the description goes first, then the words of the badges and the curves, then the end of the name; last, whole columns are left out (Network, Disk, Signature, Processes, Memory, CPU, Impact, in that order). What a column held stays in the tooltip and in the accessible name of the row, and the Application header names the sorted column when that column was left out. The buttons of a row always stay.

**The card of an application** (click a row) starts with its actions, then the **CPU, memory, disk, GPU and connections** of the program. The network speed is shown as "Not measured", with the reason. The **About** block says what the program is. The **Camera, microphone and location** block gives, for each, "in use now", "last used" with the date, "started ... end unknown" or "nothing seen"; "(information incomplete)" means that the source is limited. The **File** block gives the name, version, size, creation and modification dates, the time KernelPulse first saw the file, the publisher and, when the signature certificate says one, its country. **Open location** opens the folder of the file, and, on Windows, **File properties** opens the system's properties window for the file; both run away from the window, and a message says when the system could not do it. The file is read away from the window too: if it cannot be read within 5 seconds, the card says that the file cannot be read.

## Reading the process table

Advanced mode, Processes tab. One row per process: PID, user, nice (priority), state, processor, **GPU**, memory, threads, disk reads and writes, duration, name and command line. Click a header to sort (`F6` reverses the order), type in the search field (`F3` or `Ctrl+F`) to filter, press `F5` for the parent / child tree. Each column header has a `?` icon that explains it. A click anywhere on a row, the name included, selects it and shows its **details panel**; a right click opens the action menu.

- **GPU**: the share of the graphics processor the program uses, for its busiest engine (100 % means that engine is fully used). A **dash** means that the computer gives no measure, which is not the same as 0 %. The header of the window also shows a GPU gauge, and the details panel a GPU curve over the recent minutes held in memory. The GPU is not recorded in the history: it is only shown live.
- **Group by program** puts one row per program: the processor, memory, disk and GPU of its instances are added up, and PID, user, priority and state list the distinct values of the instances (five at most, then "..."; keep the pointer on the cell for one second to see them all). The command column stays empty.

Badges tell what is known about the publisher of a program:

- **Verified**: the program carries a valid publisher signature. This does not guarantee that the program is safe.
- **Packaged**: a package manager of your system owns the file.
- **Unsigned**: no valid signature and no package owns it.
- **Unknown**: KernelPulse has no information.

Names, paths and command lines come from the programs themselves. KernelPulse shows them as plain text, never as instructions, and masks secrets (passwords, tokens) in command lines before storing or sending them anywhere.

## The displayed period

The timeline of the Simple mode, the curves of the Processes tab and those of the History tab share one **period** list: **5 min, 1 h, 3 h, 1 day, 3 days, 14 days, 30 days**. The choice is one for the whole window and is remembered; until you choose, the Simple mode shows 1 hour and the Processes tab 5 minutes.

- A period longer than the history kept (see Retention in the settings) is **greyed out**, with the reason in its tooltip and a link to the settings.
- The **overview strip** next to the list shows more of the history: drag its frame to move the displayed window, or an edge of the frame to resize it. With the keyboard: left and right move the window, `Page up` and `Page down` move it by its own length, up and down resize it, `Home` goes to the start of the history shown and `End` goes back to now. **Back to now** does the same with the mouse.
- Hours and dates are shown in your **time zone**, as it was at each instant: a daylight-saving change does not shift the labels.
- The oldest part of a long window comes from the history as **averages per minute or per hour**, so a short spike can be flattened; a note says so. While the history is being read, "Reading the history..." is shown, and a line tells when it cannot be read.
- Programs are kept less long than the system as a whole. With the **Lightweight** preset, the curves of the programs and the disk curve reach back 14 days only: a line says so when the window goes further.

## Closing a process safely

Right-click a row for the action menu, or use `Del` (end, polite request) and `F9` (kill, immediate) on the Processes tab. In simple mode each application row has a Kill button, also in its menu, and the card has a Close button.

- **Every action asks for confirmation** and says what will happen. **Terminate** asks the program to close itself and lets it save its work; **Kill** stops it at once and unsaved work is lost. Try Terminate first.
- **Protected programs** (essential system programs) need you to **type the name** of the program to confirm, so that a stray click cannot stop them.
- Before acting, KernelPulse checks again that the number still belongs to the same program, so a number reused by another program is never hit by mistake.
- You can act on a whole process tree or on all instances of a program. Closing a program may close what depends on it: read the confirmation window.
- The confirmation opens on **Cancel**, and a key held down (for example `Enter`) never confirms: you have to choose Confirm yourself.

## History, retention and disk writes

The collector records the history in a local database (SQLite) in your user data folder. Nothing is sent anywhere. In Advanced mode the **History** view shows curves over the displayed period (see above), the biggest consumers, the start and stop log and past problems.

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

**Ignore in future** stops alerts for one program that you know and trust. The rule is bound to the **location of the program and its publisher** (or its fingerprint), not to its name alone: another program that merely has the same name is still reported. Ignore rules are kept in the settings. When one alert groups several programs (new applications from one folder, for example), only the program you ignore leaves the group; the others stay reported. The alert disappears at once, and an ignored program stays ignored.

**Usual range and triage.** KernelPulse learns, on this computer only, what is usual for each program (median and 95th percentile of its processor and memory, to within 3 %) once it has at least 240 minutes of history; the history keeps the biggest consumers of each period only (the 30 by processor and the 30 by memory by default), so these minutes are the ones where the program was among them, and the "Usual:" line describes the program when it is among the heaviest; it also notices a memory that slowly grows from 3 days of history. An alert of memory growth or sustained processor use that stays **within the usual range of its program** is lowered from Warning to **Information** and says why ("within the usual range of this program"); it is not hidden: tick **Show info alerts** to see it. Critical alerts, impersonations, new applications and the other kinds are never lowered. Two switches in the **Alerts** card of the Settings tab control it: **Learn what is usual for each program** turns all of this local calculation on or off (in Simple and Advanced mode), and, in Advanced mode, **Lower alerts that stay within the usual range** turns only the lowering off (it is greyed out while the first one is off). They apply at once, alerts already shown stay visible, and nothing leaves your PC. It is computed from your own history, with no network and no AI. The collector has no usual range during the first minute after it starts: alerts raised then are not lowered. An alert that was lowered is never hidden without a reason: the simple mode counts them above its cards and says "within the usual range of this program" on each one, as the Problems tab does, and the History marks them in the same way.

**By incident** groups the alerts of the same program (or the same parent program) that are less than 10 minutes apart into one line; it reads the newest 5 000 alerts of the period.

Desktop notifications can be tuned or turned off in the settings. They are sent by the collector, never contain a command line, and are limited to one per program every 15 minutes.

## AI analysis

KernelPulse can ask an AI to explain a process. It is optional and never automatic.

- **Providers**: the Claude API, the Gemini API (each needs an API key) or Claude Code (uses the `claude` command-line tool installed on your computer). Choose one in Settings, "AI analysis".
- **Keys**: the API key is kept in the keyring of your operating system. It is never written to a file, to the history or to a log. The environment variables `ANTHROPIC_API_KEY` and `GEMINI_API_KEY` are used only when no key is stored.
- **One click, then a chat**: pick a process (right-click it, "Analyze with AI", or the **Explain with AI** button of its card) and click **Analyze**. The answer is a short **sheet**: in short, what the program is, its resource use, points of attention, what to do, and ideas to go further. Then you can ask more questions in a chat, by typing or by clicking one of the suggested questions, which only fills the field. At most **10 questions** per analysis: each one sends the dossier and the whole conversation again, so the cost grows, and the screen shows an estimate of the tokens (marked "≈").
- **New analysis** reads the current figures again and empties the conversation. A request in progress is **abandoned**: its answer is not shown. Claude Code is stopped at once. A request to the Claude API or the Gemini API cannot be interrupted, so the next analysis waits for it to end: 10 minutes at most for Claude, 2 minutes for Gemini, and the screen says so.
- **Privacy**: nothing is sent until you click **Analyze**, then **Send** for each question. Before that a **dossier** is prepared and you can read it under "See what will be sent": it is laid out for reading, and **Exact text** shows everything as it is sent. Secrets in command lines and user names are masked. Process names and paths are treated as untrusted text, not as instructions. The dossier is built from the history database, so it can lag by up to one write delay.
- **More analyses**: **Explain this alert** on any alert (also when the process has ended: the dossier is built from the history, with masked command lines); **Take stock** in Problems for the period you display; and the dossier of a program covers all its instances, its publisher, its usual range and its trend. Dates are in your local time with the offset.
- **Effort and model**: each type of analysis has its own default effort (sheet medium, alert low, report high), never above your setting; Settings, AI analysis, advanced, lets you give a model per type (empty = the provider's model). Both are shown before sending.
- **Send later** (a row of its own under **Analyze**, which opens its choices in place): instead of sending now, keep the dossier as you saw it and send it **now**, **when the PC is idle** or **at a time**, optionally on AC power only. Provider and model are fixed when you schedule. It is sent only while KernelPulse is open, never silently: one that was missed asks "Send it now?". Change the provider before it leaves and you are asked again. The analyses put off are listed on this page, not in the Diagnostic tab, and are kept by the interface.
- **Limits**: the AI can be wrong. Treat its answer as an opinion to check. Never disable a protection based only on this analysis, and no button is generated from a report.

## Settings

The Settings tab is a list of cards: **Appearance** (theme, language, text size), **Collection** (how often KernelPulse looks at your computer), **History** (retention and disk writes), **Alerts**, **Desktop notifications** and **AI analysis**. A click on a name in the list brings its card into view.

- **There is no Save button.** Every change applies at once and is saved in the background: sliders when you release them, text fields when you validate them. If the settings file cannot be written, "Your changes are not saved yet." stays on screen with a **Retry** button.
- **Simple and advanced parts.** Each card starts with a few simple choices: for example **Responsiveness** (Economy, Balanced, Responsive: how often the window refreshes, how often a measurement is recorded and how long the live graphs are) and **Sensitivity** of the alerts (Low, Normal, High: the thresholds and durations of the problem rules). **Advanced settings** shows the values one by one; it is open by default in Advanced mode and folded in Simple mode. Values that match none of the levels show as **Custom**.
- **Keeping less history asks first.** Shortening a retention duration or lowering the size ceiling opens a confirmation, because older data is deleted at the next cleanup. **Cancel** undoes the whole change.
- **Escape** in a field gives the previous value back. Going through the page with `Tab` changes nothing.
- **Restore the default values** restores the card you are on and nothing else; the language and a notification snooze stay.

## The Diagnostic tab

Advanced mode, Diagnostic tab: what this computer is made of, and what KernelPulse can measure on it. Blocks: **Hardware** (computer, system, processor, memory, disks, network cards, graphics), **Activity** (processor total and per core, memory and swap, disks, network), **Capabilities** (each measure is Available, Limited or Unavailable, with the reason), **Collector**, **History database**, **Notifications** (what the notification policy did, written by the collector once an hour) and **AI provider** (configured, and reachable after a click on Check). A measure with no source shows "not measured" and why, never 0. **Copy the diagnostic report** copies the text of the tab; it holds nothing that the tab does not show.

- The tab reads the computer when you open it and when you click **Read again**, away from the window. The date at the top says when the hardware, the capabilities, the database and the notifications were read. The activity and the collector are live, except while the display is paused ("frozen").
- A reading that lasts more than 20 seconds is abandoned. After two abandoned readings, restart KernelPulse to read again.
- Normal use needs no administrator rights. A line that depends on rights says so; with the collector running, it says that the collector measures with its own rights. Windows gives the temperatures to administrators only.
- **Background tasks**: the section lists the heavy jobs the collector runs in short steps (the hourly update of the usual ranges) with their state (Scheduled, Waiting and why, Running, Suspended, Done, Failed, Cancelled). You can suspend, resume or cancel one, not postpone it. A task that failed says so in a plain sentence; the technical detail is in its tooltip. The analyses put off with "Send later" are not listed here: they are on the AI page. They need the collector; without it the section says so.
- With a narrow window, the tabs go on a second row.

## What is measured, and its limits

Anything a computer gives no figure for is shown as "not measured" (a dash, or a sentence), never as 0. The Diagnostic tab says which source is used or why there is none.

- **GPU** (column, gauge, curve, card tile). *Windows*: the "GPU Engine" performance counters; for a program, its busiest kind of engine, the instances of a kind added up, at most 100 %; for the whole computer, the busiest physical engine. Software rendering (Microsoft Basic Render Driver) and neural processors (NPU) are not counted as a GPU. *Linux*: the engine times that the graphics drivers publish for each of their clients (DRM, `/proc/<pid>/fdinfo`); without administrator rights only **your own programs** are seen, and the Diagnostic tab says so; a driver that only gives a single figure for the card gives the total and nothing per program. The GPU is read with the collection, spaced out when reading it is costly, and is **not stored in the history**: it is only live.
- **Connections per application** (Network column of the simple list, Connections tile): the number of established TCP connections and open UDP endpoints of the program, read at most every 5 seconds. No remote address or host name is kept. It is a count, **not a speed**: the network rate per program cannot be measured without administrator rights. *Linux*: without administrator rights, the programs of other users cannot be read.
- **Camera, microphone and location per application.** *Windows*: read from the records of the privacy settings ("recent activity"), those of your account and those of the whole computer (mostly services, which appear under their host program, for example `svchost.exe`, because the machine-wide records are matched by path), read only and without administrator rights, at most every 10 seconds. A few built-in Windows or Store applications cannot be matched to a program, so they can be missing: the Diagnostic tab keeps these measures at **Limited**, permanently. A record belongs to an application (a program, or a package), not necessarily to one process. *Linux*: an access is seen while it lasts, through the open files of the programs, and its end is remembered for 24 hours (not after a restart). The camera is seen through open video devices, which are not always cameras; the microphone through the sound devices, and behind a sound server (PipeWire, PulseAudio) the server is shown instead of the program; the location is **not measured**. The programs of other users need administrator rights.
- An icon or a state is **a hint, not a verdict**: "nothing seen" does not mean that nothing happened.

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

## Installing and uninstalling

There is no installer package yet. Two scripts per system install the two programs **for your user, without administrator rights**, and remove them cleanly (the commands and the details are in the [build guide](BUILD.md#install-and-uninstall)): `scripts\windows\install.ps1` and `uninstall.ps1`, `scripts/linux/install.sh` and `uninstall.sh`. On Windows, KernelPulse also appears in **Settings > Apps > Installed apps**.

- **Installing** again updates: the running programs from that folder are stopped, replaced (the previous version is put back if a step fails) and the collector is started again if it was running. An update never switches the automatic start on or off; `--autostart` / `-Autostart` switches it on.
- **Uninstalling** stops the programs started from the install folder, removes the automatic start, the files, the shortcut and the entry. **The history, the settings and the API keys are kept** unless you ask for them to be deleted (the script asks; `--purge-data` / `-PurgeData` does it without asking). Deleting them cannot be undone.
- By hand: `kernelpulse-collector --uninstall` removes the automatic start; with `--purge-data` it also deletes the history, the settings and, through `kernelpulse --delete-api-keys`, the keys of the keyring. Do it **before** deleting the programs.

## Command line

Both programs answer `--help` (`-h`) and `--version` (`-V`); the help is written in the language of your system.

| Program | Option | What it does |
|---|---|---|
| `kernelpulse` | `--delete-api-keys` | Delete the API keys kept in the system keyring and exit. |
| `kernelpulse` | `--help`, `--version` | Print the help or the version, then exit. |
| `kernelpulse-collector` | `--foreground` | Stay attached to the terminal (Linux: log on stderr). |
| `kernelpulse-collector` | `--once` | Take one sample, write it to the history and exit. |
| `kernelpulse-collector` | `--install-autostart` | Start with your session (refused from a temporary or downloads folder). |
| `kernelpulse-collector` | `--uninstall-autostart` | Remove the automatic start. |
| `kernelpulse-collector` | `--autostart-status` | Tell whether the automatic start is installed and the binary unchanged. |
| `kernelpulse-collector` | `--refresh-autostart` | After an update: record the new hash of the program if it is the registered one; an automatic start that you switched off stays off. |
| `kernelpulse-collector` | `--uninstall` | Remove the automatic start before the programs are deleted. The history, the settings and the API keys are kept. |
| `kernelpulse-collector` | `--purge-data` | With `--uninstall`: also delete the history, the settings and the API keys. This cannot be undone. |
| `kernelpulse-collector` | `--help`, `--version` | Print the help or the version, then exit. |

An unknown option prints the help and exits with an error.

## FAQ

**Is my data sent anywhere?** No. The history stays in a local database that only your user can read. The only thing that can leave your computer is an AI dossier that you read and send yourself.

**Does it slow my computer down?** It is designed to be light: the collector samples slowly and groups its writes. Measured figures and the current status of the budgets are in the README.

**Is a "Verified" program safe?** Not necessarily. The badge only says that the publisher's signature is valid.

**Why is the history empty?** The collector is probably not running. The window says so, shows the time of the last record and offers a **Start the collector** button; `kernelpulse-collector --install-autostart` starts it with every session.

**Why is there a dash instead of a number, or no icon?** The computer gives no figure for it ("not measured"), which is not the same as 0. See "What is measured, and its limits" and the Diagnostic tab.

**Why does the period list grey out some choices?** The history kept does not go back that far. Raise the retention in the settings: it takes effect for what is recorded from then on.

**Can I lose history?** After a sudden stop, up to one write delay (5 minutes by default). You can lower the delay in the settings at the cost of more disk writes.

**Where is my data?** In the user data folder of your system (the history database and the collector log) and the configuration folder (settings). Deleting them resets KernelPulse.

## Troubleshooting

- **Banner saying that the collector is not running**: click **Start the collector** in the banner. If it says that the collector was not found in the folder of KernelPulse, reinstall KernelPulse so that both programs are in the same folder; if it stopped at once or does not answer, try again, and read `collector.log` in the data folder, which says why. To have it start with every session, run `kernelpulse-collector --install-autostart` (the banner advises it only when the automatic start is not installed).
- **The collector stopped by itself**: when it stops, `collector.log` gives the reason (Ctrl+C, the terminal was closed, the session is ending, a stop was requested, or an error). When the previous run did not stop cleanly (killed, crash, power cut), the next start writes it, with the time of the last record in the history, and a panic is written with its message and place. A collector started from a terminal may stop when that terminal is closed.
- **Banner "The collector running is from another version of KernelPulse: local mode, history curves from the database only." (version mismatch)**: the window and the collector must be the same version. Restart the collector: close your session and open it again, or stop `kernelpulse-collector` and start it again. Meanwhile the window works on its own and the curves come from the database only.
- **Banner saying that the collector was refused as an unexpected program**: another program answers where the collector should. Close it, or reinstall KernelPulse from its official page, then restart KernelPulse.
- **A process cannot be closed**: you may lack the rights (a program of another user or of the system). The confirmation or the error window says so; do not run KernelPulse with more rights than needed.
- **"Your changes are not saved yet."**: the settings file cannot be written. Free some disk space or check its access rights, then click **Retry**.
- **Writing to disk fails**: the measurements stay in memory and the collector retries by itself. Free some disk space, check that the history folder can be written to, or press **Write now** once it is fixed.
- **AI analysis fails**: check the provider and the key in Settings, "AI analysis", your network connection, and that `claude` is installed if you use Claude Code.
- **A recent event is missing from the History lists**: it may still be waiting in memory; wait for the next write or press **Write now**.

## KernelPulse is not an antivirus

KernelPulse is not an antivirus. It watches your computer's activity and helps you understand it, but it does not detect, block or remove malware. Keep your antivirus turned on.

- A **valid publisher signature** ("Verified" badge) does not guarantee that a program is safe.
- The AI report **can be wrong**: never disable a protection based only on it.
- Faced with a suspicious program, **scan it with your antivirus** rather than relying on KernelPulse. No screen of KernelPulse tells you that a program is "safe" or "malicious".
