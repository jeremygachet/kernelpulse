# KernelPulse lot 1c: noise measurement and closing review (N7)

Date: 2026-12-14. Reviewed state: branch `lot1` at `03eb34a` (all lot 1c tasks merged: N1 to N6 and S1, plus all of lot 1b and its review Z1), reviewed from branch `lot1c-N7-review`. "Before lot 1c" is `baea048`, the last `lot1` commit before the first lot 1c code merge (N2, `b65e3fa`). Platform: Ubuntu (GNOME on Wayland, session locked during the run), Linux 7.0.0-48, Intel Core i7-8665U (4 cores / 8 threads), 31 GB RAM, rustc/cargo 1.97.1, release profile, one unprivileged user.

KernelPulse is not an antivirus. This review measures how much KernelPulse itself alerts and notifies; it does not judge whether the programs it observes are safe or malicious.

This review changes no code. Each finding that calls for a fix goes to a follow-up task that starts with a test showing the flaw (section 10).

## 1. Verdict

**The four noise budgets B1 to B4 are met** on the synthetic scenarios (replay bench, 15 tests green). In the real 2-hour run on this machine, B1 and B2 are measured live and the crash-loop half of B3 is shown live (attempt B3). The impersonation half of B3 and B4 are shown by the replay bench and the harness (A1 to A3), not in the 2-hour run, because no Critical anomaly occurred there. **No critical finding. One important finding, older than lot 1c (N7-02), and six minor ones** (N7-01, N7-03 to N7-07). N7-02 does not block lot 1c (B1 is still met), but it blocks any release or tag (section 10).

- **Real 2-hour run** (final build, throwaway data, settings and runtime folders, a `sleep` shell loop and a `pgrep` loop running all the time to reproduce the cause of the baseline): **23 then 7 anomaly rows per hour**, against **821** in the last hour of the baseline; **168 (quiet hour) to 360 (whole run) rows per day** extrapolated, against about 19,000. In the first hour, 15 of the 23 rows came from this review's own builds and attempts; the second hour, without them, gave 7, all from one service of another system user (`postgres`). Desktop notifications: **0** in 2 hours (B1: at most 1 per hour, none below Critical).
- **Security alerts are never hidden** (R15): an impersonation is notified in its own cycle during the grace period, while a digest is being counted, and inside a burst of new applications; past 10 per hour it is counted in a security digest and every one stays listed; a startup security alert is sent during the grace period, even when notifications are snoozed. Seen both with the real binaries and with the real policy driven by a harness (section 5).
- **Bounded state** (R16): a corrupt, empty, malformed or 8 MiB `notify_state` value is ignored with a log line, the collector keeps running; 100,000 distinct critical anomalies leave 3 delay entries and 4 bubbles; 300,000 distinct programs keep the analyzer at 4,096 tracked anomalies.
- **Path, not name** (R17): a copy of `sleep` in `/tmp` looping under `bash` is a **Warning** crash loop, a separate episode from the system `sleep` loop (Info).
- **Collector CPU and memory**: no regression against the build before lot 1c (A/B, three runs of 10 minutes side by side, section 6): the same CPU (median 1.43 % of one core in steady state, against 1.45 % before) and the same memory (13.9 MB at 10 minutes with a comparable write delay, against 13.8 MB; 14.3 MB with the default delay, whose buffer comes from lot 1b). The collector CPU budget (< 0.5 %) is still exceeded, as before lot 1c (T25). Over the 2-hour run, with no interface connected, the RSS drifted slowly (+0.9 MB per hour in the quiet hour: N7-07, open point 11, reported, not fixed).
- **Conformance**: R15 to R17 are covered by named tests, each introduced in a `test:` commit before its implementation; one test (`security_digest_is_sent_during_grace`) arrived in the same commit as its fix (N7-05). F11, F19, F20, F21 and M14 are implemented; their status moves to ✅ in FEATURES. No `#[ignore = "red until …"]` is left.

The most serious finding for the user is **N7-02**: on a fresh install of this Ubuntu, `pipewire-pulse` can raise a false Critical impersonation alert with a desktop notification at the very first collection. It is older than lot 1c and blocks any release. The most frequent one is **N7-01**: on this Ubuntu, `/usr/bin/sleep` is a link into the Rust coreutils (`/usr/lib/cargo/bin/coreutils/sleep`), a path missing from the list of short-lived tools. The `sleep` loop of the baseline is therefore still reported, as **one** Info crash loop (hidden by default, never notified) instead of nothing. The budget holds thanks to the episodes; the list needs the new paths.

