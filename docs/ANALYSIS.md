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
- "History" view: cumulative consumers over 1 h / 24 h / 7 d, log of processes that appeared/ended,
  system curves over the period.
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
- "Analyse with AI" button on a process: builds a context file (identity, command
  **with secrets redacted (best effort, review the file before sending)**, parent/children, historical statistics, detected anomalies) and sends it
  to the chosen provider: Claude API (Anthropic, model `claude-opus-5-5` by default), Gemini API
  (Google) or the local Claude Code CLI.
- Structured reply: probable role of the program, diagnosis, risks (security / stability),
  recommended actions.
- Never automatic: sending is explicit, and the content sent is visible before sending.
- API keys live in the operating system keyring (the `ANTHROPIC_API_KEY` / `GEMINI_API_KEY` variables are only a
  fallback); extensible `AiProvider` architecture.

## 3. Later ideas (roadmap)
- Per-process network connections, open files / handles, loaded modules (Process Explorer).
- Signature verification + SHA-256 fingerprint and reputation (VirusTotal).
- systemd services / Windows services, startup programs.
- Per-process GPU.
- Custom alert rules + desktop notifications.
- Prometheus / CSV export, atop-style temporal "replay" mode.
- Secondary TUI mode (ratatui) sharing the same core.
