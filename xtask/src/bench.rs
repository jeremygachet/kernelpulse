//! `cargo xtask bench`: resource benchmark of the collector and the interface.
//!
//! Launches the target binary, samples the process tree (CPU, resident memory, bytes written,
//! WAL included) through sysinfo, writes `<target dir>/bench/<target>-<date>.json` and compares the
//! result to the budgets of the specification (exit code != 0 on overrun unless `--no-gate`).
//!
//! The write rate counts only the bytes written after the first sample, so start-up writes do not
//! inflate it; it is only meaningful over a long window (use `--secs 300` or more).
//!
//! CPU percentages are expressed in percent of one core, as reported by sysinfo.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

const MB: f64 = 1024.0 * 1024.0;
const SECS_PER_DAY: f64 = 86_400.0;

/// One measurement of the benchmarked process tree.
///
/// Not to be confused with `ProcSample` of `core::history`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BenchSample {
    /// Seconds since the launch of the target.
    pub ts: f64,
    /// CPU usage in percent of one core, over the last interval.
    pub cpu_pct: f32,
    pub rss_bytes: u64,
    /// Cumulative bytes written to disk since the launch (includes the SQLite WAL).
    pub written_bytes: u64,
}

/// Summary of a run, serialized to `target/bench/<target>-<date>.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct BenchReport {
    pub avg_cpu_pct: f32,
    pub p95_cpu_pct: f32,
    pub max_rss_mb: f64,
    pub disk_write_mb_per_day: f64,
    pub samples: usize,
}

impl BenchReport {
    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "avg_cpu_pct": self.avg_cpu_pct,
            "p95_cpu_pct": self.p95_cpu_pct,
            "max_rss_mb": self.max_rss_mb,
            "disk_write_mb_per_day": self.disk_write_mb_per_day,
            "samples": self.samples,
        })
    }
}

/// What is benchmarked; selects the budgets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Collector,
    Gui,
}

impl Target {
    fn name(self) -> &'static str {
        match self {
            Target::Collector => "collector",
            Target::Gui => "gui",
        }
    }

    fn package(self) -> &'static str {
        match self {
            Target::Collector => "kernelpulse-collector",
            Target::Gui => "kernelpulse",
        }
    }
}

/// Resource budgets (section L of the specification). `None` means "not budgeted".
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Budget {
    pub max_avg_cpu_pct: f32,
    pub max_rss_mb: f64,
    pub max_write_mb_per_day: Option<f64>,
}

pub fn budget_for(target: Target) -> Budget {
    match target {
        Target::Collector => Budget {
            max_avg_cpu_pct: 0.5,
            max_rss_mb: 25.0,
            max_write_mb_per_day: Some(520.0),
        },
        Target::Gui => Budget {
            max_avg_cpu_pct: 2.0,
            max_rss_mb: 80.0,
            max_write_mb_per_day: None,
        },
    }
}

/// Returns one message per exceeded budget (empty when the report is within budget).
pub fn check_budget(report: &BenchReport, budget: &Budget) -> Vec<String> {
    let mut failures = Vec::new();
    if report.avg_cpu_pct >= budget.max_avg_cpu_pct {
        failures.push(format!(
            "average CPU {:.2} % exceeds the budget of {:.2} %",
            report.avg_cpu_pct, budget.max_avg_cpu_pct
        ));
    }
    if report.max_rss_mb >= budget.max_rss_mb {
        failures.push(format!(
            "peak RSS {:.1} MB exceeds the budget of {:.1} MB",
            report.max_rss_mb, budget.max_rss_mb
        ));
    }
    if let Some(max) = budget.max_write_mb_per_day
        && report.disk_write_mb_per_day >= max
    {
        failures.push(format!(
            "disk writes {:.1} MB/day exceed the budget of {:.1} MB/day",
            report.disk_write_mb_per_day, max
        ));
    }
    failures
}

