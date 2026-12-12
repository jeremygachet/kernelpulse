# Lot 1 final measurements, Linux

Measurement only: no budget, gate or code was changed to obtain these numbers. Verdict: **the budgets are NOT met on Linux** for collector CPU and writes, and for interface CPU and RSS; collector RSS passes.

Note: a first series of runs was discarded because leftover KernelPulse processes from another test were running on the machine (it had shown 2.05 % CPU, 43.7 MB RSS, 697.8 MB/day for the collector and 5.98 % CPU, 102.8 MB for the interface). The numbers below are the clean re-run.

## Machine and conditions

- Intel Core i7-8665U (4 cores / 8 threads), 31 GB RAM, Ubuntu, kernel 7.0.0-48, GNOME on Wayland. Rust 1.97.1, release profile. Base commit `4fc3cf2` (branch `lot1`).
- Before each run: no other KernelPulse process (`pgrep -fa kernelpulse` empty) and load average (1 min) below 1.5. Collector: 1.31 at 11:28 (0.27 afterwards). Interface: 0.39 at 11:39 (0.29 afterwards).
- Interface: a real display (GNOME/Wayland, window visible), not `xvfb-run`. Forcing X11 fails at start-up (`libxkbcommon-x11.so could not be loaded`, not installed; nothing was installed).
- Each run used a fresh throwaway data directory (`KERNELPULSE_DATA_DIR=$HOME/.cache/kp-bench-data`), not the user's real data. Collector starts with an empty history.

## Commands

    export TMPDIR=$HOME/.cache/kp-tmp
    rm -rf $HOME/.cache/kp-bench-data; mkdir -m 700 $HOME/.cache/kp-bench-data
    KERNELPULSE_DATA_DIR=$HOME/.cache/kp-bench-data cargo xtask bench --target collector --secs 600
    (same, fresh directory)                          cargo xtask bench --target gui --secs 600
    # RSS after the first notification (startup warning "data_dir_exposed", group-writable data folder):
    mkdir -p "$D"; chmod 775 "$D"; KERNELPULSE_DATA_DIR="$D" target/release/kernelpulse-collector   # VmRSS from /proc/<pid>/status every 5 s for 150 s

`cargo xtask bench` has no `--help` (it rejects it); options: `--target`, `--binary`, `--secs`, `--interval-ms`, `--no-gate`. It samples every 1000 ms.

## Results

| Target | Metric | Measured | Budget | Verdict |
|---|---|---|---|---|
| Collector (600 s, 600 samples) | CPU, mean | 1.85 % of one core | < 0.5 % | **FAIL** |
| | CPU, p95 | 6.44 % | (not budgeted) | n/a |
| | RSS, peak | 12.9 MB | < 25 MB | **PASS** |
| | Writes with WAL | 586.7 MB/day (extrapolated from 10 min) | < 50 MB/day | **FAIL** |
| | RSS after first notification | about 10.6 MB (10 s), 11.6 MB (150 s) | < 25 MB | **PASS** |
| Interface visible (600 s, 600 samples) | CPU, mean | 5.36 % | < 2 % | **FAIL** |
| | CPU, p95 | 8.27 % | (not budgeted) | n/a |
| | RSS, peak | 115.2 MB | < 80 MB | **FAIL** |
| | RSS, over time (10 s sampling) | 100 MB at start, 105 MB at 3 min, 110 MB at 5 min, 115 MB at 10 min: grows steadily | < 80 MB | **FAIL** |
| Interface minimised | CPU | **NOT MEASURED** | about 0 % | not assessed |

Notes:

- Collector RSS: the clean run peaks at 12.9 MB, so the 43.7 MB of the contaminated run was an artefact. The RSS time series of the collector run was not captured (the sampler failed to find the process), but the peak bounds it.
- The collector writes figure counts bytes written by the process after the first sample, WAL included, extrapolated to 24 h; 10 min may not represent a day (retention, roll-ups), but the margin (about 12x) is large. A fresh, empty database is a favourable case.
- The interface process tree contained only the interface: 7.7 MB/day of writes. Its RSS grows by about 1.5 MB per minute over the run and had not levelled off: possible leak or unbounded cache, to investigate.
- Interface minimised could not be measured: the window is native Wayland, GNOME Shell `Eval` is disabled, no `xdotool`, `wmctrl`, `ydotool` or `wtype` is installed, there is no KernelPulse start-minimised flag, and the X11 path is unavailable.

## Comparison with the T03 baseline

`docs/perf/2026-lot1-baseline.md` has no prototype numbers (the prototype could not start under xvfb). The specification's unverified figure for the prototype was about 7 % CPU and 125 MB. Lot 1 interface: 5.4 % CPU (similar) and 100-115 MB (lower), still 2.7x the CPU budget and 1.4x the RSS budget. The collector has no baseline.

## Conclusion

Budgets are not met on Linux for collector CPU and writes, and interface CPU and RSS. Work is needed on these before any release; T26 must also measure Windows.
