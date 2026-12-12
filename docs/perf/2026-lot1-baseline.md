# Lot 1 resource baseline

Tool: `cargo xtask bench` (samples the target process tree through sysinfo every second; CPU is in percent of one core; disk writes are the bytes written by the process, WAL included; the MB/day figure extrapolates only the writes after the first sample, so it is only meaningful over a long window of several minutes).

Budgets checked by the tool: collector < 0.5 % average CPU, < 25 MB RSS, < 50 MB/day written (Standard preset); interface visible < 2 % CPU and < 80 MB.

## Prototype (commit `ac32076`, release build)

| Measurement | Result |
|---|---|
| Interface open, 1 s sampling, 5 min | **Not measured yet: to be measured in T25** |

The measurement could not be taken on the development machine: under `xvfb-run` the prototype panics at startup (`Library libxkbcommon-x11.so could not be loaded`, the X11 keyboard library is not installed). No package was installed to work around it, and the bench refuses to report numbers for a target that exits before its first sample.

The specification's figure ("about 7 % CPU, about 125 MB") was never produced by this tool and must be treated as unverified until T25 measures it on a machine with a display (or with `libxkbcommon-x11` installed):

    cargo xtask bench --binary <path-to-prototype> --secs 300 --no-gate

## How to reproduce

    cargo xtask bench --target collector --secs 300
    cargo xtask bench --target gui --secs 300      # needs a display or xvfb-run

Results are written to `target/bench/<target>-<date>.json`; the exit code is non-zero when a budget is exceeded unless `--no-gate` is given.
