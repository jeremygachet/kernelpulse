# Lot 1b write measurements (3 presets, populated database), Linux

Two measurements on the same machine, same method, before and after the write-path revision (W7). **Measurement 1 (before W7)**: the write budget of 50 MB/day was missed by a factor of 20. **Measurement 2 (after W7)**: about 410 MB/day at the default preset on an event-rich session, about 215 MB/day on a calm machine. The budget of 50 MB/day is still not met, by a factor of 8 (event-rich) to 4 (calm). The project owner therefore decided to **revise the budget from the measurement** (rule: measurement at the default preset + 25 %, rounded up to the next 10 MB): **520 MB/day** for the default preset, on the event-rich session. This is more than 10 times the original 50 MB/day; the documents say so.

Summary of the figures (MB/day, steady state, event-rich session, default preset in bold):

| Preset | Before W7 (measurement 1) | After W7 (measurement 2) | Calm machine, after W7 |
|---|---|---|---|
| Frequent, 30 s | 2 415 | 1 985 | 1 409 |
| **Balanced, 5 min (default)** | **961** | **410** | **216** |
| Economical, 15 min | 783 | 358 | 157 |

## Measurement 2 (after W7), method and conditions

- Machine: Intel Core i7-8665U (4 cores / 8 threads), 31 GB RAM, Ubuntu, kernel 7.0.0-48, Rust release profile. Branch `lot1b-W6-write-measurements` = `lot1` at `f86cb5a` (W4 buffered writes, W5 IPC and W7 write schema merged).
- Same populated seed as measurement 1 (about 30 days of synthetic data, 93 MB, schema now v3 because the seed is created by the new collector), copied for each run. Same throwaway data, configuration and `XDG_RUNTIME_DIR` folders; the real data and settings were never touched.
- **Change of tool, forced**: `cargo xtask bench --target collector` now builds its own throwaway configuration (tour already done) and replaces `KERNELPULSE_CONFIG_DIR`, so it can no longer carry the write delay. Measurement 2 therefore starts the collector directly, with `timeout -s TERM <secs>`, and reads `write_bytes` of `/proc/<pid>/io` every 0.2 s (the sampler of measurement 1, which agreed with the bench within 5 %). `xtask` was not changed. CPU and RSS are not measured this time.
- Durations: 900 s at 30 s (30 writes), 4 000 s at 5 min (14 writes) and at 15 min (5 writes). 4 000 s also covers the first **hourly** maintenance (the new cadence, `max(1 h, delay)`) of each run. At least three writes per preset in all cases. The shutdown write happens after the sampler loses the process: it is **not counted** (it is one more write of the buffer, about the size of a warm one).
- **Two load situations**, both run on the same machine, in two successive series (the three presets of a series ran concurrently, one collector each, separate folders):
  - **Event-rich ("loaded")**: reproduces measurement 1. A throwaway generator starts about 1.2 short-lived processes a second (100 distinct names, a command line of about 650 bytes, 12 s lifetime). Result: about 819 events and 4.2 rows buffered per second, i.e. about 1 290 rows per 5 minutes, against 710 events and 3.96 rows/s in measurement 1.
  - **Calm**: no generator. About 130 events per 5 minutes (the machine's own background activity), 1.95 rows/s, about 590 rows per 5 minutes.
- **Which one sets the budget, and why**: the **event-rich** one. It reproduces the load of the measurement that failed (like-for-like before/after), it is the pessimistic case, and a budget that holds there also holds on a calm machine (which writes about half as much). The calm figures are given as the typical idle case; they do not set the budget.
- **Load**: 0.5 to 0.7 at the start of every series (below the 1.5 rule), 0.2 to 0.4 at the end. Concurrency did not push it above the rule, so the presets were run concurrently. Written bytes do not depend on the CPU load anyway.
- Tools (throwaway, not in the repository, kept with the measurement report): `populate.py` (seed), `gen.py` (events), `sampler.py` (I/O sampler), `run2.sh`, `analyze3.py`.
- The data is synthetic (random names from a pool of 160); the generated events are short Python processes; the figures are those of this machine.

### How the figures are built

`write_bytes` counts the bytes the process dirtied (4 KiB pages; the WAL and the checkpoint into the main file included). As in measurement 1, bytes are attributed by time window: a write of the buffer is the log second -0.7 s to +1.7 s around its log line ("history write: N rows in 1 transaction"). The maintenance has no log line and runs at a write point, so its bytes sit in the write windows: it is measured **by difference** against the warm writes of the same run, over the write that carried it and the next one (the checkpoint of the maintenance pages happens at the next write).

- **Per write (warm)**: mean of the non-maintenance writes after the first 25 minutes (the first minutes are heavier: cold cache, first checkpoint of the seed). 7 writes at 5 min, 2 at 15 min, 16 at 30 s (from 400 s).
- **Flush per day** = per-write bytes x writes per day (86 400 / delay).
- **Maintenance per run** = excess of the hourly run over the warm baseline, measured once per situation at the 5 min preset (14 writes, run at 3 660 s): 3.2 MB calm, 3.5 MB event-rich. It is applied to all presets (the maintenance does not depend on the delay beyond its cadence; at 15 min the run was only seen in its first half, about 1.0 MB, before the process stopped). The first maintenance of each run, 60 s after the start, is a start-up one on the seed (1.1 MB calm, 3.0 MB event-rich with its checkpoint) and is not a steady-state figure. **24 runs a day** at every preset (hourly cadence).
- **Other** (everything outside the write windows: executable inventory, socket, log file): 1 to 4 MB/day, no longer the 4 KiB every 10 s of measurement 1 (that was the hashing transient, which W7 removed).

### Results, event-rich session (sets the budget)

| Preset | Warm write | Rows per write | Writes / day | Flush MB/day | Maintenance MB/day (24 x 3.5) | Other | **Total MB/day** | Naive window extrapolation |
|---|---|---|---|---|---|---|---|---|
| Frequent, 30 s | 643 KiB | 130 | 2 880 | 1 896 | 85 | 4 | **1 985** | 2 361 |
| **Balanced, 5 min** | **1 097 KiB** | **1 286** | **288** | **323** | **85** | **2** | **410** | **553** |
| Economical, 15 min | 2 748 KiB | 3 863 | 96 | 270 | 85 | 3 | **358** | 391 |

### Results, calm machine

| Preset | Warm write | Rows per write | Writes / day | Flush MB/day | Maintenance MB/day (24 x 3.2) | Other | **Total MB/day** | Naive window extrapolation |
|---|---|---|---|---|---|---|---|---|
| Frequent, 30 s | 450 KiB | 60 | 2 880 | 1 329 | 79 | 1 | **1 409** | 1 401 |
| **Balanced, 5 min** | **457 KiB** | **587** | **288** | **135** | **79** | **2** | **216** | **265** |
| Economical, 15 min | 764 KiB | 1 764 | 96 | 75 | 79 | 3 | **157** | 134 |

"Naive window extrapolation" is the total written bytes of the window scaled to a day (the `xtask bench` method). It includes the start-up transients and only one hourly maintenance in 4 000 s, so it is not used as the result; it is given to compare with measurement 1, which used it.

### Transactions per day

One transaction per write of the buffer: 2 880 (30 s), 288 (5 min), 96 (15 min). Hash writes and the maintenance have their own transactions, not counted (about 24 maintenance runs a day).

### What changed against measurement 1, by source (event-rich, default preset)

| Source | Before (MB/day) | After (MB/day) | Why |
|---|---|---|---|
| Writes of the buffer | 882 (about 330 writes of 2.4 MB, 3 of 5 forced by the 1 MiB cap) | 323 (288 writes of 1.1 MB, all by the delay) | name index dropped, cap raised to 6 MiB |
| Maintenance | about 150 (144 runs of about 1.0 MB, one observation) | 85 (24 runs of 3.5 MB) | hourly cadence; each run is heavier than the old 10-minute one (more data to roll up per run) |
| Other (`known_executables`) | 126 | 2 | hashes written with the flush, nothing written in steady state |
| **Total** | **1 008 (own sampler), 961 (bench)** | **410** | |

The share of the maintenance is now 21 % of the total, and the flush 79 %. The flush volume is mostly events: 830 of the 1 290 rows of a 5-minute write.

### Measured size of a write, and the estimate

`estimate_write_bytes_per_day` (retention.rs) was recalibrated on these figures: fixed part per write 150 pages (about 615 KB: table and index leaf pages touched, WAL frames, checkpoint), 400 bytes per buffered row, 3.5 MB per hourly maintenance, 1.43 process rows per `top_n` slot and 239 000 event rows a day (the event-rich session). It gives 2 002, 409 and 291 MB/day at 30 s, 5 min and 15 min, against 1 985, 410 and 358 measured; the test `estimate_matches_measurement_within_30_percent` keeps it within 30 % of the figures of this document. The estimate shown in the interface is therefore the one of an event-rich session; a calm machine writes about half as much.

## Limits of measurement 2

- One machine, one run per preset and situation, three collectors concurrent on the same disk (the bytes do not depend on it), a synthetic database, a synthetic event generator.
- Windows of 15 and 67 minutes extrapolated to a day. The warm figures are means of 2 to 16 writes with ±20 % scatter and still a slow downward drift in the first hour: the true steady state may be a little lower. The 15-minute figure rests on two warm writes.
- The maintenance is seen once per situation (at 5 min) and applied to the other presets; the 15-minute run saw only its first half. The cost of a maintenance depends on the amount of data to roll up and purge (event-rich: 3.5 MB, calm: 3.2 MB).
- The shutdown write and the first minutes are not in the figures.
- The 30 s preset still writes about 2 GB/day: with a small batch every 30 s, the fixed part of a write (about 600 KB) dominates. It is not a preset for a budget-minded machine; its cost is shown in the interface.
- `write_bytes` is the disk-side count of the kernel (page granularity, checkpoint included). The collector's own `write` calls are about 1.3 times smaller (880 KiB against 1 097 KiB per write at 5 min event-rich).
- No day-long run; no Windows measurement (T26); CPU and RSS not measured.

## Measurement 1 (before W7), kept as measured

The text below is the first measurement, unchanged except for its heading levels. It stopped the work on the original budget; the budget revision of this task replaces that stop.


Measurement only: no code, budget or gate was changed to obtain these numbers. Verdict: **the write budget (< 50 MB/day) is NOT met at any of the three write-delay presets on a populated database**, the default preset (Balanced, 5 min) included. Measured: about 1000 MB/day at 5 min, i.e. 20 times the budget. The recalibration of `estimate_write_bytes_per_day` was therefore not done (see "Status").

### Machine and conditions

- Intel Core i7-8665U (4 cores / 8 threads), 31 GB RAM, Ubuntu, kernel 7.0.0-48. Rust release profile. Branch `lot1` at `daa2853` (W4 buffered writes and W5 IPC merged).
- Every run used a throwaway data directory, a throwaway configuration directory holding only `{"flush_interval_secs": N}` and a throwaway `XDG_RUNTIME_DIR` (so the instance lock and the IPC socket do not meet the collector the user already runs). The real data and settings were never touched.
- **Load: not met.** The 1-minute load was 1.24 at the start of the three runs (below the 1.5 rule) but rose to 4 to 16 during them (other work on the machine, plus the maintenance of the three collectors). Written bytes do not depend on CPU load; the CPU and RSS figures printed by the bench are **not** valid and are not reported as results.
- The three runs ran **concurrently** (one collector per preset, separate directories) to fit in one hour. They do not share files; they share the disk and the CPU.
- Bench windows were longer than requested in wall-clock time (sampling slowed down by the load): 805 s, 2413 s and 3590 s of collector life instead of 600, 1800 and 2700 s. The figures below use the real wall-clock window.

### Method (reproducible)

1. Build: `cargo build --release -p kernelpulse-collector`.
2. Seed: start the collector once on an empty throwaway data directory (it creates the schema), stop it with SIGTERM.
3. Populate (throwaway script, not in the repository; text kept with the measurement report): fills the seed with about 30 days of synthetic data shaped like the Standard retention policy: 8 640 raw system rows (24 h at 10 s), 21 600 raw process rows (6 h, 30 rows per 30 s window, 160 distinct names), 43 200 system minute rows (30 d), 720 system hour rows, 604 800 process minute rows (14 d x 30 names), 43 200 process hour rows (30 d x 60 names), 3 000 events, 3 000 anomalies, and the 89 executables of the running processes in `known_executables` with real size, mtime and SHA-256, plus `meta.baseline_done` (so the collector behaves as on an established installation). Result: a 93 MB database. The same seed is copied for each run.
4. Run, one per preset, with the preset in `settings.json` of the throwaway configuration directory:
   `KERNELPULSE_DATA_DIR=<d> KERNELPULSE_CONFIG_DIR=<c> XDG_RUNTIME_DIR=<r> cargo xtask bench --target collector --binary target/release/kernelpulse-collector --secs <S> --no-gate`
   with S = 600 (30 s), 1800 (5 min), 2700 (15 min), and, beside it, a sampler reading `write_bytes` of `/proc/<pid>/io` every 0.2 s. `xtask bench` was not changed.
5. Analysis: the collector writes one log line per write ("history write: N rows in 1 transaction (reason)"). A write window is the log second -0.7 s to +1.7 s; bytes inside it are "writes of the buffer" (the maintenance of a cycle runs right after the write, in the same window, so it cannot be separated by time); bytes outside it are "other".

`write_bytes` counts the bytes the process dirtied (page granularity, 4 KiB), the WAL and the checkpoint into the main file included. A page dirtied twice before it reaches the disk counts once.

### Results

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

### Limits

- One machine, one run per preset, concurrent runs, load above 1.5 during the runs (bytes are not load dependent, but a clean sequential re-run was not done).
- The database is synthetic (random names from a pool of 160, random values): index page scatter may differ from a real history. A real database of 86 MB exists on this machine and was deliberately not used.
- Windows of 13 to 60 minutes extrapolated to a day: the first minutes are heavier (cold cache, first maintenance). The 30 s figure includes about 10 min of warm-up in 13 min, so it overstates the warm figure by up to about 2x (warm: about 0.4 MB x 2 880 = 1.1 GB/day plus 0.15 plus 0.13, i.e. still about 1.4 GB/day).
- No day-long run; no Windows measurement (T26).
- CPU and RSS printed by the bench (3.4 to 13.6 % CPU, 52 to 85 MB peak RSS) were taken under load and are not valid results; the RSS well above the 25 MB budget deserves its own clean measurement.

### Status

**Superseded by measurement 2 (above):** after the write-path revision (W7) the estimate was recalibrated and the budget revised to 520 MB/day. What follows is the state at the time of measurement 1.

The budget is not met at the default preset: per the plan, work stopped here and the figures were reported to the project owner. `estimate_write_bytes_per_day` (constants `INDEX_FACTOR`, `PAGES_PER_FLUSH`) was **not** recalibrated: its provisional model gives about 27 MB/day at 5 min against 1 000 MB/day measured, and calibrating it to a design that is likely to change (fewer indexes, larger batches, fewer maintenance runs) would be premature. FEATURES and README performance rows keep their "not met" state.