/// Pure summary of a run. The p95 is the nearest-rank percentile.
///
/// The write rate extrapolates only what was written *after the first sample* (the warm-up):
/// one-off start-up writes (database file, schema, WAL creation) would otherwise be multiplied by
/// the number of windows in a day. The figure is therefore only meaningful over a long window
/// (several minutes); on a short run it is dominated by counter granularity and by buffered
/// writes that the OS has not flushed yet. `_secs` is kept for API compatibility: the window is
/// taken from the sample timestamps.
pub fn summarize(samples: &[BenchSample], _secs: f64) -> BenchReport {
    if samples.is_empty() {
        return BenchReport {
            avg_cpu_pct: 0.0,
            p95_cpu_pct: 0.0,
            max_rss_mb: 0.0,
            disk_write_mb_per_day: 0.0,
            samples: 0,
        };
    }
    let n = samples.len();
    let avg = samples.iter().map(|s| f64::from(s.cpu_pct)).sum::<f64>() / n as f64;
    let mut cpu: Vec<f32> = samples.iter().map(|s| s.cpu_pct).collect();
    cpu.sort_by(f32::total_cmp);
    let rank = ((0.95 * n as f64).ceil() as usize).clamp(1, n);
    let max_rss = samples.iter().map(|s| s.rss_bytes).max().unwrap_or(0);
    // The counter is cumulative since the launch: the baseline is the first sample's value.
    let baseline = samples.first().map_or(0, |s| s.written_bytes);
    let written = samples.iter().map(|s| s.written_bytes).max().unwrap_or(0);
    let window = samples.last().map_or(0.0, |s| s.ts) - samples.first().map_or(0.0, |s| s.ts);
    let per_day = if window > 0.0 {
        written.saturating_sub(baseline) as f64 / MB / window * SECS_PER_DAY
    } else {
        0.0
    };
    BenchReport {
        avg_cpu_pct: avg as f32,
        p95_cpu_pct: cpu[rank - 1],
        max_rss_mb: max_rss as f64 / MB,
        disk_write_mb_per_day: per_day,
        samples: n,
    }
}

/// Seconds covered by the samples (timestamp of the last one); the write rate is extrapolated
/// from this, not from the requested duration.
pub fn elapsed_secs(samples: &[BenchSample]) -> f64 {
    samples.last().map_or(0.0, |s| s.ts)
}

/// True when the target died early: fewer samples than the `secs` window holds, tolerating one
/// missed tick (timing jitter).
pub fn exited_early(samples: usize, secs: u64, interval_ms: u64) -> bool {
    let ticks = (secs * 1000).checked_div(interval_ms).unwrap_or(0) as usize;
    samples + 1 < ticks
}

/// Virtual display servers started by `xvfb-run`; they are infrastructure, not the target, so
/// they are left out of the measured totals.
pub fn is_display_server(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("xvfb") || n == "xorg"
}

/// Totals over `root` and all its descendants (the interface may run under `xvfb-run`).
fn tree_totals(sys: &System, root: Pid) -> (f32, u64, u64) {
    let mut members: HashSet<Pid> = HashSet::from([root]);
    loop {
        let before = members.len();
        for (pid, p) in sys.processes() {
            if p.parent().is_some_and(|parent| members.contains(&parent)) {
                members.insert(*pid);
            }
        }
        if members.len() == before {
            break;
        }
    }
    let mut cpu = 0.0;
    let (mut rss, mut written) = (0, 0);
    for pid in &members {
        if let Some(p) = sys.process(*pid) {
            // On Linux sysinfo lists each thread as an entry carrying the whole process totals;
            // counting them would multiply RSS and CPU by the thread count.
            if p.thread_kind().is_some() || is_display_server(&p.name().to_string_lossy()) {
                continue;
            }
            cpu += p.cpu_usage();
            rss += p.memory();
            written += p.disk_usage().total_written_bytes;
        }
    }
    (cpu, rss, written)
}

/// Launches `program` and samples it every `interval_ms` for `secs` seconds (fewer samples if
/// it exits earlier). The process is killed at the end.
#[allow(dead_code)] // the benchmark itself passes an environment; `xtask/tests/bench.rs` calls this
pub fn sample_command(
    program: &Path,
    args: &[String],
    secs: u64,
    interval_ms: u64,
) -> Result<Vec<BenchSample>> {
    sample_command_with_env(program, args, &[], secs, interval_ms)
}

