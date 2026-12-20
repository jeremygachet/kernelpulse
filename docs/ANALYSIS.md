English | [Français](ANALYSIS.fr.md)

# Functional analysis — process tracking tools

Goal: keep the best of each existing tool to build a graphical, cross-platform process manager
(Windows + Ubuntu), with history, detection of problematic programs and AI analysis.

## 1. Survey of tools

| Tool | Platform | Strengths to reuse | Limits |
|---|---|---|---|
| **htop** | Linux/BSD/macOS | Per-core CPU gauges, memory, swap; sort by column; tree view; incremental filter/search; signal sending; `nice`; multi-process marking; PID tracking; configurable columns | No history, no graphs, terminal only |
| **btop / bpytop** | Linux/macOS/Win (partial) | Real-time CPU / memory / network / disk graphs, themes, very readable | No persistent history, no analysis |
| **bottom (btm)** | Multi (Rust) | Rust + `sysinfo`, per-process graphs, grouping by name, configurable widgets | TUI, history in memory only |
| **glances** | Multi | Alert thresholds (OK / CAREFUL / WARNING / CRITICAL), alert log, export (InfluxDB, Prometheus), web mode | Heavy (Python), basic analysis |
| **atop** | Linux | **Continuous on-disk logging + replay** ("rewind" the state from 2 h ago), accounting of terminated processes, per-process disk I/O | Austere interface, Linux only |
| **below** (Meta) | Linux | Historical recording and time navigation, cgroups | Linux only, server-oriented |
| **Process Explorer** (Sysinternals) | Windows | Parent/child tree, open handles & DLLs, signature verification, **VirusTotal** integration, per-process graphs, "Find window's process" | Windows only, no history |
| **System Informer** (formerly Process Hacker) | Windows | Services, per-process network connections, GPU, I/O priorities, memory dumps | Windows only |
| **Task Manager / Resource Monitor** | Windows | Application history (cumulative CPU time), startup impact, per-process disk/network, "not responding" processes | Few technical details |
| **GNOME System Monitor / KSysGuard** | Linux | Simple graphical interface, short historical graphs | No analysis |

## 2. Retained features

### Core (inspired by htop)
- Gauges: global and **per-core** CPU, memory, swap, load, uptime, number of tasks.
- Process table: PID, PPID, user, state, CPU %, memory (RSS/virtual), threads (Linux),
  disk read/write, run duration, command.
- Sorting by any column, incremental **search/filter** (name, PID, command).
- **Tree view** parent/child (htop `F5`, Process Explorer).
- Actions: end (SIGTERM), kill (SIGKILL), suspend / resume (Unix), change priority.
- Tracking of a selected process (the detail panel stays attached to the PID).

### Visualisation (btop, bottom, Process Explorer)
- Real-time global CPU / memory graphs.
- Per-process CPU / memory / I/O graphs in the detail panel.

### History (atop, below, Task Manager)
- In-memory circular buffer (≈ 10 min at 1 s resolution) for the graphs.
- **Sampled SQLite persistence** (every 5 s): system + top processes.
- "History" view: cumulative consumers, log of processes that appeared/ended and system curves over a
  **displayed period** of 5 min, 1 h, 3 h, 1 day, 3 days, 14 days or 30 days, shared with the simple-mode
  timeline and the Processes tab. The data comes from the finest source that covers the period (memory,
  raw samples, per-minute or per-hour aggregates), 500 points per curve at most, read-only and off the
  interface thread. Programs are kept less long than the system as a whole, so their curves may be shorter.
- Configurable retention with automatic purge.

### Detection of problematic processes (glances, atop, Resource Monitor)
Heuristic rules, each with a level (Info / Warning / Critical) and an explanation:
- **Sustained CPU**: above threshold for N seconds (infinite loop, spin-lock).
- **Probable memory leak**: monotonic RSS growth (positive linear regression slope and
  strong correlation) over the window.
- **Excessive memory**: share of total RAM above a threshold.
- **Zombie** / defunct process not reaped by its parent.
- **I/O blocked**: persistent `D` state (uninterruptible sleep) (Linux).
- **Disk I/O storm**: sustained high read/write throughput.
- **Crash loop / restart**: same executable relaunched frequently with new PIDs.
- **Fork bomb / child explosion**: number of children rising sharply.
- "Problems" tab listing active anomalies + history of anomalies in the database.

### AI analysis (new)
- One click on "Analyze {program}" (context menu, or "Explain with AI" in the application card): builds a context file (identity, command
  **with secrets redacted (best effort, review the file before sending)**, parent/children, historical statistics, detected anomalies) and sends it
  to the chosen provider: Claude API (Anthropic, model `claude-opus-5-5` by default), Gemini API
  (Google) or the local Claude Code CLI.
