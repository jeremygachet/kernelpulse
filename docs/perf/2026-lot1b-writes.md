# Lot 1b write measurements (3 presets, populated database), Linux

Measurement only: no code, budget or gate was changed to obtain these numbers. Verdict: **the write budget (< 50 MB/day) is NOT met at any of the three write-delay presets on a populated database**, the default preset (Balanced, 5 min) included. Measured: about 1000 MB/day at 5 min, i.e. 20 times the budget. The recalibration of `estimate_write_bytes_per_day` was therefore not done (see "Status").

## Machine and conditions

- Intel Core i7-8665U (4 cores / 8 threads), 31 GB RAM, Ubuntu, kernel 7.0.0-48. Rust release profile. Branch `lot1` at `daa2853` (W4 buffered writes and W5 IPC merged).
- Every run used a throwaway data directory, a throwaway configuration directory holding only `{"flush_interval_secs": N}` and a throwaway `XDG_RUNTIME_DIR` (so the instance lock and the IPC socket do not meet the collector the user already runs). The real data and settings were never touched.
- **Load: not met.** The 1-minute load was 1.24 at the start of the three runs (below the 1.5 rule) but rose to 4 to 16 during them (other work on the machine, plus the maintenance of the three collectors). Written bytes do not depend on CPU load; the CPU and RSS figures printed by the bench are **not** valid and are not reported as results.
- The three runs ran **concurrently** (one collector per preset, separate directories) to fit in one hour. They do not share files; they share the disk and the CPU.
- Bench windows were longer than requested in wall-clock time (sampling slowed down by the load): 805 s, 2413 s and 3590 s of collector life instead of 600, 1800 and 2700 s. The figures below use the real wall-clock window.

## Method (reproducible)

1. Build: `cargo build --release -p kernelpulse-collector`.
2. Seed: start the collector once on an empty throwaway data directory (it creates the schema), stop it with SIGTERM.
3. Populate (throwaway script, not in the repository; text kept with the measurement report): fills the seed with about 30 days of synthetic data shaped like the Standard retention policy: 8 640 raw system rows (24 h at 10 s), 21 600 raw process rows (6 h, 30 rows per 30 s window, 160 distinct names), 43 200 system minute rows (30 d), 720 system hour rows, 604 800 process minute rows (14 d x 30 names), 43 200 process hour rows (30 d x 60 names), 3 000 events, 3 000 anomalies, and the 89 executables of the running processes in `known_executables` with real size, mtime and SHA-256, plus `meta.baseline_done` (so the collector behaves as on an established installation). Result: a 93 MB database. The same seed is copied for each run.
4. Run, one per preset, with the preset in `settings.json` of the throwaway configuration directory:
   `KERNELPULSE_DATA_DIR=<d> KERNELPULSE_CONFIG_DIR=<c> XDG_RUNTIME_DIR=<r> cargo xtask bench --target collector --binary target/release/kernelpulse-collector --secs <S> --no-gate`
   with S = 600 (30 s), 1800 (5 min), 2700 (15 min), and, beside it, a sampler reading `write_bytes` of `/proc/<pid>/io` every 0.2 s. `xtask bench` was not changed.
5. Analysis: the collector writes one log line per write ("history write: N rows in 1 transaction (reason)"). A write window is the log second -0.7 s to +1.7 s; bytes inside it are "writes of the buffer" (the maintenance of a cycle runs right after the write, in the same window, so it cannot be separated by time); bytes outside it are "other".

`write_bytes` counts the bytes the process dirtied (page granularity, 4 KiB), the WAL and the checkpoint into the main file included. A page dirtied twice before it reaches the disk counts once.

## Results

| Preset | Window | `xtask bench` (MB/day) | Own sampler, total (MB/day) | Writes of the buffer | Other | Budget |
|---|---|---|---|---|---|---|
| Frequent, 30 s | 805 s | 2 414.6 | 2 531 | 26 writes, 22.3 MB (2 394 MB/day) | 1.3 MB (138 MB/day) | < 50: **not met** |
| **Balanced, 5 min (default)** | 2 413 s | 961.4 | 1 008 | 10 writes, 24.6 MB (882 MB/day) | 3.5 MB (126 MB/day) | < 50: **not met** |
| Economical, 15 min | 3 590 s | 782.7 | 821 | 11 writes, 28.9 MB (694 MB/day) | 5.3 MB (126 MB/day) | < 50: **not met** |

