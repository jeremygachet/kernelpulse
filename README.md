English | [Français](README.fr.md)

# KernelPulse

## KernelPulse is not an antivirus

**KernelPulse is not an antivirus. It watches your computer's activity and helps you understand it, but it does not detect, block or remove malware. Keep your antivirus turned on.**

It is a **diagnostic tool**: it does not replace the protection installed on your machine.

- A **valid publisher signature** (“Verified” badge) does not guarantee that a program is safe.
- The AI report **can be wrong**: never disable a protection based only on this analysis.
- Faced with a suspicious program, **scan it with your antivirus** rather than relying on KernelPulse.

A **graphical**, **cross-platform** (Ubuntu / Windows) and **lightweight** process monitor written in Rust,
inspired by htop, with a persistent history, detection of problematic processes and optional AI analysis.
It is made for the advanced user of a workstation: readable, explained, and as light as possible on the machine.

> Status: pre-release. No version is published yet; Windows is built and checked, and its resource
> budgets must be measured on a real machine before any release (see [docs/RELEASE.md](docs/RELEASE.md)).

> Comparative analysis of existing tools (htop, btop, bottom, glances, atop, below,
> Process Explorer, System Informer…) and roadmap: [docs/ANALYSIS.md](docs/ANALYSIS.md).

## Two programs

| Program | Role |
|---|---|
| `kernelpulse-collector` | Small **windowless** background collector, the only writer of the history. It samples slowly (every 5 s by default), detects problems, records the history and sends desktop notifications. It can start with your session (autostart). |
| `kernelpulse` | The **graphical interface**. It connects to the collector over local IPC and shows what it samples. Without a collector it still works on its own for the display, **without recording any history**, and a banner says so. |

The collector is started with the user's session, not as a system service.

## Features

| Area | What is available |
|---|---|
| **Simple and Advanced modes** | **Simple**: a timeline, one row per application with a plain-language card (what it is, its publisher, its impact) and a feed of alerts. **Advanced**: the full htop-style view below. Chosen at first launch, switchable in one click |
| **htop view** (Advanced) | Per-core CPU gauges, memory, swap, load, uptime; sortable table (PID, user, nice, state, CPU, memory, threads, disk I/O, duration, command); incremental filter; tree view; global CPU / memory graph |
| **Timeline** | Interactive curves for CPU, memory, disk and network over the same period; select an instant or zoom on a range; the tooltip names the application behind a peak; idle periods are hatched (Windows) |
| **Friendly identification** | Known system programs and installed applications are named in plain language, with their publisher and a badge (Verified, Packaged, Unsigned, Unknown). A well-known system name running from the wrong place or signed by the wrong publisher is flagged |
| **Actions** | End, kill, interrupt, reload (SIGHUP), suspend / resume; priority change (`nice` on Linux, priority class on Windows); a whole process tree or all instances of a program; systematic confirmation, with a typed name for protected programs; the target is checked again so a reused PID is never hit |
| **Process details** | Full identity, CPU / memory / disk graphs over the sliding window, active anomalies |
| **Problems** | Real-time detection: sustained CPU, excessive memory, **memory leak** (linear regression), zombie, I/O blocking (state D), I/O storm, **crash loop**, child explosion (fork bomb), **impersonation** of a system name, and a **new application** seen for the first time on this machine (the alert suggests scanning it with your antivirus). Adjustable thresholds |
| **Notifications** | Desktop notifications for critical problems and for collector warnings, at most one per program every 15 minutes, never containing a command line; can be turned off |
| **History** | Local SQLite database: system curves, biggest consumers, curve for a program, start / stop log, past anomalies. **Retention** by data type with presets (Light, Standard, Long term) or custom durations, progressive aggregation (raw, per-minute, per-hour) and a size ceiling |
| **Diagnostic tab** | Hardware inventory (processors, memory), activity (CPU, memory, disks, network), which metrics this system can provide, health of the collector and of the history database, state of the AI provider, and a copyable report |
| **AI analysis** | Context file (identity, command **with secrets masked**, tree, history, anomalies) shown before sending, then a diagnosis: identification, diagnosis, risks, recommended actions. Three providers: Claude API, Gemini API, Claude Code CLI |
| **Interface** | English and French, switched in one click and applied immediately (default: the language of the system); dark, light or system theme; adjustable text size |

Shortcuts: `F3` / `Ctrl+F` search · `F5` tree · `F6` reverse sort · `Delete` end · `F9` kill ·
right-click a row for the action menu.

## Installation

KernelPulse is built from source. Prerequisites: Rust (the version is pinned by `rust-toolchain.toml`,
installed automatically by rustup).

**Ubuntu**: windowing and keyring dependencies:

```bash
sudo apt install build-essential pkg-config libxkbcommon-dev libgtk-3-dev libdbus-1-dev
```

