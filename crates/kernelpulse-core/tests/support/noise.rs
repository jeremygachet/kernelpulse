//! Noise replay bench: deterministic synthetic scenarios and their replay through the analyzer.
//!
//! Shared by `kernelpulse-core/tests/noise_replay.rs` (analyzer part: episodes, rows per day)
//! and `kernelpulse-collector/tests/noise_replay.rs` (notification part) with `#[path]`.
//! Everything is synthetic: no real command line, path or host data. The generators use no
//! clock and no randomness source, so two calls give the same scenario.
#![allow(dead_code)]

use kernelpulse_core::analyzer::{Analyzer, Anomaly, Severity};
use kernelpulse_core::config::Settings;
use kernelpulse_core::history::History;
use kernelpulse_core::identity::Signature;
use kernelpulse_core::model::{ProcInfo, ProcState, Snapshot, SystemStats};

/// Unix time of the first sample of every scenario.
pub const BASE: f64 = 1_700_000_000.0;
pub const MEM_TOTAL: u64 = 16 << 30;
const GIB: u64 = 1 << 30;
const MIB: u64 = 1 << 20;
const HOUR: f64 = 3600.0;

/// One sampling cycle: what the sampler sees, plus the anomalies raised outside the analyzer
/// rules (executable watcher: new application, impersonation).
#[derive(Debug, Clone, PartialEq)]
pub struct Cycle {
    pub snapshot: Snapshot,
    pub external: Vec<Anomaly>,
}

/// A synthetic run of the collector.
#[derive(Debug, Clone, PartialEq)]
pub struct Scenario {
    /// Short identifier: `S1` .. `S8`.
    pub id: &'static str,
    pub title: &'static str,
    /// Time between two samples (s).
    pub interval_secs: f64,
    /// Observed duration (s), without the time the machine slept.
    pub active_secs: f64,
    pub cycles: Vec<Cycle>,
}

/// The anomalies one cycle made new, as the collector would persist and notify them.
#[derive(Debug, Clone, PartialEq)]
pub struct CycleOutcome {
    pub ts: f64,
    pub fresh: Vec<Anomaly>,
}

/// Measured noise of one scenario.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub id: &'static str,
    pub active_secs: f64,
    /// Anomaly episodes started (before the episode rework, every new anomaly).
    pub episodes: usize,
    /// Rows written to the anomaly table (one per new anomaly).
    pub rows: usize,
    /// Desktop notifications sent (0 when only the analyzer part is measured).
    pub notifications: usize,
}

impl Report {
    pub fn new(scenario: &Scenario, outcomes: &[CycleOutcome], notifications: usize) -> Self {
        let rows: usize = outcomes.iter().map(|o| o.fresh.len()).sum();
        Self {
            id: scenario.id,
            active_secs: scenario.active_secs,
            episodes: rows,
            rows,
            notifications,
        }
    }

    pub fn episodes_per_hour(&self) -> f64 {
        self.episodes as f64 * HOUR / self.active_secs
    }

    pub fn rows_per_day(&self) -> f64 {
        self.rows as f64 * 24.0 * HOUR / self.active_secs
    }

    pub fn notifications_per_hour(&self) -> f64 {
        self.notifications as f64 * HOUR / self.active_secs
    }
}

/// Every scenario, in order S1 .. S8.
pub fn all() -> Vec<Scenario> {
    vec![
        s1_shell_loop(),
        s2_compile_burst(),
        s3_worker_pool(),
        s4_browser_helpers(),
        s5_suspend_resume(),
        s6_crash_loop(),
        s7_impersonation(),
        s8_quiet_machine(),
    ]
}

/// Replays a scenario through the history and the analyzer, like the collector's cycle.
pub fn replay(scenario: &Scenario) -> Vec<CycleOutcome> {
    let cfg = Settings::default();
    let mut history = History::new(600.0);
    history.set_expected_interval(scenario.interval_secs);
    let mut analyzer = Analyzer::new();
    let mut out = Vec::with_capacity(scenario.cycles.len());
    for cycle in &scenario.cycles {
        let events = history.push(&cycle.snapshot);
        let mut fresh = analyzer.run(&history, &events, MEM_TOTAL, &cfg);
        fresh.extend(analyzer.admit(&history, &cfg, cycle.external.clone()));
        // The analyzer walks hash maps: the order inside one cycle is not stable.
        fresh.sort_by(|a, b| (&a.name, a.pid).cmp(&(&b.name, b.pid)));
        out.push(CycleOutcome {
            ts: cycle.snapshot.system.ts,
            fresh,
        });
    }
    out
}

