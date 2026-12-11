//! Tests of `cargo xtask bench`. `xtask` is a binary crate, so the module is included by path.

#[allow(dead_code)]
#[path = "../src/bench.rs"]
mod bench;

use bench::{BenchReport, BenchSample, Target, budget_for, check_budget, sample_command, summarize};

const MB: u64 = 1024 * 1024;

fn sample(ts: f64, cpu_pct: f32, rss_mb: u64, written_mb: u64) -> BenchSample {
    BenchSample {
        ts,
        cpu_pct,
        rss_bytes: rss_mb * MB,
        written_bytes: written_mb * MB,
    }
}

fn report(avg_cpu_pct: f32, max_rss_mb: f64, disk_write_mb_per_day: f64) -> BenchReport {
    BenchReport {
        avg_cpu_pct,
        p95_cpu_pct: avg_cpu_pct,
        max_rss_mb,
        disk_write_mb_per_day,
        samples: 10,
    }
}

#[test]
fn summarize_computes_avg_p95_max() {
    // 10 idle samples and 10 samples at 3.0 %: avg 1.5, nearest-rank p95 is the 19th value.
    let mut samples = Vec::new();
    for i in 0..20 {
        let cpu = if i < 10 { 0.0 } else { 3.0 };
        let rss = if i == 7 { 20 } else { 10 };
        samples.push(sample(f64::from(i), cpu, rss, 0));
    }
    let r = summarize(&samples, 20.0);
    assert_eq!(r.avg_cpu_pct, 1.5);
    assert_eq!(r.p95_cpu_pct, 3.0);
    assert_eq!(r.max_rss_mb, 20.0);
    assert_eq!(r.samples, 20);
}

#[test]
fn write_rate_extrapolates_per_day() {
    let samples = [sample(0.0, 0.0, 5, 0), sample(600.0, 0.0, 5, 10)];
    let r = summarize(&samples, 600.0);
    assert_eq!(r.disk_write_mb_per_day, 1440.0);
}

#[test]
fn gate_fails_over_budget() {
    let collector = budget_for(Target::Collector);
    assert!(check_budget(&report(0.1, 10.0, 1.0), &collector).is_empty());
    assert!(!check_budget(&report(0.6, 10.0, 1.0), &collector).is_empty());
    assert!(!check_budget(&report(0.1, 26.0, 1.0), &collector).is_empty());
    let gui = budget_for(Target::Gui);
    assert!(check_budget(&report(1.9, 79.0, 9999.0), &gui).is_empty());
    assert!(!check_budget(&report(2.1, 79.0, 0.0), &gui).is_empty());
    assert!(!check_budget(&report(1.0, 81.0, 0.0), &gui).is_empty());
}

#[test]
fn write_rate_under_budget() {
    let collector = budget_for(Target::Collector);
    assert!(check_budget(&report(0.1, 10.0, 49.0), &collector).is_empty());
    assert!(!check_budget(&report(0.1, 10.0, 51.0), &collector).is_empty());
}

#[test]
fn bench_runs_fake_binary_and_reports() {
    // The fake binary outlives the 3 s window so the third tick never races its exit.
    #[cfg(unix)]
    let (program, args) = ("sleep", vec!["6".to_string()]);
    #[cfg(windows)]
    let (program, args) = (
        "ping",
        vec!["-n".to_string(), "7".to_string(), "127.0.0.1".to_string()],
    );
    let samples = sample_command(std::path::Path::new(program), &args, 3, 1000).unwrap();
    assert_eq!(samples.len(), 3);
    assert!(samples.windows(2).all(|w| w[1].ts > w[0].ts));
    assert!(samples.iter().any(|s| s.rss_bytes > 0));
}