/// Like [`sample_command`], and the child also receives `env` (name, value) on top of the
/// environment it inherits. The environment of this process is never modified.
pub fn sample_command_with_env(
    program: &Path,
    args: &[String],
    env: &[(String, String)],
    secs: u64,
    interval_ms: u64,
) -> Result<Vec<BenchSample>> {
    if interval_ms == 0 {
        bail!("--interval-ms must be positive");
    }
    let ticks = secs * 1000 / interval_ms;
    if ticks == 0 {
        bail!("--secs is shorter than one sampling interval");
    }
    let mut child = Command::new(program)
        .args(args)
        .envs(env.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("cannot launch {}", program.display()))?;
    let root = Pid::from_u32(child.id());
    let started = Instant::now();
    let mut sys = System::new()?;
    let kind = ProcessRefreshKind::everything();
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);

    let mut samples = Vec::new();
    for _ in 0..ticks {
        std::thread::sleep(Duration::from_millis(interval_ms));
        if child.try_wait()?.is_some() {
            break;
        }
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        let (cpu_pct, rss_bytes, written_bytes) = tree_totals(&sys, root);
        samples.push(BenchSample {
            ts: started.elapsed().as_secs_f64(),
            cpu_pct,
            rss_bytes,
            written_bytes,
        });
    }
    // Best effort: the child may already be gone; kill the whole tree below it first.
    let mut descendants = HashSet::from([root]);
    for (pid, p) in sys.processes() {
        if p.parent()
            .is_some_and(|parent| descendants.contains(&parent))
        {
            descendants.insert(*pid);
        }
    }
    for pid in descendants.iter().filter(|p| **p != root) {
        if let Some(p) = sys.process(*pid) {
            p.kill();
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    if samples.is_empty() {
        bail!("the target exited before the first sample");
    }
    Ok(samples)
}

/// Content of the `settings.json` of a measurement profile: the guided tour is done (its offer
/// card would add a window, and its drawing, to what is measured) and so is the "not an
/// antivirus" notice. Everything else takes its default.
pub fn bench_profile_settings_json() -> String {
    serde_json::json!({
        // Beyond any tour version: not even a "what's new" tour.
        "tutorial": { "version_seen": u32::MAX, "offer": "done" },
        "not_antivirus_notice_seen": true,
    })
    .to_string()
}

/// Creates a throw-away configuration folder under `parent` holding the measurement profile and
/// returns it. The user's real `settings.json` is neither read nor written by a measurement:
/// the child gets this folder through `KERNELPULSE_CONFIG_DIR`.
pub fn prepare_bench_profile(parent: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(parent)
        .with_context(|| format!("cannot create {}", parent.display()))?;
    // `create_dir` fails when the folder exists: two profiles never share one.
    let mut counter = 0u32;
    let dir = loop {
        let candidate = parent.join(format!("profile-{}-{counter}", std::process::id()));
        match std::fs::create_dir(&candidate) {
            Ok(()) => break candidate,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && counter < 1000 => {
                counter += 1;
            }
            Err(e) => {
                return Err(e).with_context(|| format!("cannot create {}", candidate.display()));
            }
        }
    };
    std::fs::write(dir.join("settings.json"), bench_profile_settings_json())
        .with_context(|| format!("cannot write the profile in {}", dir.display()))?;
    Ok(dir)
}

struct Options {
    target: Option<Target>,
    binary: Option<PathBuf>,
    secs: u64,
    interval_ms: u64,
    gate: bool,
}

fn parse(args: &[String]) -> Result<Options> {
    let mut o = Options {
        target: None,
        binary: None,
        secs: 60,
        interval_ms: 1000,
        gate: true,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .cloned()
                .with_context(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "--target" => {
                o.target = Some(match value("--target")?.as_str() {
                    "collector" => Target::Collector,
                    "gui" => Target::Gui,
                    other => bail!("unknown target `{other}` (expected collector or gui)"),
                })
            }
            "--binary" => o.binary = Some(PathBuf::from(value("--binary")?)),
            "--secs" => o.secs = value("--secs")?.parse().context("--secs")?,
            "--interval-ms" => {
                o.interval_ms = value("--interval-ms")?.parse().context("--interval-ms")?
            }
            "--no-gate" => o.gate = false,
            other => bail!("unknown option `{other}`"),
        }
    }
    if o.target.is_none() && o.binary.is_none() {
        bail!("give --target collector|gui or --binary <path>");
    }
    Ok(o)
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
}

/// Path of the executable named `bin` in the JSON messages of `cargo build --message-format=json`
/// (the `executable` field of its `compiler-artifact` message), wherever cargo put it.
pub fn executable_from_cargo_messages(messages: &str, bin: &str) -> Option<PathBuf> {
    messages
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| message["reason"] == "compiler-artifact")
        .filter(|message| message["target"]["name"] == bin)
        .filter(|message| {
            message["target"]["kind"]
                .as_array()
                .is_some_and(|kinds| kinds.iter().any(|kind| kind == "bin"))
        })
        .find_map(|message| message["executable"].as_str().map(PathBuf::from))
}

/// `target_directory` of the output of `cargo metadata`.
pub fn target_directory_from_metadata(metadata: &str) -> Option<PathBuf> {
    let value: serde_json::Value = serde_json::from_str(metadata).ok()?;
    value["target_directory"].as_str().map(PathBuf::from)
}

