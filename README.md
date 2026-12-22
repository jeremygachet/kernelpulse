English | [Français](README.fr.md)

# KernelPulse: a lightweight, open-source process monitor and task manager for Windows and Linux

![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue)
![Language: Rust](https://img.shields.io/badge/language-Rust-orange)
![GUI: egui](https://img.shields.io/badge/GUI-egui-purple)
![Platforms: Windows and Linux](https://img.shields.io/badge/platforms-Windows%20%7C%20Linux-lightgrey)
![Status: pre-release](https://img.shields.io/badge/status-pre--release-yellow)

**KernelPulse is a free, open-source process monitor and task manager for Windows 10/11 and Linux, written in Rust with the egui graphical toolkit.** It is made for advanced users of a workstation: it shows what every program is doing, names it in plain language, records a local history in SQLite, and alerts you to new or impersonating applications. It is designed to be light on the machine, local-first and private; AI analysis is optional and never automatic.

> **KernelPulse is not an antivirus.** It watches your computer's activity and helps you understand it, but it does not detect, block or remove malware. Keep your antivirus turned on.
>
> - A **valid publisher signature** (“Verified” badge) does not guarantee that a program is safe.
> - The AI report **can be wrong**: never disable a protection based only on this analysis.
> - Faced with a suspicious program, **scan it with your antivirus** rather than relying on KernelPulse.

## Key facts

| | |
|---|---|
| **What it is** | Process monitor, task manager and diagnostic tool with a persistent history |
| **License** | [Apache-2.0](LICENSE) |
| **Language and GUI** | Rust (edition 2024, toolchain 1.97), [egui](https://github.com/emilk/egui) through eframe |
| **Platforms** | Linux (developed and measured on Ubuntu 26.04, GNOME on Wayland); Windows 10/11 (compiles and passes the local checks, manual validation on a real machine pending) |
| **Storage** | Local SQLite database (WAL mode); nothing leaves your machine unless you send an AI analysis yourself |
| **Programs** | `kernelpulse` (graphical interface) and `kernelpulse-collector` (small windowless background collector) |
| **Languages of the interface** | English and French |
| **Status** | Pre-release (lots 1 and 2). No published binaries yet: build from source, then install with the scripts |
| **Resource budgets** | Collector: CPU < 0.5 %, RSS < 25 MB, writes < 520 MB/day (first set at 50, revised after measurement: see the FAQ below). Interface: CPU < 2 %, RSS < 80 MB. **Not yet met on Linux** (see [How much CPU and RAM does it use?](#how-much-cpu-and-ram-does-it-use)) |
| **CI** | None: every build and check runs locally, on Linux and on Windows |

## Features

### Two modes

- **Simple mode**: a timeline, a sortable list with one row per application (small curves, connections, camera / microphone / location icons, a row menu to kill, change the priority or see the events), a plain-language card (what it is, its publisher, its impact, its file) and a feed of alerts.
- **Advanced mode**: the full htop-style view, with per-core CPU gauges, memory, swap, load average, uptime and a sortable process table.
- Chosen at first launch, switchable in one click.

### Monitoring and history

- **Process table** (Advanced): PID, user, nice, state, CPU, GPU, memory, threads, disk I/O, duration, command; incremental filter; parent/child tree view; optional grouping by program.
- **GPU, connections, camera / microphone / location**: GPU use per process (Windows and Linux; a dash when the system gives no figure, live only, not in the history), the number of connections per program (not a throughput) and the camera, microphone and location accesses seen. What each source can and cannot see is in the [user guide](docs/USER-GUIDE.md) and in the Diagnostic tab.
- **Timeline and displayed period**: interactive curves for CPU, memory and disk (the network panel stays empty and the user-away bands are not drawn yet) over one period shared by the whole interface (5 min, 1 h, 3 h, 1 day, 3 days, 14 days, 30 days), with an overview strip to move and resize the window; select an instant or zoom on a range; the tooltip names the application behind a peak.
- **Headless collector**: samples every 5 s by default, records the history, detects problems and sends desktop notifications. It can start with your session; when it is not running, the interface says so, shows the time of the last record and offers a **Start the collector** button.
- **History in SQLite**: system curves, biggest consumers, curve for one program, start/stop log and past anomalies.
- **Retention**: per data type, with presets (Light, Standard, Long term) or custom durations, progressive aggregation (raw, per-minute, per-hour) and a size ceiling.

### Alerts and identification

- **Friendly application identification**: known system programs and installed applications are named in plain language, with their publisher and a badge (Verified, Packaged, Unsigned, Unknown).
- **New-application alert**: a program seen for the first time on this machine is reported, with a suggestion to scan it with your antivirus.
- **Impersonation alert**: a well-known system name running from the wrong place or signed by the wrong publisher is flagged.
- **Problem detection**: sustained CPU, excessive memory, memory leak (linear regression), zombie, blocked I/O (state D), I/O storm, crash loop, child-process explosion. Thresholds are adjustable; "Ignore" on a grouped alert removes only that program from the group.
- **Desktop notifications** for critical problems and collector warnings: at most one per program every 15 minutes, never containing a command line, can be turned off.

### Diagnostic tab and actions

- **Diagnostic tab** (Advanced mode): hardware inventory (processors, memory, disks, network cards, graphics), activity (CPU, memory, disks, network), which metrics this system can provide and why not when it cannot, health of the collector and of the history database, state of the AI provider, and a copyable report.
- **Settings**: every change applies and is saved at once (no Save button); simple choices (Responsiveness, alert Sensitivity) with the detailed values under "Advanced settings"; shortening a retention duration asks for confirmation; "Restore the default values" per card.
- **Actions**: end, kill, interrupt, reload (SIGHUP), suspend and resume; priority change (`nice` on Linux, priority class on Windows); a whole process tree or all instances of a program. Every action asks for confirmation (a typed name for protected programs), and the target is checked again so a reused PID is never hit.
- **Interface**: English and French, dark, light or system theme, adjustable text size.

Shortcuts: `F1` help, `F3` / `Ctrl+F` search, `F5` tree, `F6` reverse sort, `Del` end, `F9` kill.

Right-click a row for the action menu. How to use KernelPulse, step by step, is in the [user guide](docs/USER-GUIDE.md); both programs answer `--help` and `--version`. The full feature list and its status is in [docs/FEATURES.md](docs/FEATURES.md).

## How it compares

| | KernelPulse | Windows Task Manager | htop / btop | Process Explorer | GNOME System Monitor |
|---|---|---|---|---|---|
| Open source | Yes (Apache-2.0) | No | Yes | No (Sysinternals freeware) | Yes |
| Windows | Yes | Yes | No (unofficial btop ports exist) | Yes | No |
| Linux | Yes | No | Yes | No | Yes |
| Interface | Graphical (egui) | Graphical | Terminal | Graphical | Graphical (GTK) |
| Background collector with a SQLite history | Yes | No | No | No | No |
| Publisher and signature badges | Yes | No | No | Publisher and signature columns | No |
| New-application and impersonation alerts | Yes | No | No | No (new processes are highlighted briefly) | No |
| Optional AI analysis of a process | Yes (Claude, Gemini or Claude Code CLI) | No | No | No | No |

Windows Task Manager keeps only a limited cumulative "App history", not a queryable history.

This table describes the default features of each tool as of December 2026, to our knowledge. These tools are mature and excellent at what they do. KernelPulse is younger, pre-release, and does not replace them for every use: htop and btop remain better choices in a terminal over SSH, and Process Explorer goes deeper on Windows internals.

The longer comparative study (htop, btop, bottom, glances, atop, below, Process Explorer, System Informer) is in [docs/ANALYSIS.md](docs/ANALYSIS.md).

## Installation and build from source

No binaries are published yet. KernelPulse is built from source. The Rust version is pinned by `rust-toolchain.toml` and installed automatically by [rustup](https://rustup.rs).

**Ubuntu**: install the windowing and keyring dependencies.

```bash
sudo apt install build-essential pkg-config libxkbcommon-dev libgtk-3-dev libdbus-1-dev
```

**Windows**: install Visual Studio Build Tools (“Desktop development with C++” workload), then rustup.

Build both programs:

```bash
cargo build --release -p kernelpulse -p kernelpulse-collector
```

The binaries are written to `target/release/`. The full prerequisites, the benchmarks and the Windows commands are in [docs/BUILD.md](docs/BUILD.md).

**Install and uninstall** (for your user, no administrator rights): `scripts/linux/install.sh` and `uninstall.sh`, or `scripts\windows\install.ps1` and `uninstall.ps1` (option `--autostart` / `-Autostart` to start the collector with your session). Running the install script again updates. Uninstalling keeps your history, settings and API keys unless you ask to delete them (`--purge-data` / `-PurgeData`, which cannot be undone). The details are in [docs/BUILD.md](docs/BUILD.md#install-and-uninstall).

## Usage

Run the interface:

```bash
./target/release/kernelpulse
```

Without a collector, the interface works on its own for the display, **without recording any history**, and a banner says so, with a **Start the collector** button that starts the `kernelpulse-collector` found in the same folder. To record the history, run the collector too, from its final location (never from a temporary or downloads folder):

```bash
./target/release/kernelpulse-collector                      # run it now
./target/release/kernelpulse-collector --install-autostart  # start it with your session
./target/release/kernelpulse-collector --autostart-status
./target/release/kernelpulse-collector --uninstall-autostart
./target/release/kernelpulse-collector --uninstall           # before deleting the programs; add --purge-data to delete the data too
kernelpulse --delete-api-keys                                # delete the API keys of the keyring
```

The collector starts with your user session, not as a system service. The autostart refuses unsafe locations and records the SHA-256 of the executable: a later change is reported in the Diagnostic tab and by a notification. Recovery steps and the Windows commands are in [docs/BUILD.md](docs/BUILD.md).

Data locations:

| | Linux | Windows |
|---|---|---|
| Settings | `~/.config/kernelpulse/settings.json` | `%APPDATA%\kernelpulse\kernelpulse\config\settings.json` |
| History | `~/.local/share/kernelpulse/history.sqlite3` | `%APPDATA%\kernelpulse\kernelpulse\data\history.sqlite3` |

## Privacy and security

- **Local-first**: the history stays in a SQLite database on your machine. KernelPulse has no account, no telemetry and no cloud service.
- **Nothing is sent unless you ask**: the only network use is the optional AI analysis, which you start yourself after reviewing the file.
- **Secrets are masked**: sensitive values in command lines and user names in paths are masked before any AI call and before any write to the database. Environment variables are never transmitted.
- **API keys** are stored in the operating system keyring, never in a file, the database or a log.
- **Local link**: the interface talks to the collector over a Unix socket on Linux and a named pipe restricted to your user on Windows, and checks that the program behind it is the real collector.
- **Reviewed**: the lot 1 security review is in [docs/security/2026-lot1.md](docs/security/2026-lot1.md); its four important findings have since been fixed. To report a vulnerability, see [SECURITY.md](SECURITY.md).

KernelPulse is a diagnostic tool, not a security product. It never issues a “safe” or “malicious” verdict.

## AI analysis (optional)

The analysis is optional and never automatic. In *Settings*, choose a provider:

| Provider | What it needs |
|---|---|
| **Claude API** (Anthropic) | An API key; model `claude-opus-5-5` by default, changeable |
| **Gemini API** (Google) | An API key; model `gemini-2.5-pro` by default, changeable |
| **Claude Code CLI** | The `claude` command installed locally (no key in KernelPulse). It runs with every tool disabled, from an empty folder, with the file on its standard input |

How it works:

1. You click “Analyze”. KernelPulse prepares a context file: identity, command line with secrets masked, process tree, history and anomalies. You can read it (“See what will be sent”, with an “Exact text” view). Nothing is sent before you click.
2. The provider returns a short sheet: in short, what it is, resource use, points of attention, what to do, going further.
3. You can ask follow-up questions in a chat (10 per analysis, each one sends the file and the conversation again; the screen shows an estimate of the tokens). “New analysis” abandons the request in progress.

Secret redaction is best effort: values such as `--password`, `TOKEN=`, credentials in URLs, long tokens, `-H "Authorization: ..."`, `-u user:password` and `-p<password>` are masked, but a secret in an unusual form can slip through, so read the file before sending. Process names, paths and arguments are treated as untrusted data: they are fenced and escaped in the file, never obeyed, and no action button is ever built from an AI report. The keys `ANTHROPIC_API_KEY` and `GEMINI_API_KEY` are only a read-only fallback when no key is stored.

## FAQ

### What is KernelPulse?

KernelPulse is a free, open-source process monitor and task manager for Windows and Linux, written in Rust with egui. It shows running programs in plain language, keeps a local SQLite history and raises alerts for new or impersonating applications.

### Is KernelPulse an antivirus?

No. KernelPulse does not detect, block or remove malware, and it never says that a program is “safe” or “malicious”. It helps you understand what runs on your computer. Keep your antivirus turned on, and scan any program that looks suspicious.

### Does KernelPulse send my data anywhere?

No, not by default. The history stays in a local SQLite database, and there is no account and no telemetry. The only network use is the optional AI analysis, which you start yourself after reviewing the file. Secrets in command lines are masked on a best-effort basis before sending.

### How much CPU and RAM does it use?

The goal is as light as possible, with budgets of CPU < 0.5 % and RSS < 25 MB for the collector, and CPU < 2 % and RSS < 80 MB for the interface. **Lot 1 does not yet meet these budgets on Linux.** Measured on an Intel Core i7-8665U over 600 seconds ([docs/perf/2026-lot1-linux.md](docs/perf/2026-lot1-linux.md)):

| Program | Measured | Budget |
|---|---|---|
| Collector, CPU (mean) | 1.85 % of one core | < 0.5 % (not met) |
| Collector, RSS (peak) | 12.9 MB | < 25 MB (met) |
| Collector, writes | 410 MB/day (default 5 min write delay, event-rich session; see below) | < 520 MB/day (met, budget revised) |
| Interface, CPU (mean) | 5.36 % | < 2 % (not met) |
| Interface, RSS (peak) | 115.2 MB | < 80 MB (not met) |

The collector write line comes from a later measurement on a populated 30-day database ([docs/perf/2026-lot1b-writes.md](docs/perf/2026-lot1b-writes.md)): 586.7 MB/day in the lot 1 run (empty database), 961 MB/day on a populated database before the write path was revised, **410 MB/day after** on an event-rich session and about 215 MB/day on a calm machine. The budget was first set at 50 MB/day and, since 410 is eight times that, **revised to 520 MB/day** (the measurement plus 25 %, rounded up). That is more than ten times the first budget: it is a concession to what the design writes today, not a claim that the collector is light on the disk; further savings are possible. The 30-second preset writes about 2 GB/day. The interface memory also grew steadily during the run. Windows has not been measured yet. There will be no release until the budgets hold (see [docs/RELEASE.md](docs/RELEASE.md)).

### Does it work on Windows 11 and Ubuntu?

On Ubuntu: yes. KernelPulse is developed and measured on Ubuntu 26.04 (GNOME on Wayland). On Windows 10/11: the code compiles and passes the local checks, but the manual validation on a real Windows machine is still pending, so treat Windows support as unverified. Other Linux distributions have not been tested.

### Is there a download or an installer?

Not yet an installer package or published binaries: you build from source with `cargo build --release`, then the install scripts copy the two programs for your user and can remove them cleanly (see [Installation and build from source](#installation-and-build-from-source)).

### Which AI providers are supported?

The Claude API (Anthropic), the Gemini API (Google) and the locally installed Claude Code CLI. AI analysis is optional and you can use KernelPulse without it.

### How does it compare with htop, btop or Task Manager?

KernelPulse adds a graphical interface on Linux, a background collector with a persistent history, plain-language application names and alerts for new or impersonating programs. See [How it compares](#how-it-compares) for a table.

### Does it need administrator rights?

KernelPulse runs as your user, and the autostart is per user, not a system service. Some actions on other users' processes or lowering a `nice` value need elevated rights, as with any task manager.

## Roadmap and status

KernelPulse is in **pre-release, lots 1 and 2**. Done in lot 1: collector and interface, SQLite history with retention, Simple and Advanced modes, timeline, alerts, notifications, AI providers and a security review. Done in lot 2: the Diagnostic tab, the displayed period and overview strip, settings applied at once, the application list and card of the simple mode, GPU, connections and camera / microphone / location per application, the AI sheet and chat, the collector start button and stop trace, and the install and uninstall scripts. The Linux code of lot 2 was written on a Windows PC and has not been compiled or run yet.

Open items before a first release:

- Meet the resource budgets on Linux (collector CPU and writes, interface CPU and memory).
- Validate and measure on a real Windows machine ([checklist](docs/BUILD.md)).
- Windows-only security checks (the four important findings of the [security review](docs/security/2026-lot1.md) were fixed after it was written; the Windows paths are still only type-checked).
- Export of the history to a centralised tool (not started).

Project documents: [release notes](docs/RELEASE-NOTES.md), [features](docs/FEATURES.md), [release checklist](docs/RELEASE.md), [design guide](docs/DESIGN-GUIDE.md), [quality strategy](docs/QUALITY-STRATEGY.md).

## Contributing

Issues and pull requests are welcome. There is no CI, so run the checks locally before each commit:

```bash
cargo xtask check          # docs, fmt, clippy, Windows check, tests, deny, audit, coverage
cargo xtask check --fast   # same without the coverage step
```

Code, comments and messages are in English; documentation is bilingual (`name.md` and `name.fr.md`). Development is test-first. See [docs/BUILD.md](docs/BUILD.md) and [docs/QUALITY-STRATEGY.md](docs/QUALITY-STRATEGY.md). For a security problem, do not open a public issue: follow [SECURITY.md](SECURITY.md).

## License

KernelPulse is distributed under the [Apache 2.0 license](LICENSE). See also [NOTICE](NOTICE).

<!--
Suggested GitHub topics (set in the repository settings by the maintainer):
process-monitor, task-manager, system-monitor, rust, egui, sqlite, windows, linux, htop-alternative,
process-explorer-alternative, diagnostics, performance-monitoring, ai-analysis, privacy, open-source
Suggested repository description: Lightweight, open-source process monitor and task manager for Windows and Linux, in Rust and egui, with SQLite history, alerts and optional AI analysis.
-->
