[Français](BUILD.fr.md) · English

# Local build guide

KernelPulse has **no CI**: nothing runs on GitHub Actions. Every build, test and
quality check is run on your own machine, on Linux and on Windows.

## Ubuntu

### System packages

```bash
sudo apt update
sudo apt install build-essential pkg-config libxkbcommon-dev libgtk-3-dev libdbus-1-dev \
                 mesa-vulkan-drivers xvfb mingw-w64
```

| Package | Why |
|---|---|
| `build-essential pkg-config` | C toolchain and library discovery |
| `libxkbcommon-dev libgtk-3-dev` | Windowing dependencies of the interface |
| `libdbus-1-dev` | Keyring (trousseau) access |
| `mesa-vulkan-drivers` | Provides **lavapipe**, a software Vulkan renderer: required by the egui_kittest screenshot tests on a machine without GPU |
| `xvfb` | Virtual display: benchmarks and GUI tests without a screen |
| `mingw-w64` | Windows cross-compiler: `cargo xtask check` checks the Windows build too, and the embedded SQLite is compiled as C |

### Rust tooling

```bash
rustup target add x86_64-pc-windows-gnu
cargo install cargo-deny cargo-audit cargo-llvm-cov
```

The Rust version is pinned by `rust-toolchain.toml` and installed automatically by rustup.

### Windows

Install **Visual Studio Build Tools** with the “Desktop development with C++” workload,
then [rustup](https://rustup.rs). The Rust version is still pinned by `rust-toolchain.toml`.

## Commands

Run everything from the repository root.

```bash
# Quality gate: docs, fmt, clippy, Windows check, tests, deny, audit, coverage
cargo xtask check
cargo xtask check --fast      # quicker subset, for the inner loop
cargo xtask check --offline   # no network access (no advisory database refresh)

# Release binaries of the interface and of the collector
cargo build --release -p kernelpulse -p kernelpulse-collector

# Resource benchmark of the collector and the interface (use xvfb on Linux without a screen)
cargo xtask bench
```

On Linux without a screen, prefix GUI tests and benchmarks with `xvfb-run`:

```bash
xvfb-run -a cargo xtask bench
```

## Autostart

The collector can be started with the session. The installation is safe by design: it refuses
to install from a temporary, downloaded or world-writable folder, and records the SHA-256 of the
executable so that a later change is reported.

- **Linux**: a desktop entry in `~/.config/autostart`.
- **Windows**: a value in the user `Run` key (quoted path).

## Data locations

| | Linux | Windows |
|---|---|---|
| Settings | `~/.config/kernelpulse/settings.json` | `%APPDATA%\kernelpulse\kernelpulse\config\settings.json` |
| History | `~/.local/share/kernelpulse/history.sqlite3` | `%APPDATA%\kernelpulse\kernelpulse\data\history.sqlite3` |

**Warning**: the database migration runs a single `VACUUM` on the history database. It can take
a while on a large history and needs free disk space in the same order as the database size.
Do not interrupt it or kill the process while it runs.

## Reference screenshots per OS

Interface snapshot tests compare against images stored per operating system:

- `tests/snapshots/linux/`
- `tests/snapshots/windows/`

Rendering differs from one system to another, so a Linux reference never validates Windows
and vice versa. To record or update the references of the current OS:

```bash
UPDATE_SNAPSHOTS=1 cargo test -p kernelpulse
```

Only update the references of the OS you are on, and review the changed images before committing them.

## Manual test checklist (Windows)

Some behaviour depends on the real operating system and cannot be proven on Linux.
Before any Windows release, check on a real Windows machine (validation T26):

- [ ] `cargo build --release -p kernelpulse -p kernelpulse-collector` succeeds on Windows.
- [ ] Autostart: the entry is written to the user `Run` key with a quoted path, and the collector starts at logon.
- [ ] Autostart refuses to install from a temporary, downloads or world-writable folder.
- [ ] Digital signature check (WinVerifyTrust) gives the expected “Verified” result on signed and unsigned binaries.
- [ ] The collector ↔ interface pipe is reserved to the current user (ACL) and refuses a fake collector.
- [ ] Keyring (trousseau) stores the AI key and the key is never shown in the interface.
- [ ] Job Object: a child process spawned by the AI CLI is killed on timeout.
- [ ] Desktop notifications appear for a detected problem.
- [ ] Rendering is correct with the chosen backend (glow vs wgpu) and screenshots match the Windows references.
- [ ] Resource budgets (CPU, RSS, disk writes) are met on Windows: this gates publication.
- [ ] A real AI analysis works end to end, and the file is shown and masked before sending.
- [ ] Antivirus stays enabled: KernelPulse does not disable or modify any protection.