fn cargo_command() -> Command {
    Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

/// Cargo's target directory (honours `CARGO_TARGET_DIR` and `build.target-dir`); falls back to
/// `<root>/target` when cargo cannot say.
fn target_directory() -> PathBuf {
    let root = workspace_root();
    cargo_command()
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(&root)
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| target_directory_from_metadata(&String::from_utf8_lossy(&output.stdout)))
        .unwrap_or_else(|| root.join("target"))
}

/// Builds the release binary of `target` and returns the path cargo reports for it.
fn build_release(target: Target) -> Result<PathBuf> {
    let output = cargo_command()
        .args([
            "build",
            "--release",
            "-p",
            target.package(),
            "--message-format=json-render-diagnostics",
        ])
        .current_dir(workspace_root())
        .stderr(Stdio::inherit())
        .output()
        .context("cannot run cargo build")?;
    if !output.status.success() {
        bail!("cargo build --release -p {} failed", target.package());
    }
    executable_from_cargo_messages(&String::from_utf8_lossy(&output.stdout), target.package())
        .with_context(|| {
            format!(
                "cargo did not report an executable for {}",
                target.package()
            )
        })
}

fn has_command(name: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
}

/// Entry point of `cargo xtask bench`.
pub fn run(args: &[String]) -> Result<()> {
    let o = parse(args)?;
    let binary = match (&o.binary, o.target) {
        (Some(b), _) => b.clone(),
        (None, Some(t)) => build_release(t)?,
        (None, None) => unreachable!("checked by parse"),
    };
    // The interface needs a display: use a virtual one when there is none and xvfb-run exists.
    let needs_display = o.target == Some(Target::Gui) || o.binary.is_some() && o.target.is_none();
    let headless = cfg!(unix)
        && needs_display
        && std::env::var_os("DISPLAY").is_none()
        && std::env::var_os("WAYLAND_DISPLAY").is_none();
    let (program, launch_args) = if headless && has_command("xvfb-run") {
        (
            PathBuf::from("xvfb-run"),
            vec!["-a".to_string(), binary.display().to_string()],
        )
    } else {
        (binary.clone(), Vec::new())
    };

    let label = o
        .target
        .map(Target::name)
        .map(str::to_string)
        .unwrap_or_else(|| {
            binary
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "binary".to_string())
        });
    println!(
        "benchmarking {label} for {} s (every {} ms)",
        o.secs, o.interval_ms
    );
    // A throw-away configuration folder: the measurement starts with the tour done and never
    // touches the real settings. (`KERNELPULSE_DATA_DIR` would only move the data.)
    let bench_dir = target_directory().join("bench");
    let profile = prepare_bench_profile(&bench_dir)?;
    let env = [(
        "KERNELPULSE_CONFIG_DIR".to_string(),
        profile.display().to_string(),
    )];
    let sampled = sample_command_with_env(&program, &launch_args, &env, o.secs, o.interval_ms);
    let _ = std::fs::remove_dir_all(&profile);
    let samples = sampled?;
    let report = summarize(&samples, elapsed_secs(&samples));
    let died = exited_early(samples.len(), o.secs, o.interval_ms);

    let dir = bench_dir;
    std::fs::create_dir_all(&dir)?;
    let date = jiff::ZonedDateTime::now().strftime("%Y-%m-%d");
    let path = dir.join(format!("{label}-{date}.json"));
    std::fs::write(&path, serde_json::to_string_pretty(&report.to_json())?)?;
    println!(
        "avg CPU {:.2} %, p95 CPU {:.2} %, peak RSS {:.1} MB, writes {:.1} MB/day ({} samples)\nwritten to {}",
        report.avg_cpu_pct,
        report.p95_cpu_pct,
        report.max_rss_mb,
        report.disk_write_mb_per_day,
        report.samples,
        path.display()
    );

    if elapsed_secs(&samples) < 300.0 {
        println!(
            "note: the MB/day figure is only meaningful over a long window (--secs 300 or more)"
        );
    }
    if died && o.gate {
        bail!(
            "the target exited early ({} of {} expected samples): the measurement is not valid",
            samples.len(),
            o.secs * 1000 / o.interval_ms
        );
    }
    if let (true, Some(target)) = (o.gate, o.target) {
        let failures = check_budget(&report, &budget_for(target));
        if !failures.is_empty() {
            for f in &failures {
                eprintln!("budget exceeded: {f}");
            }
            bail!("{} budget(s) exceeded", failures.len());
        }
        println!("within budget");
    }
    Ok(())
}