/// Anomaly count by severity over a replay.
pub fn count_severity(outcomes: &[CycleOutcome], severity: Severity) -> usize {
    outcomes
        .iter()
        .flat_map(|o| &o.fresh)
        .filter(|a| a.severity == severity)
        .count()
}

// ---------------------------------------------------------------------------------------------
// Building blocks
// ---------------------------------------------------------------------------------------------

fn proc(pid: u32, ppid: u32, name: &str, exe: &str, start: f64) -> ProcInfo {
    ProcInfo {
        pid,
        ppid: Some(ppid),
        name: name.to_string(),
        exe: Some(exe.to_string()),
        cmd: vec![name.to_string()],
        user: Some("user".to_string()),
        state: ProcState::Sleeping,
        cpu: 0.3,
        mem: 20 * MIB,
        vmem: 100 * MIB,
        threads: Some(1),
        read_bps: 0.0,
        write_bps: 0.0,
        start_time: start as u64,
        run_time: 0,
        nice: Some(0),
    }
}

/// Always-present processes of a calm desktop.
fn base_processes() -> Vec<ProcInfo> {
    vec![
        proc(1, 0, "systemd", "/usr/lib/systemd/systemd", BASE - 86_400.0),
        proc(500, 1, "bash", "/usr/bin/bash", BASE - 3_600.0),
        proc(
            900,
            1,
            "firefox",
            "/usr/lib/firefox/firefox",
            BASE - 3_600.0,
        ),
    ]
}

fn snapshot(ts: f64, processes: Vec<ProcInfo>) -> Snapshot {
    let mem_used: u64 = processes.iter().map(|p| p.mem).sum();
    Snapshot {
        extras: Default::default(),
        system: SystemStats {
            ts,
            cpu_total: 4.0,
            mem_total: MEM_TOTAL,
            mem_used,
            proc_count: processes.len(),
            ..Default::default()
        },
        processes,
    }
}

fn cycle(ts: f64, processes: Vec<ProcInfo>) -> Cycle {
    Cycle {
        snapshot: snapshot(ts, processes),
        external: Vec::new(),
    }
}

fn hour_scenario(
    id: &'static str,
    title: &'static str,
    mut at: impl FnMut(usize, f64) -> Cycle,
) -> Scenario {
    let interval = 5.0;
    let n = (HOUR / interval) as usize;
    Scenario {
        id,
        title,
        interval_secs: interval,
        active_secs: HOUR,
        cycles: (0..n).map(|i| at(i, BASE + i as f64 * interval)).collect(),
    }
}

// ---------------------------------------------------------------------------------------------
// Scenarios
// ---------------------------------------------------------------------------------------------

/// S1: a shell loop that runs `sleep 5` and `pgrep` every cycle, for one hour.
pub fn s1_shell_loop() -> Scenario {
    hour_scenario("S1", "shell loop (sleep, pgrep)", |i, ts| {
        let mut procs = base_processes();
        let pid = 10_000 + 2 * i as u32;
        procs.push(proc(pid, 500, "sleep", "/usr/bin/sleep", ts));
        procs.push(proc(pid + 1, 500, "pgrep", "/usr/bin/pgrep", ts));
        cycle(ts, procs)
    })
}

/// S2: a ten-minute compile burst (short-lived compilers, a new executable per cycle in one
/// folder) followed by fifty quiet minutes.
pub fn s2_compile_burst() -> Scenario {
    hour_scenario("S2", "compile burst", |i, ts| {
        let mut procs = base_processes();
        let mut external = Vec::new();
        if i < 120 {
            let pid = 20_000 + 8 * i as u32;
            for (k, name) in ["cc1", "as", "ld", "rustc"].into_iter().enumerate() {
                let exe = format!("/usr/bin/{name}");
                procs.push(proc(pid + k as u32, 500, name, &exe, ts));
            }
            let tool = format!("build-script-{i:04}");
            let tool_exe = format!("/home/user/project/target/debug/deps/{tool}");
            let tool_pid = pid + 4;
            procs.push(proc(tool_pid, 500, &tool, &tool_exe, ts));
            external.push(Anomaly::new_application(
                tool_pid,
                &tool,
                &Signature::Unsigned,
                ts,
            ));
        }
        Cycle {
            snapshot: snapshot(ts, procs),
            external,
        }
    })
}

