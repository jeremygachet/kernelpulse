English | [Français](RELEASE-NOTES.fr.md)

# Release notes

KernelPulse is a **0.1.0 pre-release**: no ready-made program is published, you build it from source ([build guide](BUILD.md)). The newest changes come first.

## 20 to 22 December 2026: understand an alert

### From the alert itself
- **"Explain this alert"** on every alert, in simple mode and in the Problems tab. A dossier is prepared; **nothing is sent before you click "Analyze"**.
- An alert can be explained even after the process is gone: the dossier is rebuilt from the history, with command lines masked.
- **"Take stock"** of a period gives a report on the machine; each program also has a full dossier (instances, publisher, usual level, trend).

### Computed on your computer, without AI
- **Usual level** of each program (CPU and memory), once 4 hours of history exist.
- **Memory that rises slowly**, from 3 days of history.
- **Alert triage**: an alert that stays within what is usual for that program drops to "Information", with the reason on screen. It is never hidden, and critical alerts are never lowered.
- **Incidents**: close alerts of the same program are grouped.

### AI analyses and background tasks
- Effort and model can be set per kind of analysis.
- **Deferred analyses** ("Send later": when the computer is idle or at a chosen time, only on mains power if you wish). The dossier stays the one you saw.
- Long computations are tasks you can suspend, resume or cancel.

### Icon and privacy
- The KernelPulse logo is the icon of both programs, of the window, of the Start-menu shortcut and of the installed-apps list.
- Dossiers sent to an AI mask the values that name the user, Windows paths included.

### Fix
- The confirmation window (Kill, Terminate…) shows its whole title and takes the size of its content.

## 18 December 2026: a clearer simple mode

- **Displayed period** of your choice (5 minutes to 30 days), the same in every view, with an overview strip to move it.
- Application list: sort by column, click the whole row, a menu per row, small curves, connections and camera, microphone and location icons.
- Application card in plain language.
- **GPU** per process, live.
- Settings apply at once, in cards with a simple and an advanced part.
- One-click AI analysis: a short sheet, then a conversation.
- **Diagnostic** tab (advanced mode).
- "Start the collector" button when it is stopped; the collector records why it stops.
- Clean install and uninstall scripts (Windows and Linux).

### Fixes
- "Ignore in future" no longer brings the alert straight back, grouped alerts included.
- A settings file that cannot be read is no longer overwritten with the defaults; a file with a byte order mark is read.
- The chosen theme applies on click.

## 13 December 2026: less noise, more help

- Alerts grouped by program; notification settings (presets, per kind, snooze).
- Help (F1), contextual help and a guided tour.
- Fewer disk writes: measurements are written in batches, with an adjustable delay.
- "Kill" button on the rows, with confirmation and the number of subprocesses.

## 6 to 11 December 2026: first complete version

- Window-less collector and local SQLite history, with adjustable retention.
- Simple and advanced modes, in English and French, dark or light theme.
- Alerts for a new application, an impersonated system program and problems (sustained CPU, memory, leak, zombie, crash loop...).
- Process actions, all with confirmation.
- Optional AI analysis: Claude API, Gemini API or Claude Code.

## Known limits

- KernelPulse is **not an antivirus**: keep yours on.
- The resource targets (CPU, memory) are **not met**: they were measured on Linux only ([measurements](perf/2026-lot1-linux.md)).
- Windows: built and used on Windows 11 (ARM64); the [checklist](BUILD.md) is not finished. The recent Linux code was not compiled on the machine that wrote it.
- The binaries are not signed.