Reference: T25 measured 586.7 MB/day on an **empty** database with per-cycle writes. On the populated database the buffer reduces writes only from 2.5 GB/day (30 s) to about 0.8 to 1 GB/day (5 and 15 min); it does not bring them near the budget.

`xtask bench` extrapolates from the sample timestamps after the first sample; the own sampler from the whole life of the process after the first second. The two agree within 5 %.

### Breakdown by source

- **Writes of the buffer** (one transaction each, "1 transaction" on every log line; the shutdown write is not counted):
  - 30 s preset: 88 KiB (first, near-empty), then 0.4 to 2.9 MB, **about 0.4 MB (330 to 440 KiB) once warm** (after about 10 min), with 97 to 163 rows per write. 2 880 writes per day.
  - 5 min preset: 1.0 to 4.2 MB per write, median 1.9 MB, mean 2.4 MB, 918 to 1 216 rows. Three writes out of five are triggered by the **buffer cap** (80 % of 1 MiB), not by the delay: the buffer fills in about 4 minutes (about 3.7 rows per second), so the effective delay is about 260 s, about 330 writes per day.
  - 15 min preset: 1.7 to 3.8 MB per write, median 2.7 MB, mean 2.6 MB, 914 to 2 289 rows. **All writes after the first are triggered by the buffer cap**: the 15 min delay is never reached; about 260 writes per day (11 in 3 590 s).
  - A write of about 1 000 rows costs 2 to 3 MB, i.e. 2 to 3 KB per row for a row of 60 to 120 useful bytes. Probable causes (not isolated here, no per-table instrumentation): the three indexes of `process_samples` (random page of `idx_proc_name` per row), and each dirty page counted for the WAL and again for the checkpoint.
- **Maintenance**: runs in the same cycle as a write, so its bytes are inside the write windows. By difference at 30 s: the write carrying the maintenance at 665.8 s cost 1 464 KiB against about 380 KiB for its neighbours, so **about 1.0 MB per maintenance** (the first one, at 60 s, cost 1 632 KiB). Scaled to 144 runs per day: **about 150 MB/day on its own**, above the whole budget. This estimate rests on a single clean observation; it is an order of magnitude.
- **Other writes** (outside write windows): a steady 4 KiB every 10 s (one page per tick, the period of `HASH_INTERVAL_SECS`) plus a few 16 to 44 KiB bursts. About **126 to 138 MB/day**, the same at the three presets, as expected for a cost independent of the write delay. Attributed to the `known_executables` writes by period and size; **inferred, not instrumented**.

### Transactions per day

From the collector log, one transaction per write of the buffer: about 2 880 (30 s), 330 (5 min), 260 (15 min). The transactions of the maintenance and of `known_executables` are not logged and are not counted here.

## Limits

- One machine, one run per preset, concurrent runs, load above 1.5 during the runs (bytes are not load dependent, but a clean sequential re-run was not done).
- The database is synthetic (random names from a pool of 160, random values): index page scatter may differ from a real history. A real database of 86 MB exists on this machine and was deliberately not used.
- Windows of 13 to 60 minutes extrapolated to a day: the first minutes are heavier (cold cache, first maintenance). The 30 s figure includes about 10 min of warm-up in 13 min, so it overstates the warm figure by up to about 2x (warm: about 0.4 MB x 2 880 = 1.1 GB/day plus 0.15 plus 0.13, i.e. still about 1.4 GB/day).
- No day-long run; no Windows measurement (T26).
- CPU and RSS printed by the bench (3.4 to 13.6 % CPU, 52 to 85 MB peak RSS) were taken under load and are not valid results; the RSS well above the 25 MB budget deserves its own clean measurement.

## Status

The budget is not met at the default preset: per the plan, work stopped here and the figures were reported to the project owner. `estimate_write_bytes_per_day` (constants `INDEX_FACTOR`, `PAGES_PER_FLUSH`) was **not** recalibrated: its provisional model gives about 27 MB/day at 5 min against 1 000 MB/day measured, and calibrating it to a design that is likely to change (fewer indexes, larger batches, fewer maintenance runs) would be premature. FEATURES and README performance rows keep their "not met" state.