/// S3: a database with a pool of eight workers whose memory rises and falls around the
/// "large memory use" threshold (period 2 minutes, phases spread over the workers).
pub fn s3_worker_pool() -> Scenario {
    const PERIOD: usize = 24;
    hour_scenario("S3", "worker pool with fluctuating memory", |i, ts| {
        let mut procs = base_processes();
        procs.push(proc(
            700,
            1,
            "postmaster",
            "/usr/lib/postgresql/16/bin/postgres",
            BASE - 3_600.0,
        ));
        for w in 0..8usize {
            let phase = (i + 3 * w) % PERIOD;
            // Triangle wave in 0.0 ..= 1.0.
            let half = PERIOD / 2;
            let tri = if phase <= half {
                phase as f64 / half as f64
            } else {
                (PERIOD - phase) as f64 / half as f64
            };
            let mut p = proc(
                701 + w as u32,
                700,
                "postgres",
                "/usr/lib/postgresql/16/bin/postgres",
                BASE - 3_600.0,
            );
            p.mem = GIB + (tri * 4.5 * GIB as f64) as u64;
            procs.push(p);
        }
        cycle(ts, procs)
    })
}

/// S4: a browser whose helper processes (one "Web Content", one "Isolated Web Co") start and
/// stop every twenty seconds.
pub fn s4_browser_helpers() -> Scenario {
    hour_scenario("S4", "browser helper processes", |i, ts| {
        let mut procs = base_processes();
        for (k, (name, offset)) in [("Web Content", 0usize), ("Isolated Web Co", 2)]
            .into_iter()
            .enumerate()
        {
            // A helper lives three cycles out of four; each incarnation has its own PID.
            let j = i + offset;
            if j % 4 < 3 {
                let pid = 30_000 + 1_000 * k as u32 + (j / 4) as u32;
                let start = BASE + (j / 4 * 4) as f64 * 5.0 - offset as f64 * 5.0;
                procs.push(proc(pid, 900, name, "/usr/lib/firefox/firefox", start));
            }
        }
        cycle(ts, procs)
    })
}

/// S5: a calm hour with one minute of heavy CPU, then the machine sleeps for three hours and
/// resumes (a time gap in the samples).
pub fn s5_suspend_resume() -> Scenario {
    const SLEPT: f64 = 3.0 * HOUR;
    hour_scenario("S5", "suspend and resume", |i, ts| {
        let mut procs = base_processes();
        if (60..72).contains(&i) {
            let mut p = proc(1_200, 500, "rustc", "/usr/bin/rustc", BASE + 300.0);
            p.cpu = 100.0;
            p.state = ProcState::Running;
            procs.push(p);
        }
        let ts = if i >= 240 { ts + SLEPT } else { ts };
        cycle(ts, procs)
    })
}

/// S6: a real crash loop: a service manager restarts a daemon eight times in sixty seconds
/// (each run lasts about seven seconds), then the ninth run stays up. Sampled every second for
/// five minutes.
pub fn s6_crash_loop() -> Scenario {
    let interval = 1.0;
    let n = 300usize;
    let start_of = |k: usize| (k as f64 * 7.5).round();
    let cycles = (0..n)
        .map(|i| {
            let t = i as f64;
            let ts = BASE + t;
            let k = (0..=8).rev().find(|&k| start_of(k) <= t).unwrap_or(0);
            let mut procs = base_processes();
            procs.push(proc(
                2_000 + k as u32,
                1,
                "mydaemon",
                "/opt/mydaemon/bin/mydaemon",
                BASE + start_of(k),
            ));
            cycle(ts, procs)
        })
        .collect();
    Scenario {
        id: "S6",
        title: "real crash loop under a service manager",
        interval_secs: interval,
        active_secs: n as f64 * interval,
        cycles,
    }
}

/// S7: an impersonation of a system program at minute 10, and a second one of the same name
/// (another process) five minutes later.
pub fn s7_impersonation() -> Scenario {
    hour_scenario("S7", "critical impersonation", |i, ts| {
        let mut procs = base_processes();
        let mut external = Vec::new();
        let exe = "/tmp/.cache/svchost.exe";
        if (120..150).contains(&i) {
            procs.push(proc(3_000, 500, "svchost.exe", exe, BASE + 600.0));
        }
        if i >= 180 {
            procs.push(proc(3_001, 500, "svchost.exe", exe, BASE + 900.0));
        }
        if i == 120 {
            external.push(Anomaly::impersonation(
                3_000,
                "svchost.exe",
                "svchost.exe",
                ts,
            ));
        }
        if i == 180 {
            external.push(Anomaly::impersonation(
                3_001,
                "svchost.exe",
                "svchost.exe",
                ts,
            ));
        }
        Cycle {
            snapshot: snapshot(ts, procs),
            external,
        }
    })
}

/// S8: a calm machine, nothing happens for an hour.
pub fn s8_quiet_machine() -> Scenario {
    hour_scenario("S8", "quiet machine", |_, ts| cycle(ts, base_processes()))
}
