English | [Français](README.fr.md)

# KernelPulse

## KernelPulse is not an antivirus

**KernelPulse is not an antivirus. It watches your computer's activity and helps you understand it, but it does not detect, block or remove malware. Keep your antivirus turned on.**

It is a **diagnostic tool**: it does not replace the protection installed on your machine.

- A **valid publisher signature** (“Verified” badge) does not guarantee that a program is safe.
- The AI report **can be wrong**: never disable a protection based only on this analysis.
- Faced with a suspicious program, **scan it with your antivirus** rather than relying on KernelPulse.

A **graphical** and **cross-platform** process manager (Ubuntu / Windows) written in Rust,
inspired by htop, with persistent history, detection of problematic processes and AI analysis.

> Comparative analysis of existing tools (htop, btop, bottom, glances, atop, below,
> Process Explorer, System Informer…) and roadmap: [docs/ANALYSIS.md](docs/ANALYSIS.md).

## Features

| Area | What is available |
|---|---|
| **htop view** | Per-core CPU gauges, memory, swap, load, uptime; sortable table (PID, user, nice, state, CPU, memory, threads, disk I/O, duration, command); incremental filter; tree view; global CPU / memory graph |
| **Actions** | End, kill, interrupt, reload (SIGHUP), suspend / resume; priority change (`nice` on Linux, priority class on Windows); systematic confirmation |
| **Process details** | Full identity, CPU / memory / disk graphs over the sliding window, active anomalies |
| **Problems** | Real-time detection: sustained CPU, excessive memory, **memory leak** (linear regression), zombie, I/O blocking (state D), I/O storm, **crash loop**, child explosion (fork bomb) — adjustable thresholds |
| **History** | Local SQLite database: system curves over 1 h / 6 h / 24 h / 7 d, biggest consumers, curve for a program, start / stop log, past anomalies; configurable retention |
| **AI analysis** | Context file (identity, command **with secrets masked**, tree, history, anomalies) shown before sending, then Claude's diagnosis: identification, diagnosis, risks, recommended actions |

Shortcuts: `F3` / `Ctrl+F` search · `F5` tree · `F6` reverse sort · `Delete` end · `F9` kill ·
right-click a row for the action menu.

## Installation

Prerequisites: Rust (the version is pinned by `rust-toolchain.toml`, installed automatically by rustup).

**Ubuntu** — windowing dependencies:

```bash
sudo apt install build-essential pkg-config libxkbcommon-dev libgtk-3-dev
```

**Windows** — Visual Studio Build Tools (“Desktop development with C++” workload).

```bash
cargo run --release -p kernelpulse
```

## AI analysis

The analysis uses the Anthropic API (model `claude-opus-5-5` by default, changeable in *Settings*).

```bash
export ANTHROPIC_API_KEY=sk-ant-...   # PowerShell: $env:ANTHROPIC_API_KEY="sk-ant-..."
```

Nothing is sent automatically: you prepare the file, review it, then click “Send”.
The AI can be wrong: never disable a protection (antivirus, firewall, updates) based only on its analysis.
Sensitive values in the command line (`--password`, `TOKEN=`, credentials in URLs,
long tokens, `-H "Authorization: ..."`, `-u user:password`, `-p<password>`) and user names in
paths are masked on a best-effort basis (a secret in an unusual form can slip through, so read the
file before sending); environment variables are never transmitted. The server-side automatic fallback (`fallbacks`) is enabled if the main model
declines a request.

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
├── kernelpulse-collector/  windowless background collector
└── kernelpulse/            egui interface (library + binary)
xtask/                      local tooling: `cargo xtask check`, `bench`…
```

During lot 1 the interface still samples the system itself (`ui/live.rs`); the collector
takes over once the IPC is in place. The interface reads the history database through its own SQLite
connection (WAL mode).

## Development

```bash
cargo test
cargo clippy --all-targets
cargo fmt
```

There is no CI: every build and check runs locally. Run `cargo xtask check` before
each commit; see [docs/BUILD.md](docs/BUILD.md) for the prerequisites (Ubuntu and Windows),
the release build, the benchmarks and the reference screenshots.

## License

KernelPulse is distributed under the [Apache 2.0 license](LICENSE). See also [NOTICE](NOTICE).