**Windows**: Visual Studio Build Tools (“Desktop development with C++” workload).

Build both programs, then run the interface:

```bash
cargo build --release -p kernelpulse -p kernelpulse-collector
./target/release/kernelpulse
```

To record the history, run the collector too, from its final location (never from a temporary or
downloads folder), and optionally start it with your session:

```bash
./target/release/kernelpulse-collector                      # run it now
./target/release/kernelpulse-collector --install-autostart  # start it with your session
./target/release/kernelpulse-collector --autostart-status
./target/release/kernelpulse-collector --uninstall-autostart
```

The autostart refuses unsafe locations and records the SHA-256 of the executable: a later change is
reported in the Diagnostic tab and by a notification. Details, Windows commands and recovery:
[docs/BUILD.md](docs/BUILD.md). For a quick start during development, `cargo run --release -p kernelpulse` runs the interface alone.

## AI analysis

The analysis is optional and never automatic. In *Settings*, choose a provider:

| Provider | What it needs |
|---|---|
| **Claude API** (Anthropic) | An API key; model `claude-opus-5-5` by default, changeable |
| **Gemini API** (Google) | An API key; model `gemini-2.5-pro` by default, changeable |
| **Claude Code CLI** | The `claude` command installed locally (no key in KernelPulse). It runs with every tool disabled, from an empty folder, with the file on its standard input |

API keys are stored in the **operating system keyring** (Secret Service on Linux, Credential Manager on Windows),
never in a file, the database or a log. The environment variables `ANTHROPIC_API_KEY` and
`GEMINI_API_KEY` are only a read-only fallback when no key is stored. A *Test connection* button checks the provider.

Nothing is sent automatically: you prepare the file, review it, then click “Send”.
The AI can be wrong: never disable a protection (antivirus, firewall, updates) based only on its analysis.
Sensitive values in the command line (`--password`, `TOKEN=`, credentials in URLs,
long tokens, `-H "Authorization: ..."`, `-u user:password`, `-p<password>`) and user names in
paths are masked on a best-effort basis (a secret in an unusual form can slip through, so read the
file before sending), before any send and before any write to the database;
environment variables are never transmitted. Process names, paths and arguments are treated as untrusted
data: they are fenced and escaped in the file, never obeyed, and no action button is ever built from an AI report.
The server-side automatic fallback (`fallbacks`) is enabled if the main model declines a request.

## Local data

| | Linux | Windows |
|---|---|---|
| Settings | `~/.config/kernelpulse/settings.json` | `%APPDATA%\kernelpulse\kernelpulse\config\settings.json` |
| History | `~/.local/share/kernelpulse/history.sqlite3` | `%APPDATA%\kernelpulse\kernelpulse\data\history.sqlite3` |

## Architecture

```
crates/
├── kernelpulse-core/       no GUI, no async runtime: the only crate allowed to contain `unsafe`
│   └── src/
│       ├── model.rs        shared types (ProcInfo, SystemStats, Snapshot…)
│       ├── config.rs       settings, thresholds, shared settings types (JSON)
│       ├── sampler.rs      system sampling (sysinfo) with an injectable clock
│       ├── history/        in-memory circular buffer, SQLite persistence (WAL), queries
│       ├── analyzer.rs     detection rules (pure functions, tested)
│       ├── actions.rs      signals and priority
│       ├── redact.rs       secret masking (before any AI call and any database write)
│       ├── ipc/            messages between the collector and the interface
│       ├── retention.rs    retention policy; diag/, identity/: diagnostic, program identification
│       └── platform/       all system calls (libc / Win32), the only `unsafe` code
├── kernelpulse-ai/         AI providers (Claude, Gemini, Claude Code CLI), dossier, key storage
├── kernelpulse-collector/  windowless background collector (binary `kernelpulse-collector`)
└── kernelpulse/            egui interface (library + binary `kernelpulse`)
xtask/                      local tooling: `cargo xtask check`, `bench`…
```

The collector is the only writer of the history database. The interface reads it through its own
read-only SQLite connection (WAL mode) and talks to the collector over local IPC (a Unix socket on Linux,
a named pipe restricted to your user on Windows); it checks that the program behind the socket is the real collector.
See [docs/security/2026-lot1.md](docs/security/2026-lot1.md) for the security review and [SECURITY.md](SECURITY.md) to report a vulnerability.

## Development

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
```

There is no CI: every build and check runs locally. Run `cargo xtask check` before
each commit; see [docs/BUILD.md](docs/BUILD.md) for the prerequisites (Ubuntu and Windows),
the release build, the benchmarks and the reference screenshots.

## License

KernelPulse is distributed under the [Apache 2.0 license](LICENSE). See also [NOTICE](NOTICE).