- Reply as a short sheet (in short, what it is, resource use, points of attention, what to do, going
  further), then a **conversation**: up to 10 questions per analysis, each resent with the dossier and
  the earlier turns; up to 3 suggested questions only fill the field. The provider contract is
  `AiProvider::converse(system, dossier, turns)` (it replaced `analyze`). "New analysis" abandons a request
  in progress: Claude Code is stopped at once, an API request cannot be interrupted and the next
  analysis waits for it (10 min at most for Claude, 2 min for Gemini).
- Never automatic: sending is explicit, and the content sent is visible before sending.
- API keys live in the operating system keyring (the `ANTHROPIC_API_KEY` / `GEMINI_API_KEY` variables are only a
  fallback); extensible `AiProvider` architecture.

### Local analysis and background tasks (lot 3)
Two complementary families, kept apart:
- **Local calculation** (statistics on the history of the machine, no new dependency, nothing leaves the PC): the **usual range** of each program (median and 95th percentile of the minute and hour roll-ups, reliable from 240 minutes of history; read from histograms with bins 6 % wide, so within 3 % of the exact value, and exact for a series that never changes; the roll-up rows exist only for the biggest consumers of each window, the 30 by processor and the 30 by memory by default (`persist_top_n`), so the minutes of a program and the 240-minute threshold count the minutes it was among them: the range describes the program when it is among the heaviest), the **slow memory drift** (least-squares trend, from 3 days), the **triage** that lowers a memory-leak or sustained-CPU alert from Warning to Information when the program is within its usual range (never Critical, Impersonation, NewApplication or another kind; setting `insights.triage`, whole feature `insights.enabled`, both switches in the Alerts card of the Settings tab) and the **incidents** (alerts of the same program or parent less than 10 minutes apart, "By incident" in Problems).
- **AI** (explains, advises; only on a click, on a dossier the user has read): the subjects Process, Program, Alert and Machine; "Explain this alert" (also when the process is gone), "Take stock" of a period, a complete per-program dossier with its usual range and trend; the dossier carries sorted results, not raw lists. Effort per type (sheet medium, alert low, report high, capped by the user's setting) and optional model per type, shown before sending.
- **Background tasks** (`core/jobs`): a heavy job of the collector is made of short steps (50 ms at most) with a checkpoint, and the Diagnostic tab can suspend, resume or cancel it, not postpone it. The hourly refresh of the usual ranges is one of them. The job host refuses `ScheduledAnalysis`: an analysis put off with "Send later" is not a task of the collector and is not listed in the Diagnostic tab; the interface keeps it (`scheduled_analyses.json`) and lists it on the AI page, with its own triggers (now, when idle, at a time) and conditions (AC power only, idle only). It keeps its frozen dossier, provider and model, and is sent only while the interface is open, after a "Send it now?" if it was missed.
- **Two copies of the usual ranges.** The collector builds its set (first build one minute after its start, then every hour) and its analyzer reads it: **alerts raised during the first minute after the start have no set and are not triaged**. The interface builds its own copy, on a thread of its own, about 20 s after launch and then every hour, with the same builder; the collector's set is not shared over the link. The interface's builder pauses at least four times as long as it worked between two steps, so it takes a fifth of a core at most.
- Storage: schema v4 (`process_events.parent`), protocol 4. Measured on a synthetic database of the size of 5 days of history: complete build of the ranges ~50 ms (115 000 rows, 288 programs, 25 ms steps), refresh ~86 ms once an hour, machine dossier of 5 000 alerts ~13 ms. Incident grouping reads the newest 5 000 alerts of the period.
- Memory of a build: a build keeps three weighted histograms (processor, memory, instances) and a few counters per program, never the rows. On the largest history of the Standard retention (14 days of minute rows and 90 days of hour rows, 322 560 + 86 400 rows, release build, shared PC) it takes 250 to 380 ms of work in 25 ms steps and holds about 0.4 MiB (0.5 MiB measured with the chunk being read); keeping a 24-byte sample per row took 15 MiB and about the same time.

## 3. Later ideas (roadmap)
- Per-process network **throughput** and remote addresses, open files / handles, loaded modules (Process Explorer). The *count* of connections per program is done.
- Signature verification + SHA-256 fingerprint and reputation (VirusTotal).
- systemd services / Windows services, startup programs.
- Video memory per process. (GPU utilisation per process is done: Windows "GPU Engine" counters, Linux DRM `fdinfo`, live only.)
- Custom alert rules + desktop notifications.
- Prometheus / CSV export, atop-style temporal "replay" mode.
- Secondary TUI mode (ratatui) sharing the same core.