## 2. Scope

In scope: the lot 1c tasks merged into `lot1`: N1 (replay bench, `2c312d5`), N2 (episodes and hysteresis, `b65e3fa`), N3 (rule precision, `8c93671`), N4 (notification policy, `5a67d60`), N5 (notification settings and snooze, `009c425`), S1 (simple-mode rows, landed through `009c425`, empty merge `c9157a1`), N6 (grouped display and diagnostics, `404dd37`); their tests and documents.

Not possible here: a real Windows machine (Windows budgets: T26); anything that needs a drawn window (the session was locked, and no `xvfb` substitute was used): the grouped Problems tab, the hidden-Info chip, the notification settings and the simple-mode Kill button were checked by their `egui_kittest` tests only, not on screen.

## 3. Method

1. **Replay bench** (N1): `cargo test --release -p kernelpulse-core --test noise_replay` and `-p kernelpulse-collector --test noise_replay`, and `grep -rn 'ignore = "red until' crates` (no match).
2. **Real 2-hour run** of the final collector (`target/release/kernelpulse-collector --foreground`, built from `03eb34a`), started at 05:19:01 local time, with throwaway `KERNELPULSE_DATA_DIR`, `KERNELPULSE_CONFIG_DIR` (empty: default settings, Balanced notifications) and a private `XDG_RUNTIME_DIR` (0700), so that it never met the user's own collector, socket, data or settings. It used the real session bus, so its notifications were real. Next to it ran, for the whole 2 hours, `bash -c 'while :; do /usr/bin/sleep 3; done'` and `bash -c 'while :; do /usr/bin/pgrep -x kp-n7-nothing >/dev/null; /usr/bin/sleep 4; done'`: the cause of the baseline (a `sleep` started by a shell every few seconds), made permanent. CPU ticks (`/proc/<pid>/stat`) and RSS (`/proc/<pid>/status`) every 60 s; anomaly rows read from the throwaway database (read-only); notification counters from the collector's hourly `notify_stats` line. The run ended after the collector had written its 2-hour counters.
3. **Manual adversarial attempts** (section 5), during the run: live with the real binaries (each in its own throwaway folders, D-Bus pointed at a dead address so that a notification shows up in the log as "desktop notification failed" instead of on the screen), and through a throwaway harness that drives the real `Analyzer` and `Notifications` with a recording back-end (a test file not committed).
4. **A/B of the collector** (section 6): `baea048` against `03eb34a`, three runs of 600 s, both builds side by side in each run.
5. **Conformance** (sections 7 and 8): FEATURES F11, F19 to F21 and M14, plan of lot 1c; TDD order of every task branch; files per wave.
6. Gate: `cargo xtask check` (section 9).

Every process started for this review was stopped by its PID. The user's own collector and interface (PIDs 250542 and 250645) were never signalled or contacted. Like every process on the machine, they observed the processes started by the attempts (the `/tmp` `sleep` loop, the crashing user service, the short-lived collectors, the builds): their history may hold a few rows from this review between 05:19 and about 08:00 (the end of the final gate).

## 4. Budgets B1 to B4

### On the scenarios (replay bench)

| Budget | Test (green) | Result |
|---|---|---|
| B1: at most 1 notification per hour, digests included, none for Warning or Info | `b1_at_most_one_notification_per_hour_and_none_below_critical` | met on S1 to S8 |
| B2: at most 30 episodes per hour on S1 to S4 together, at most 1,000 rows per day | `b2_s1_shell_loop_stays_within_budget`, `b2_s2_compile_burst_stays_within_budget`, `b2_s3_worker_pool_stays_within_budget`, `b2_s4_browser_helpers_stay_within_budget`, `b2_combined_s1_to_s4_stays_within_budget` | met (the combined test asserts ≤ 30/h and ≤ 1,000/day; at N1, before the fixes, the same scenarios gave 1,430, 581, 243 and 703 episodes per hour) |
| B3: a real crash loop reported once, within 120 s; an impersonation notified in the same cycle | `b3_s6_crash_loop_is_reported_once_within_120s`, `b3_s7_impersonation_is_notified_in_the_same_cycle_and_never_delayed` (grace already over, cap not reached); grace, cap and snooze: `impersonation_is_never_suppressed_by_grace_digest_snooze_or_episode`, `impersonation_is_never_coalesced`, harness attempts A1 and A2 (section 5) | met |
| B4: at most 3 bubbles per 10 minutes, the rest in one digest | `b4_global_cap_three_per_ten_minutes_then_one_digest` | met |

