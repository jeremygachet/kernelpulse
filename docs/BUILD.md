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

## Windows

Install **Visual Studio Build Tools** with the “Desktop development with C++” workload,
then [rustup](https://rustup.rs). The Rust version is still pinned by `rust-toolchain.toml`.

On **Windows ARM64** (Snapdragon PCs), the cryptography library (`aws-lc-sys`) also needs `clang`: add the
component “C++ Clang Compiler for Windows” to the Build Tools, or install [LLVM](https://llvm.org),
then build from a PowerShell where `clang-cl` is found:

```powershell
$env:PATH = "C:\Program Files\LLVM\bin;$env:PATH"
$env:CC_aarch64_pc_windows_msvc = 'clang-cl'
$env:CXX_aarch64_pc_windows_msvc = 'clang-cl'
cargo build --release -p kernelpulse -p kernelpulse-collector
```

## Commands

Run everything from the repository root.

```bash
# Quality gate: docs, fmt, clippy, Windows check, tests, deny, audit, coverage
cargo xtask check
cargo xtask check --fast      # same checks without the coverage step, for the inner loop
cargo xtask check --offline   # no network access: skips `cargo audit` and the `cargo deny` advisories
                              # check entirely (licenses, bans and sources still run)

# Release binaries of the interface and of the collector
cargo build --release -p kernelpulse -p kernelpulse-collector

# Resource benchmark: one target at a time, sampled for --secs seconds (default 60).
# It builds the release binary, writes target/bench/<target>-<date>.json and exits non-zero
# when a budget is exceeded (--no-gate only reports). --binary <path> benchmarks another binary.
# The benchmark uses a throw-away configuration folder (the guided tour is marked as done there):
# your real settings are never read or changed. The collector needs --secs 1800 (at least three
# writes to disk at the default preset, one every 5 minutes), otherwise the write rate per day is
# extrapolated from too few writes.
cargo xtask bench --target collector --secs 1800
cargo xtask bench --target gui --secs 600
```

On Linux without a screen, prefix GUI tests and benchmarks with `xvfb-run`:

```bash
xvfb-run -a cargo xtask bench --target gui --secs 600
```

## Install and uninstall

There is no package yet (MSI, `.deb`). Scripts install the two release programs for the current user,
without administrator rights, and remove them cleanly. Build first (`cargo build --release ...` above).

```powershell
# Windows (Windows PowerShell 5.1 or later), from the repository root
powershell -ExecutionPolicy Bypass -File scripts\windows\install.ps1              # add -Autostart to start the collector with the session
powershell -ExecutionPolicy Bypass -File scripts\windows\uninstall.ps1            # asks about the data
powershell -ExecutionPolicy Bypass -File scripts\windows\uninstall.ps1 -PurgeData # also deletes the data, without asking
```

```bash
# Linux, from the repository root
sh scripts/linux/install.sh                  # add --autostart to start the collector with the session
sh scripts/linux/uninstall.sh                # asks about the data
sh scripts/linux/uninstall.sh --purge-data   # also deletes the data, without asking
```

| | Windows | Linux |
|---|---|---|
| Programs | `%LOCALAPPDATA%\Programs\KernelPulse` | `~/.local/bin` |
| Menu | Start menu shortcut “KernelPulse” | `~/.local/share/applications/kernelpulse.desktop` |
| Uninstall from | Settings > Apps > Installed apps, or the script | `sh ~/.local/lib/kernelpulse/uninstall.sh` |

- **Installing** copies the programs and checks each copy (SHA-256 on Windows, byte by byte on Linux).
  Install again to update: the programs running from that folder are stopped, and the collector is started
  again if it was running.
- **An installation is complete or it changes nothing.** The new files are copied and checked beside the old
  ones before anything is stopped. If a later step fails, the previous version is put back, its collector is
  started again, and the last lines say which version is in place. After a power cut, install again.
- **An update never switches the automatic start on or off** (unless you pass `-Autostart` or `--autostart`): it
  only records the new hash (`kernelpulse-collector --refresh-autostart`). Disabled in Task Manager, it stays so.
- On Windows, a KernelPulse started as administrator cannot be checked: the scripts stop before changing
  anything and ask you to close it.
- **Uninstalling** stops only the programs started from that folder, removes the automatic start, then
  the files that the installation copied, the shortcut and the Windows entry. Any other file is left.
- **The history, the settings and the API keys are kept by default.** Deleting them cannot be undone.
- If the collector reports a failure, the programs stay in place so that you can try again.
- A path that goes through a junction or a symbolic link is refused, and so is, on Windows, a folder not named
  `KernelPulse`.

### By hand

The order matters: once the programs are deleted, nothing can remove the automatic start for you.

1. Close the KernelPulse window and stop the collector (Task Manager on Windows, `pkill -x kernelpulse-col`
   on Linux, which shortens the name to 15 characters).
2. Run `kernelpulse-collector --uninstall`. Add `--purge-data` to also delete the history, the settings and
   the API keys. It prints one line per step (`removed`, `kept`, `nothing to remove` or `FAILED`) and exits with
   code 1 if a step failed. On Windows add `2>&1 | more` to see the output.
3. Delete the program files and the shortcut.

`--purge-data` needs the `kernelpulse` program next to the collector: it is the one that has access to the
keyring (`kernelpulse --delete-api-keys`). It refuses to delete while a collector is running, and refuses
folders moved by `KERNELPULSE_DATA_DIR` or `KERNELPULSE_CONFIG_DIR`.

When the automatic start belongs to another copy of KernelPulse that still exists, `--uninstall` keeps it, and
`--purge-data` is refused: that copy uses the same data.

## Autostart

The collector can be started with the session. The installation is safe by design: it refuses
to install from a temporary or downloaded folder (and, on Linux, from a world-writable one), and
records the SHA-256 of the executable so that a later change is reported. On Windows the check
of the folder's access rights is not done yet: install the collector from a folder that only you
and the administrators can write to.

- **Linux**: a desktop entry `~/.config/autostart/kernelpulse-collector.desktop` (quoted `Exec=`).
- **Windows**: a `kernelpulse-collector` value in the user `Run` key (quoted path).
- Both: the path and the SHA-256 of the registered binary are recorded in the configuration folder.

### Commands

Each flag does one action and exits. It registers **the executable you run**, so run it from its
final location (never from a temporary or downloads folder).

```bash
# Linux
./kernelpulse-collector --install-autostart     # prints "autostart installed"
./kernelpulse-collector --autostart-status      # "autostart: installed (Ok)" or "autostart: not installed (NotInstalled)"
./kernelpulse-collector --uninstall-autostart   # removes the entry and the record: "autostart removed"
```

```powershell
# Windows (PowerShell)
.\kernelpulse-collector.exe --install-autostart   2>&1 | more
.\kernelpulse-collector.exe --autostart-status    2>&1 | more
.\kernelpulse-collector.exe --uninstall-autostart 2>&1 | more
Get-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Run | Select-Object kernelpulse-collector
```

The Windows collector is built without a console: its messages only reach you when the output is
piped or redirected (hence `2>&1 | more`). The last command shows the registered `Run` value.
Installing again overwrites the entry and re-records the hash.

A refused installation exits with code 1 and prints `error: unsafe location for autostart: ...`;
nothing is written. Move the executable to a normal folder (for example `~/.local/bin` or
`C:\Program Files\KernelPulse`) and run `--install-autostart` again.

### Recovery

Once at each start, the collector recomputes the SHA-256 of the registered binary and compares it to
the record. A problem is never fixed silently: it is shown as a warning in the interface (Diagnostic tab)
and as a notification.

- **Program changed** (`autostart_hash_changed`, “The automatic start program changed since it was
  installed”): the binary differs from the one you registered, for example after an update, or after
  a replacement you did not make. If you made the change, run `--install-autostart` from the new
  binary to record its hash. If not, treat the machine as suspect: run `--uninstall-autostart`,
  restore a binary you trust, then install again.
- **Program missing** (`autostart_exe_missing`, “The automatic start program is missing”): the registered
  file was moved or deleted. Run `--uninstall-autostart`, then `--install-autostart` from the binary's
  new location. `--autostart-status` shows the state in parentheses (`Ok`, `NotInstalled`, `ExeMissing`
  or `HashChanged { .. }`).

## Data locations

| | Linux | Windows |
|---|---|---|
| Settings | `~/.config/kernelpulse/settings.json` | `%APPDATA%\kernelpulse\kernelpulse\config\settings.json` |
| History | `~/.local/share/kernelpulse/history.sqlite3` | `%APPDATA%\kernelpulse\kernelpulse\data\history.sqlite3` |

**Warning**: the database migration runs a single `VACUUM` on the history database. It can take
a while on a large history. It writes a full copy, so it needs free disk space of at least twice the
size of the database plus its WAL file; with less, the conversion is postponed to the next opening
and a warning is logged. Do not interrupt it or kill the process while it runs.

## Reference screenshots per OS

Interface snapshot tests compare against images stored per operating system:

- `tests/snapshots/linux/`
- `tests/snapshots/windows/`

Rendering differs from one system to another, so a Linux reference never validates Windows
and vice versa. To record or update the references of the current OS:

```bash
UPDATE_SNAPSHOTS=true cargo test -p kernelpulse --test ui_snapshots
```

Only update the references of the OS you are on, and review the changed images before committing them.

## Manual test checklist (Windows)

Some behaviour depends on the real operating system and cannot be proven on Linux (cross-compilation
only proves that the code builds). Before any Windows release, check on a real Windows machine
(validation T26), from PowerShell at the repository root.

**Release gate**: the Windows measurements are recorded in `docs/perf/2026-lot1-windows.md` and
`docs/perf/2026-lot1-windows.fr.md`. Without the Windows budgets met, **no version is published**.

### Build and measurements

- [ ] `cargo xtask check` is green on Windows.
- [ ] Checkout made with `core.autocrlf=true`: `.gitattributes` forces LF; `cargo xtask install-hooks` installs `scripts/pre-push` and `sh .git/hooks/pre-push` runs without a line-ending (`\r`) error; `cargo test --workspace` is green on that checkout.
- [ ] `cargo build --release -p kernelpulse -p kernelpulse-collector` succeeds.
- [ ] `cargo xtask bench --target collector --secs 1800` meets the collector budgets: CPU < 0.5 %, RSS < 25 MB, writes < 520 MB per day (WAL included). The 30 minutes cover at least three writes to disk at the default preset (one every 5 minutes): with `--secs 600` the extrapolation to a day is a matter of chance.
- [ ] `cargo xtask bench --target gui --secs 600` meets the interface budgets: CPU < 2 %, RSS < 80 MB.
- [ ] Results written to `docs/perf/2026-lot1-windows.md` and `docs/perf/2026-lot1-windows.fr.md` (compare with `docs/perf/2026-lot1-baseline.md`).
- [ ] Windows reference screenshots recorded: `UPDATE_SNAPSHOTS=true cargo test -p kernelpulse --test ui_snapshots` writes `tests/snapshots/windows/`; review the images, then remove the `cfg_attr(windows, ignore = ...)` attributes in `crates/kernelpulse/tests/ui_snapshots.rs` and run the tests again without `UPDATE_SNAPSHOTS`.
- [ ] Rendering is correct with the chosen backend (glow vs wgpu).

### Autostart (R5)

- [ ] `--install-autostart` writes the `Run` value with a quoted path; after signing out and back in, the collector is running.
- [ ] `--install-autostart` is refused from `%TEMP%` and from the Downloads folder (`Téléchargements` on a French profile); nothing is written.
- [ ] After replacing the registered binary, the next start flags the change (`autostart_hash_changed`) in the Diagnostic tab and in a notification; `--install-autostart` from the new binary clears it.
- [ ] `--uninstall-autostart` removes the `Run` value.
- [ ] **CR19**: disable the `kernelpulse-collector` entry in Task Manager (Startup apps), then run `--uninstall-autostart`: the `Run` value is removed anyway and `--autostart-status` reports “not installed”.
- [ ] **CR21**: from a PowerShell console, `--autostart-status` and `--install-autostart` print their message in that console, without piping the output (`2>&1 | more`); with no console (double-click, or autostart at sign-in) no window appears.

### Installation (E11)

The scripts have automated tests (`cargo test -p kernelpulse-collector --test setup_scripts`), with fake
programs. Check with the real ones:

- [ ] `install.ps1 -Autostart`: the shortcut opens the window, “Installed apps” lists KernelPulse with its version, and the collector runs after signing out and back in.
- [ ] `install.ps1` again while both programs run: they are stopped, the collector runs again, no `autostart_hash_changed` warning appears and the last minutes of history are there.
- [ ] Disable `kernelpulse-collector` in Task Manager (Startup apps), then `install.ps1`: the entry is still disabled, and `--autostart-status` shows no changed hash.
- [ ] Uninstall from “Installed apps”, answer no: the programs, the shortcut, the entry and the `Run` value are gone; `%APPDATA%\kernelpulse` and the API keys (Credential Manager) are still there.
- [ ] Install, then `uninstall.ps1 -PurgeData`, on a test account: `%APPDATA%\kernelpulse` and the API keys are gone too.

### Identity and signatures

- [ ] Signature check (WinVerifyTrust) gives `Verified` for `notepad.exe` (catalog-signed) and `svchost.exe`, and not for an unsigned binary.
- [ ] **R2**: a copy of `svchost.exe` placed in `%TEMP%` is flagged `Impersonation`; the real `svchost.exe` is not.
- [ ] **R5**: `--install-autostart` from a folder where `Everyone` has write access (`icacls <folder> /grant Everyone:(OI)(CI)M`). The Windows check of the folder's access rights does not exist yet, so the installation is expected to succeed: record it (and `icacls <folder> /reset` afterwards). From `%TEMP%` and from `Downloads` the installation must be refused.

### Collector link and storage

- [ ] Pipe ACL: another Windows user cannot connect to the collector pipe.
- [ ] **CR50 / CR58**: the pipe and the database file are granted to the user SID, not to the “owner rights”. Start the collector from a non-elevated PowerShell and the interface from an elevated one, then the reverse: the interface connects each time. `icacls` on the database shows the user's SID, not `CREATOR OWNER` or `Administrators`.
- [ ] **R6**: a fake server created on the pipe is refused by the interface (server process id from `GetNamedPipeServerProcessId` and executable path checked).
- [ ] **R4**: `icacls "%APPDATA%\kernelpulse\kernelpulse\data\history.sqlite3"` lists the owner only.
- [ ] **T23-03**: `icacls "%APPDATA%\kernelpulse\kernelpulse\data"` lists the owner only, also when the folder existed before (created by an older version) and was open to other users. A folder chosen with `KERNELPULSE_DATA_DIR` that other users can write to is not tightened and is not reported yet on Windows (the check reads Unix permissions only): check it by hand.

### Actions and interface

- [ ] Priority change: in the details panel of a process, set the priority slider (a Unix `nice` value from -20 to 19) and click Apply. The message “Priority of <pid> set to <value>” appears and the priority class shown in Task Manager changes (<= -15 High, -14 to -1 Above normal, 0 Normal, 1 to 14 Below normal, above that Idle).
- [ ] **R7**: closing `lsass.exe` asks to type the process name; cancel, do not confirm.
- [ ] Desktop notifications appear for a detected problem. **CR20** (known, skipped): the toast sender label shows “Windows PowerShell” instead of KernelPulse because no application identifier (AUMID) is registered; record what you see, it is not a blocker.
- [ ] Timeline: the CPU, memory and disk panels are drawn; the Network panel says “No data recorded” and no inactivity band is drawn (neither is recorded yet).
- [ ] Full diagnostic: the Diagnostic tab (Advanced mode) shows the system state and the collector warnings, says when it was read, and **Read again** and **Copy the diagnostic report** work. The temperatures say that Windows gives them to administrators only.
- [ ] Settings: moving a slider or leaving a field applies and saves at once (no Save button); making the settings file read-only shows “Your changes are not saved yet.” with **Retry**; shortening a retention duration asks for a confirmation.
- [ ] Displayed period: the period list is shared by the simple mode, the Processes tab and the History tab; a period longer than the retention is greyed with its reason; the overview strip moves and resizes the window with the mouse and the keyboard; the labels follow the Windows time zone.

### Collector start, GPU and access (lot 2)

- [ ] **E2, start button**: with no collector running, the banner shows the time of the last record and **Start the collector**; the click starts the collector, the banner goes away, and the collector keeps running after the window is closed.
- [ ] **E2, failure**: rename `kernelpulse-collector.exe` beside the interface and click the button: the banner says that it was not found in the folder, and what to do next.
- [ ] **E2, stop trace**: stop the collector with Ctrl+C in a console, by signing out, and by killing it in Task Manager. `collector.log` (in the data folder) gives the reason for the first two and, after the kill, the next start logs that the previous collector did not stop cleanly, with the time of its last record.
- [ ] **E6, GPU**: on a machine with a GPU, run a video or a game: the GPU column of the Processes tab shows the program, the header gauge moves and the GPU curve of the details panel follows. On a machine with no GPU counters the cells show a dash, not 0. “Microsoft Basic Render Driver” and an NPU are not counted.
- [ ] **E7, access**: use the camera (Windows Camera) and the microphone (Voice Recorder): the simple list shows the icon (and the dot while in use) on that application; the Diagnostic tab reports these measures as **Limited**, with the reason about built-in Windows or Store apps. The Connections tile of an application with open connections is not 0, and the network rate says “Not measured”.

### Guided tour and session end

- [ ] The guided tour is readable on a high-density display (150 % and 200 % scaling): the card is not clipped, its text wraps, the outline follows the element.
- [ ] With a screen reader (Narrator or NVDA): the card is announced with its step ("Guided tour, step N of M, <title>"), its three buttons are named, and the keyboard (arrows, Enter, Escape) moves through the tour.
- [ ] **Session end (W4)**: with the collector running and measurements waiting in memory, sign out or restart Windows. After signing back in, the last measurements before the session end are in the history (nothing older than one write delay is missing).
- [ ] The tour card is not hidden by the taskbar, whatever its position (bottom, top, side) and in auto-hide mode.

### AI and secrets

- [ ] Keyring round trip: `cargo test -p kernelpulse-ai -- --ignored` (the `#[ignore]` test of `crates/kernelpulse-ai/tests/keys.rs`) passes on the Windows Credential Manager, and the key is never shown in the interface.
- [ ] **CR25**: with the Claude Code CLI installed as `claude.cmd` in a folder whose path contains spaces (for example `C:\Users\John Doe\AppData\Roaming\npm`), an AI analysis through the Claude Code CLI provider runs and returns a report.
- [ ] Job Object: a child process spawned by the Claude Code CLI is killed with its whole tree on timeout.
- [ ] Recheck `claude --help`: the options used by `crates/kernelpulse-ai/src/claude_cli.rs` still exist and behave as recorded by the T09 spike.
- [ ] Real AI analysis end to end with each of the three providers: Claude API, Gemini API and Claude Code CLI. The file is shown and masked before sending.

### Both PCs

- [ ] Linux: the same real AI analysis with the three providers, and the Secret Service keyring round trip (`cargo test -p kernelpulse-ai -- --ignored`).
- [ ] Antivirus stays enabled: KernelPulse does not disable or modify any protection.
