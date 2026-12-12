# Lot 1 final measurements, Linux

Measurement only: no budget, gate or code was changed to obtain these numbers. Verdict: **the lot 1 budgets are NOT met on Linux** (collector CPU, RSS and writes; interface CPU and RSS).

## Machine and conditions

- Intel Core i7-8665U (4 cores / 8 threads), 31 GB RAM, Ubuntu, kernel 7.0.0-48, GNOME on Wayland. Rust 1.97.1, release profile. Base commit `4fc3cf2` (branch `lot1`).
- Load average (1 min) read before each run: collector 2.50 at 10:43 (0.82 at 10:47, while the collector was still starting its 600 s window; the 15 min average was still 8 from an earlier build); interface 3.12 at 11:02 (right after a compile; 0.36 at the end). Other KernelPulse processes from parallel tasks (`kernelpulse` and `kernelpulse-collector` binaries under another scratch directory) were present on the machine during the collector run and the first part of the interface run, so the figures include some background noise (mostly idle).
- Interface run: a real display (GNOME/Wayland, window visible on screen), not `xvfb-run`. Forcing X11 (`WAYLAND_DISPLAY` unset) fails at start-up: `libxkbcommon-x11.so could not be loaded` (library not installed; nothing was installed).
- The collector used the real per-user data directory (existing history database, WAL mode).

## Commands

    export TMPDIR=$HOME/.cache/kp-tmp
    cargo xtask bench --target collector --secs 600
    cargo xtask bench --target gui --secs 600
    # RSS after the first notification (startup warning "data_dir_exposed", group-writable data folder):
    mkdir -p "$D"; chmod 775 "$D"; KERNELPULSE_DATA_DIR="$D" target/release/kernelpulse-collector   # RSS read from /proc/<pid>/status every 5 s for 150 s

`cargo xtask bench` has no `--help` (it rejects it); its options are `--target`, `--binary`, `--secs`, `--interval-ms`, `--no-gate`. It samples every 1000 ms.

## Results

| Target | Metric | Measured | Budget | Verdict |
|---|---|---|---|---|
| Collector (600 s, 600 samples) | CPU, mean | 2.05 % of one core | < 0.5 % | **FAIL** |
| | CPU, p95 | 7.42 % | (not budgeted) | n/a |
| | RSS, peak | 43.7 MB | < 25 MB | **FAIL** |
| | Writes with WAL | 697.8 MB/day (extrapolated from 10 min) | < 50 MB/day | **FAIL** |
| | RSS after first notification | about 10.6 MB (10 s), 11.6 MB after 150 s | < 25 MB | PASS (this scenario only) |
| Interface visible (600 s, 600 samples) | CPU, mean | 5.98 % | < 2 % | **FAIL** |
| | CPU, p95 | 8.38 % | (not budgeted) | n/a |
| | RSS, peak | 102.8 MB | < 80 MB | **FAIL** |
| | RSS, steady | mean 97.0 MB, 90.9 MB at start, still rising to 102.8 MB at the end | < 80 MB | **FAIL** |
| Interface minimised | CPU | **NOT MEASURED** | about 0 % | not assessed |

Notes:

- Collector steady RSS: two separate 120-150 s runs stayed at 9-12 MB, yet the 600 s bench reported a 43.7 MB peak. The bench keeps only the peak, so the moment and cause of the jump are unknown (a periodic task later than 150 s is the likely reason). The first-notification figure is therefore a lower bound for a long-lived collector.
- Notification: a `Notify` call on the session bus was observed (dbus-monitor), so a notification really was sent.
- Collector writes: the figure counts bytes written by the process after the first sample, WAL included, extrapolated to 24 h. Writes of one 10 min window may not be representative of a full day (retention and roll-up jobs), but the margin (14x) is large.
- The interface bench process tree contained only the interface (no collector child): 7.7 MB/day of writes.
- Interface minimised could not be measured: no window tool (`xdotool`, `wmctrl`) is installed, the window is native Wayland (cannot be minimised from outside) and the X11 path is unavailable. To do on a machine with a scriptable window manager.

## Comparison with the T03 baseline

`docs/perf/2026-lot1-baseline.md` has no prototype numbers (the prototype could not start under xvfb). The specification's unverified figure for the prototype was about 7 % CPU and about 125 MB. Lot 1 interface: 6.0 % CPU (similar) and 97-103 MB (about 20 % lower), so it is an improvement over the claim but still 3x the CPU budget and 1.3x the RSS budget. The collector has no baseline.

## Conclusion

Neither budget family is met on Linux. These results block the "Windows publication gate" only insofar as T26 must also measure Windows; the Linux numbers show that work on collector CPU, collector writes (WAL) and interface CPU/RSS is needed before any release.