Plus `quiet_machine_produces_nothing` (S8), `scenario_generators_are_deterministic`, `replay_reports_episodes_and_rows`, `replay_reports_episodes_rows_and_notifications`: 9 tests in `core`, 6 in `collector`, all green, none ignored.

### On this machine (real 2-hour run)

Run from 05:19:01 to 07:19:04 local time (7,203 s), final build, default settings. The baseline is the history of the user's own collector (lot 1 rules) over about 25 hours of real use.

| Measure | Baseline (before lot 1c) | Hour 1 (with this review's builds and attempts) | Hour 2 (quiet) | Budget |
|---|---|---|---|---|
| Anomaly rows (= new episodes) per hour | **821** (last hour), 795 of them for `sleep` | **23**, 15 of them caused by this review | **7** | B2: ≤ 30 |
| Rows per day | ≈ 19,000 | 360 (average of the 2 hours × 12) | 168 (× 24) | B2: ≤ 1,000 |
| Rows for the `sleep` shell loop | 795 per hour | **1** for the whole 2 hours (one Info episode that lasts as long as the loop; N7-01) | 0 | — |
| Rows for the `pgrep` loop | 591 in 25 h | 0 (excused by path) | 0 | — |
| Desktop notifications | 0 (no Critical anomaly in 25 h) | **0** | **0** | B1: ≤ 1 per hour, 0 below Critical |
| New anomalies held back for their severity (Warning, Info) | — | 23 | 7 | — |
| Crash loop of a service (B3 attempt) | — | reported **once**, **27 s** after the first start (the loop ran 247 s, shorter than the 5-minute hold) | — | B3: once, ≤ 120 s |
| Digests | — | 0 | 0 | B4: ≤ 3 bubbles per 10 min, then one digest |

Hour 1, the 15 rows caused by this review: 7 from the builds and this review's commands (`rustc`, a build script, `cc`, `cc1`, `tail`: new programs, one `rustc` Info crash loop, one `cc1` sustained CPU), 3 from the short-lived collectors of the attempts (2 new programs, 1 crash loop), 1 for the harness test binary, 2 for the `/tmp` `sleep` (attempt A4) and 2 for the crashing service (attempt B3). The other 8 rows of hour 1: the `sleep` loop (1, Info), the GNOME indexer `localsearch-ext` (1, new program, Info) and `postgres` (6).

**Reading.** B1 and B2 are measured live and hold; the crash-loop half of B3 is shown live; the impersonation half of B3 and B4 are not exercised in this run (no Critical anomaly) and rest on the replay bench and the harness (section 5). On this machine: 7 rows in the quiet hour (23 in the busy one) against 821 in the baseline, that is about 99 % fewer; no notification at all, since nothing Critical happened (every new anomaly was a Warning or an Info, counted as "held back for its severity"). The `sleep` loop, which made 97 % of the baseline's rows, gave one row in two hours. All rows of the quiet hour come from `postgres`, a service of another system user whose executable cannot be read (`/proc/<pid>/exe`: permission denied): its processes are judged one by one, so a short-lived connection worker that ends quickly makes a crash-loop Warning every 8 to 30 minutes, and two workers whose memory grows make two leak Warnings. This is by design (an unreadable executable is never excused, R17), within the budget, and less than in the baseline (154 `postgres` leak rows in 25 h, about 6 per hour; here 7 leak and 6 crash-loop rows in 2 h).

The comparison is an order of magnitude, as the plan says, not like for like: the baseline is 25 hours of real use with development agents running `sleep` loops, this run is 2 hours with a synthetic loop of the same kind running all the time.

## 5. Manual adversarial attempts

Run on 2026-12-14 between 05:26 and 05:37 local time, during the 2-hour run. "Live" = real release binaries of `03eb34a` in throwaway folders; "harness" = the real `Analyzer` / `Notifications` code driven by a throwaway test with a recording back-end.

| # | Attempt (command) | Expected | Observed | Verdict |
|---|---|---|---|---|
| A1 | Impersonation during the grace period. Live: a fresh collector started (05:27:28) in throwaway folders. Harness: `Notifications::new`, first cycle at t, a Critical memory anomaly at t+5 s, then `Anomaly::impersonation(.., "cron", ..)` at t+10 s | notified in its own cycle | Live: in its first cycle (grace period), the collector reported an impersonation of `pipewire-pulse` (see N7-02: a false positive) and tried to notify it at once, together with the startup alert (A7): `"sent":2` in its first counters line (`sent` counts delivery attempts: D-Bus pointed at a dead address on purpose, so both failed, each logged as "desktop notification failed"; no bubble was shown). Harness: the Critical memory anomaly is deferred (`deferred` = 1, 0 bubbles), the impersonation gives 1 bubble in the same call: "cron may not be what it claims to be: scan it with your antivirus." | Pass |
| A2 | Impersonation while a digest is being counted (harness): 8 distinct Critical anomalies in one cycle, then an impersonation 5 s later, then 70 s of quiet cycles. Then 12 impersonations within the hour through `Analyzer::admit` and the policy | counted and visible, never held | 3 bubbles, 5 grouped; the impersonation gets its own bubble (4th) 5 s later, before the digest; then one digest "5 more problems: open KernelPulse". The 12 impersonations: `admit` returns all 12 (persisted and listed: 12 in `active`), 10 bubbles, then one security digest "Suspicious program names: 2 more. Open KernelPulse and scan them with your antivirus." | Pass |
| A3 | Impersonation inside a burst of new applications (harness): 30 new unsigned programs of `/home/u/build/target/debug/deps` plus a `cron` in the same folder, impersonation and new application, in one cycle | never grouped | `admit` returns 2 anomalies: one new-application group (the 30 programs, Warning) and the impersonation of `cron`, alone (Critical), which gets its own bubble in the same cycle | Pass |
| A4 | Binary named `sleep` in `/tmp` looping under a shell. Live: `cp /usr/bin/sleep /tmp/kp-n7-adv/sleep; bash -c 'while :; do /tmp/kp-n7-adv/sleep 1; done'` for 242 s (05:28:48 to 05:32:50), next to a throwaway collector and the 2-hour one. Harness: `crash_loop_severity` for several paths and parents | stays Warning | Live, throwaway collector: `sleep` crash loop **Warning** 26 s after the loop started, once in 4 minutes ("5 quick exits (< 30 s) in 120 s"), a separate episode from the system `sleep` loop (Info, "started again and again by a shell"); plus a new unsigned application `sleep` (Warning). Same two rows in the 2-hour database. No notification (Warning never notifies at the default level). Harness: `/tmp/…/sleep`, `/home/u/.cache/sleep`, `/dev/shm/sleep` under `bash` or `sh`: Warning; under `systemd`: Warning; unreadable executable under `bash`: Warning; `/usr/bin/sleep` under `bash`: Info; `is_short_lived_tool("/tmp/kp-n7-adv/sleep")` = false | Pass |
| A5 | Corrupt `meta` state. Live: a throwaway database created by the collector, then `INSERT OR REPLACE INTO meta` of `notify_state` (and `notify_stats`) set to `{{{ not json`, to 8 MiB of `x`, to the empty string, and to a 100 KB JSON with an infinite time, a null entry and a 100,000-character key; the collector started on it for 15 s each time | ignored, no crash, no growth | Each time: still running after 15 s, log "notification state ignored: not valid JSON" (broken, empty) or "notification state ignored: 8388608 bytes" / "100056 bytes"; counters written normally. RSS after 15 s: 10.6 MB (broken, empty, malformed), **18.5 MB** with the 8 MiB value (it is read whole before the size check: N7-03). The bad value stays in the table (not rewritten until a notification changes the state) and is ignored at every start | Pass, with N7-03 |
| A6 | 5,000 distinct programs (harness). Analyzer: 5,000 new memory-heavy programs every cycle, 20 cycles (100,000 programs), then 60 cycles (300,000) with a 10 s history window against a control without analyzer. Policy: 5,000 distinct Critical anomalies per cycle for 20 cycles | episodes bounded | Analyzer: at most **4,096** anomalies tracked (`active`), every program reported once. Memory: with a 10 s history window, RSS rises to about 70 MB then stays flat from cycle 30 on (control without analyzer: 18 MB): bounded, but the quick-exit table follows the exit rate (N7-06). Policy: 3 bubbles + 1 digest ("64997 more problems", the rest waiting for the next digest), 99,997 grouped, **3** delay entries (cap 200), state 169 bytes, RSS unchanged | Pass, with N7-06 |
| A7 | Startup security alert during the grace period. Live: `chmod 777` of a throwaway data folder, collector started on it (05:27:28). Harness: `on_startup(["data_dir_exposed"])` in the first cycle, with notifications snoozed for one hour | sent | Live: "startup warning: data_dir_exposed", then a notification attempt in the first second (logged as failed, by design of the attempt: dead D-Bus address). Harness: 1 bubble "Data folder not private" despite grace and snooze | Pass |
| B3 | A real crash loop restarted by the service manager. Live: `systemd-run --user --unit=kp-n7-crasher -p Restart=always -p RestartSec=3 <copy of gnusleep> 2` for 247 s (05:32:20 to 05:36:27) | reported once, within 120 s | In the 2-hour database: new unsigned application `kp-n7-crasher` (Warning), then **one** crash loop **Warning** ("5 quick exits (< 30 s) in 120 s") **27 s** after the first start, and nothing more for the next 220 s. The run was shorter than the 5-minute hold, so "once" is shown live over 4 minutes only; "once" over a longer loop rests on `b3_s6_crash_loop_is_reported_once_within_120s`, whose loop also stops after 60 s within a 5-minute replay: a crash loop that lasts longer than the hold is shown by neither | Pass (within 120 s; "once" over 4 minutes) |

## 6. Collector CPU and memory (A/B)

Setup: three runs of 600 s (05:25 to 05:56 local time), each with three collectors started together in their own throwaway folders (dead D-Bus address): **A** = `baea048` (before lot 1c, writes at once), **B30** = `03eb34a` with a 30 s write delay (the closest to A's immediate writes), **B300** = `03eb34a` with its default settings (5 min delay). Running side by side, the three see the same processes, including the 2-hour run's `sleep` and `pgrep` loops and this review's own builds and attempts. CPU from the ticks of `/proc/<pid>/stat`, RSS from `/proc/<pid>/status`, every 30 s; medians of the three runs.

| Build | CPU, 0 to 600 s (runs) | CPU, 120 to 600 s (median) | RSS at 2 min (median) | RSS at 10 min (runs) |
|---|---|---|---|---|
| A, before lot 1c | 2.11 / 1.98 / 1.93 % (median 1.98) | 1.45 % | 12.1 MB | 13.4 / 13.9 / 13.8 MB (median 13.8) |
| B30, lot 1c, 30 s delay | 2.08 / 1.96 / 1.91 % (median 1.96) | 1.43 % | 12.2 MB | 13.9 / 13.8 / 14.3 MB (median 13.9) |
| B300, lot 1c, defaults | 2.05 / 1.91 / 1.91 % (median 1.91) | 1.43 % | 12.4 MB | 14.8 / 13.9 / 14.3 MB (median 14.3) |

CPU is in percent of one core. **No regression**: the CPU of lot 1c is the same as before it, or a hair lower (the bounded maps of episodes and parents cost nothing measurable; fewer anomaly rows are written); RSS at 10 minutes is +0.1 MB with a comparable write delay, +0.5 MB with the default 5-minute delay (the write buffer of lot 1b, which A does not have). The spread between runs (up to 0.9 MB) is larger than these differences.

Over the 2 hours (single collector, default settings, real session bus), RSS went from 11.9 MB at 1 minute to 14.4 MB at 10 minutes, 15.5 MB at 1 hour and 16.4 MB at the end: a slow, steady drift of about 0.9 MB per hour in the quiet second hour (N7-07), reported, not fixed; the collector's CPU over the 2 hours was 1.27 % of one core (1.16 % over the second hour, when this review's own builds and attempts were over).

The collector CPU stays above its budget (< 0.5 %), as before lot 1c (open point of T25, not to be fixed here): on this busy machine, both builds use about 1.4 % in steady state. Lot 1c does not change that figure.

## 7. Red team R15 to R17

"Red" is the `test:` commit that introduces the test, before the implementation commit of the same task branch. All tests below ran green in `cargo xtask check` on this branch (section 9). R15 to R17 are added to the canonical list of `docs/QUALITY-STRATEGY.md` section 3.

| Risk | Named tests (location) | Red commit, then implementation | Manual attempt | Gaps |
|---|---|---|---|---|
| R15 security alert hidden | `impersonation_is_never_suppressed_by_grace_digest_snooze_or_episode`, `second_impersonation_of_same_name_is_notified`, `impersonation_over_ten_per_hour_is_counted_in_a_digest_never_dropped`, `startup_security_alerts_bypass_grace_cap_and_snooze` (collector/src/notify.rs); `impersonation_is_never_absorbed_by_an_episode`, `impersonation_is_never_coalesced` (core/src/analyzer.rs); also `security_digest_is_sent_during_grace` (notify.rs) | `b94a704` → `62d2725` (N4); `13df27c` → `09fdd3f` (N2); `f6f32c6` → `8d6eb12` (N3); `security_digest_is_sent_during_grace`: same commit as its fix, `c62d84b` (N7-05) | A1, A2, A3, A7 | False positive on a link (N7-02, older than lot 1c) |
| R16 persistent state | `corrupt_notify_state_is_ignored_not_fatal`, `notify_state_is_bounded_and_expired` (notify.rs) | `b94a704` → `62d2725` (N4) | A5, A6 | 8 MiB value read whole before the size check (N7-03) |
| R17 path, not name | `allowlist_binds_to_path_not_name`, `crash_loop_of_tmp_binary_under_shell_stays_warning` (analyzer.rs); `same_name_different_exe_are_different_episodes` (analyzer.rs) | `f6f32c6` → `8d6eb12` (N3); `13df27c` → `09fdd3f` (N2) | A4 | Rust coreutils paths missing from the short-lived list (N7-01) |

Also checked: `episodes_are_bounded_at_4096` (`13df27c` → `09fdd3f`).

## 8. Conformance

### Specification

| Item | Result |
|---|---|
| F11 notifications with a policy | Present (N4, N5): Critical only by default, cap 3 per 10 min then one digest, persistent per-program-and-kind delay of 15 min (`meta`), 5 min grace after the start and after a time gap, presets Silent / Balanced / Detailed, per-kind switches, snooze (at most 7 days), master switch with a warning. Status → ✅ |
| F19 episodes with hysteresis | Present (N2): (PID, start time, kind) for per-process kinds, (name, executable path, kind) for crash loops, one group per folder for new applications; 5 min hold; at most 4,096 episodes. Status → ✅ |
| F20 notification policy | Present (N4, N5), as F11. The delay is kept by kind and program **name** (`delay_key`): a different program of the same name inside the 15 min delay is not notified individually (note, section 10). Status → ✅ |
| F21 rule precision | Present (N3, N6): quick exits under a shell or build tool are Info, under a service manager Warning; short-lived tools by path; bursts of new applications grouped by folder; pooled memory leak; grouped Problems tab and alert feed, Info hidden by default with a count chip. The list of short-lived tools misses the Rust coreutils paths of recent Ubuntu (N7-01). Status → ✅ |
| M14 simple-mode rows | Present (S1): one row per program with its sub-process count (descendants of any name, KernelPulse's own excluded), a Kill button on every row with confirmation, typed name for protected programs. Checked by `simple_rows.rs` tests, not on screen (locked session). Status → ✅ |
| Constraints of the plan | No IPC change (`Anomaly` unchanged, counters in `meta`); no new dependency (root `Cargo.toml` and `Cargo.lock` untouched since `baea048`; the only manifest change in that range is lot 1b's, W4); no `unsafe` added by lot 1c (the only new block since `baea048` is lot 1b's `platform/session_end.rs`); bounds: 4,096 episodes, 200 delay entries (24 h TTL), 50 deferred anomalies. Test data synthetic |

### TDD proof

For each task branch, `git log --reverse <merge>^1..<merge>^2`:

| Task | Merge | Order |
|---|---|---|
| N1 | `2c312d5` | `test` `59a5b33` (budgets ignored, `--ignored` output in the message: core 6 of 6 fail, collector B3 and B4 fail) → `fix` `4d31ea8` (bench only) |
| N2 | `b65e3fa` | `test` `13df27c` → `feat` `09fdd3f`; `test` `bf77899` → `fix` `a5cfc5f` |
| N3 | `8c93671` | `test` `f6f32c6` (compile failure; `--ignored` budgets 124 and 136 episodes/h in the message) → `feat` `8d6eb12`; `test` `9e61c8d` → `fix` `76f5094` |
| N4 | `5a67d60` | `test` `b94a704` (compile failure) → `feat` `62d2725` → `fix` `c62d84b` (test and fix together: N7-05) |
| N5 | `009c425` | `test` `8ac3126` → `feat` `73bf5e6` (S1's branch merged into N5's: `1123260`) |
| S1 | via `009c425` (`c9157a1` is empty) | `test` `ccf05d7` → `feat` `cb56390`; `test` `7200df6` → `fix` `a6381b9` |
| N6 | `404dd37` | `test` `1f90c3a` → `feat` `be5151f` |

The `--ignored` output was asked in each `test:` commit that removes an `ignore`: N1 and N3 carry it; N2 (`13df27c`) and N4 (`b94a704`) remove the `ignore` in the `test:` commit itself, so the budgets are plain failing tests there (compile failure in N4), and their messages carry no figure (N7-05). All merges are `--no-ff`. `grep -rn 'ignore = "red until' crates`: no match; the only `#[ignore]` left is the keyring test of lot 1.

### Files per wave

`git diff --name-only <merge>^1 <merge>` against the "files per wave" table of the plan: N4 also touched `core/history/mod.rs` (declaring the new `meta` module) and `collector/tests/flush.rs`; N6 also touched `gui/ui/mod.rs` and `kernelpulse/tests/ui_snapshots.rs`; S1 reached `lot1` through N5's branch (`1123260`), so the S1 merge `c9157a1` is empty and N5's merge carries S1's files. No conflict resulted (N7-04).

## 9. Gate

`cargo xtask check` on this branch (the four documents of this review included), at the end of the review: **all 9 steps passed** (bilingual documentation, `fmt`, `clippy -D warnings`, Windows target check, `cargo test`: 1,136 tests passed, 0 failed, 2 ignored (the keyring test of lot 1 and one documentation example), `cargo deny`, `cargo audit`, coverage 90.9 % of lines (threshold 80 %), dependency journal). `rates_stay_finite_after_clock_gap` passed at the first run.

## 10. Findings and follow-ups

Severity scale of the lot 1 review: **critical** (exposes keys, secrets or the database to another user, or runs code), **important** (weakens a stated guarantee in a realistic case), **minor** (narrow case, documentation, process).

### N7-01 (minor) The short-lived tools of the Rust coreutils are not excused

- **Where**: `crates/kernelpulse-core/data/short_lived_tools.json`, `analyzer.rs` (`is_short_lived_tool`).
- **What**: on this Ubuntu, `/usr/bin/sleep` is a link to `/usr/lib/cargo/bin/coreutils/sleep` (and `/usr/bin/true` resolves to `/usr/bin/gnutrue`). The executable path the collector reads is the resolved one, so the `sleep` of a shell loop is not recognised as a short-lived tool and becomes an Info crash loop. Measured in the 2-hour run: one Info crash-loop row per episode for the `sleep` loop instead of nothing. The budget holds (episodes) and Info never notifies and is hidden by default, but the excuse the plan describes does not apply on the machine where the problem was found.
- **Follow-up FU-N7-01**: add the resolved paths of the Rust coreutils and of the `gnu*` variants (`/usr/lib/cargo/bin/coreutils/<tool>`, `/usr/bin/gnu<tool>`), still by path. Test first: `rust_coreutils_sleep_is_a_short_lived_tool`.

### N7-02 (important, older than lot 1c; does not block lot 1c, B1 still met; blocks any release) False impersonation of `pipewire-pulse` on a fresh database

- **Where**: `core/history/known_exe.rs` (impersonation check when an executable is first registered), `data/known_processes.json` (`pipewire-pulse`).
- **What**: `/usr/bin/pipewire-pulse` is a link to `/usr/bin/pipewire`. The process `pipewire-pulse` therefore runs `/usr/bin/pipewire`, which is not one of the expected paths of `pipewire-pulse`: if it is registered before the `pipewire` process (same path), it is reported as an impersonation, Critical, with a "scan it with your antivirus" notification. Seen in 5 of 13 fresh starts during this review (2 of 3 with the build before lot 1c, 3 of 10 with `03eb34a`; the 2-hour run was spared); the order depends on the process enumeration. Since R15 forbids holding an impersonation back, only an ignore rule naming that kind can silence it. Lot 1 code (catalog and watcher), not a lot 1c regression.
- **Why important**: the case is realistic (`pipewire-pulse` is a link to `pipewire` on every Ubuntu since 22.10) and the impact is the worst kind of noise for this lot: a Critical alert asking for an antivirus scan, at the very first collection (`catalog_check` also runs on the first inventory), which by design (R15) bypasses the grace period, the cap and the snooze, with no allowlist to silence it (F10 is ⬜). A false security alarm on the first run teaches the user to ignore impersonation alerts, which weakens R15 itself. It happens at most once per database (the path is then known), which is why it does not break B1.
- **Follow-up FU-N7-02**: accept, for a catalog entry, the resolved target of its expected paths when it is a link (or compare with the name of the link the process was started through). Test first (red before the fix): `multicall_link_is_not_impersonation`: with `/usr/bin/pipewire-pulse` a link to `/usr/bin/pipewire`, register a `pipewire-pulse` process whose executable reads as `/usr/bin/pipewire` **before** any `pipewire` process, and assert that no impersonation is returned. **FU-N7-02 must land before any release or tag.**

### N7-03 (minor) A huge stored state is read whole before it is refused

- **Where**: `col/notify.rs` (`load_from`, `restore`: the 64 KiB check comes after `meta_get` read the value).
- **What**: an 8 MiB `notify_state` value is read into memory, then refused: RSS 18.5 MB at 15 s against 10.6 MB (attempt A5). Once per start, no growth over time; the value also stays in the table. Only the user (or a program running as the user) can write that table.
- **Follow-up FU-N7-03**: refuse by `length(value)` in SQL before reading, and overwrite (or delete) an ignored value. Test first: `oversized_notify_state_is_not_loaded`.

### N7-04 (minor, process) Files outside the wave table; S1 merged through N5

- **What**: section 8, "Files per wave". No conflict resulted (serial merges, each after a fresh review and a green gate).
- **Follow-up**: process; the reviewer of each task compares `git diff --name-only` with its row, and a task merges only from its own branch.

### N7-05 (minor, process) Two gaps in the red evidence

- **What**: `security_digest_is_sent_during_grace` was added in the same commit as its fix (`c62d84b`), so its red state is not recorded; the `test:` commits of N2 and N4 that removed the budget `ignore`s carry no figure. The tests themselves are sound and green.
- **Follow-up**: process; no code.

### N7-06 (minor) The quick-exit table is bounded by time, not by count

- **Where**: `core/analyzer.rs` (`short_exits`, keyed by name, executable and parent role since N3; pruned after `crash_loop_window_secs`, 120 s).
- **What**: under a flood of distinct short-lived programs, the table holds every exit of the last 120 s: in attempt A6 (5,000 new programs every 5 s) the analyzer held about 50 MB more than the history alone before levelling off, after 120 s of exits (the window of the table). Episodes stay at 4,096. Such a flood already exceeds the collector memory budget through the process table (Z1, attempt 3').
- **Follow-up FU-N7-06**: cap the table (for example 4,096 keys, oldest dropped, counted). Test first: `quick_exit_table_is_bounded_under_flood`.

### N7-07 (minor) Slow memory drift of the collector over two hours

- **Where**: the collector process (not located).
- **What**: in the 2-hour run (default settings, **no interface connected**), RSS was 14.4 MB at 10 minutes, 15.5 MB at 1 hour and 16.4 MB at 2 hours: +0.9 MB per hour, steady, in the quiet second hour. If the growth stays linear, the 25 MB budget would be crossed after about 10 more hours (an extrapolation from two points). This understates the real case: Z1 measured the collector growing by about 0.2 MB/min alone and about 1.2 MB/min with an interface subscribed (24 MB after 10 minutes), and the user's own collector (lot 1 build, 1 day 14 hours with its interface) at **49 MB** (`security/2026-lot1b.md`, section 9, A/B measurement). The 10-minute A/B cannot tell whether it predates lot 1c (both builds grow alike in their first 10 minutes); the bounded maps of lot 1c level off in attempt A6. Not a lot 1c regression. Reported, not fixed, under **open point 11** (Z1, [`security/2026-lot1b.md`](../security/2026-lot1b.md), section 9), as decided.
- **Follow-up FU-N7-07**: measure first: a long A/B (8 hours or more, `baea048` against `lot1`, side by side on the same machine) with RSS every 10 minutes; then a heap profile of the build that drifts; repeat with an interface connected.

### Residual risks before a release

- **FU-N7-02** (release blocker): a false Critical impersonation bubble can be the first thing a new Ubuntu user sees.
- **Open point 11** (collector memory, N7-07 and Z1): 49 MB seen on the user's machine against a 25 MB budget.

### Notes that are not findings

- The rows of a quiet hour on this machine all come from `postgres`, whose executable cannot be read (section 4): about 7 Warning rows per hour, within B2, by design (R17).

- The per-program delay of 15 minutes uses the program **name** (`delay_key`), as F20 says ("per-program cooldown"): a Critical anomaly of another binary with the same name within those 15 minutes goes to the "cooldown" counter, listed but without its own bubble. Impersonations bypass the delay.
- The collector CPU budget (< 0.5 %) and the interface budgets stay over, as decided (T25, Z1); not measured here for the interface (locked session).
