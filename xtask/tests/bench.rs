//! Tests of `cargo xtask bench`. `xtask` is a binary crate, so the module is included by path.

#[allow(dead_code)]
#[path = "../src/bench.rs"]
mod bench;

use bench::{
    BenchReport, BenchSample, Target, bench_profile_settings_json, budget_for, check_budget,
    elapsed_secs, executable_from_cargo_messages, exited_early, is_display_server,
    prepare_bench_profile, sample_command, sample_command_with_env, summarize,
    target_directory_from_metadata,
};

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
    // The fake binary outlives the 3 s window by a wide margin so no tick races its exit,
    // even when a loaded machine makes each process refresh take seconds (it is killed at the end).
    #[cfg(unix)]
    let (program, args) = ("sleep", vec!["60".to_string()]);
    #[cfg(windows)]
    let (program, args) = (
        "ping",
        vec!["-n".to_string(), "61".to_string(), "127.0.0.1".to_string()],
    );
    let samples = sample_command(std::path::Path::new(program), &args, 3, 1000).unwrap();
    assert_eq!(samples.len(), 3);
    assert!(samples.windows(2).all(|w| w[1].ts > w[0].ts));
    assert!(samples.iter().any(|s| s.rss_bytes > 0));
}

#[test]
fn write_rate_uses_elapsed_time_not_requested() {
    // 10 MB written over 10 s elapsed, even though 60 s were requested.
    let samples = [sample(5.0, 0.0, 1, 5), sample(10.0, 0.0, 1, 10)];
    let elapsed = elapsed_secs(&samples);
    assert!((elapsed - 10.0).abs() < 1e-9);
    let r = summarize(&samples, elapsed);
    assert!((r.disk_write_mb_per_day - 86_400.0).abs() < 1.0);
    assert_eq!(elapsed_secs(&[]), 0.0);
}

#[test]
fn start_up_writes_are_not_extrapolated_to_a_day() {
    // CR44: 10 MB written while the collector creates its database, then nothing at all over the
    // 60 s window. The one-off start-up cost must not be multiplied by 1440.
    let samples = [sample(1.0, 0.0, 5, 10), sample(61.0, 0.0, 5, 10)];
    let r = summarize(&samples, elapsed_secs(&samples));
    assert_eq!(r.disk_write_mb_per_day, 0.0);
    // Only the delta after the first sample counts: 0.5 MB over 60 s is 720 MB/day.
    let mut steady = samples;
    steady[1].written_bytes = 10 * MB + MB / 2;
    let r = summarize(&steady, elapsed_secs(&steady));
    assert!((r.disk_write_mb_per_day - 720.0).abs() < 1e-6, "{r:?}");
}

#[test]
fn write_rate_needs_two_samples() {
    let single = [sample(1.0, 0.0, 5, 10)];
    assert_eq!(summarize(&single, 1.0).disk_write_mb_per_day, 0.0);
}

#[test]
fn early_exit_is_detected() {
    // 60 s at 1000 ms expects 60 samples; 5 samples means the target died.
    assert!(exited_early(5, 60, 1000));
    assert!(!exited_early(60, 60, 1000));
    assert!(!exited_early(59, 60, 1000), "one missed tick is tolerated");
}

#[test]
fn display_server_processes_are_recognised() {
    assert!(is_display_server("Xvfb"));
    assert!(is_display_server("Xvfb-run"));
    assert!(is_display_server("Xorg"));
    assert!(!is_display_server("kernelpulse"));
    assert!(!is_display_server("sleep"));
}

#[cfg(target_os = "linux")]
#[test]
fn threads_are_not_counted_as_extra_processes() {
    // One process holding about 100 MB with 8 extra threads: sysinfo lists every thread as an
    // entry whose memory equals the process total, so summing them would report about 900 MB.
    let script = "import threading, time\n\
                  data = bytearray(100 * 1024 * 1024)\n\
                  for i in range(0, len(data), 4096): data[i] = 1\n\
                  [threading.Thread(target=time.sleep, args=(8,)).start() for _ in range(8)]\n\
                  time.sleep(8)";
    let args = vec!["-c".to_string(), script.to_string()];
    let samples = sample_command(std::path::Path::new("python3"), &args, 4, 1000).unwrap();
    let r = summarize(&samples, elapsed_secs(&samples));
    assert!(
        r.max_rss_mb > 90.0 && r.max_rss_mb < 300.0,
        "RSS of one process with threads must be counted once, got {} MB",
        r.max_rss_mb
    );
}

#[test]
fn executable_is_read_from_cargo_messages() {
    // CR65: with CARGO_TARGET_DIR, build.target-dir or --target the binary is not under
    // <root>/target/release; cargo reports where it really put it.
    let messages = concat!(
        r#"{"reason":"compiler-artifact","package_id":"x 0.1.0","target":{"kind":["lib"],"name":"kernelpulse_collector"},"executable":null}"#,
        "\n",
        r#"{"reason":"compiler-artifact","package_id":"x 0.1.0","target":{"kind":["bin"],"name":"kernelpulse-collector"},"executable":"/elsewhere/release/kernelpulse-collector"}"#,
        "\n",
        r#"{"reason":"build-finished","success":true}"#,
        "\n"
    );
    assert_eq!(
        executable_from_cargo_messages(messages, "kernelpulse-collector"),
        Some(std::path::PathBuf::from(
            "/elsewhere/release/kernelpulse-collector"
        ))
    );
    assert_eq!(
        executable_from_cargo_messages(messages, "kernelpulse"),
        None
    );
    assert_eq!(executable_from_cargo_messages("not json\n", "x"), None);
}

#[test]
fn target_directory_is_read_from_cargo_metadata() {
    let metadata = r#"{"packages":[],"target_directory":"/custom/target","workspace_root":"/w"}"#;
    assert_eq!(
        target_directory_from_metadata(metadata),
        Some(std::path::PathBuf::from("/custom/target"))
    );
    assert_eq!(target_directory_from_metadata("{}"), None);
}

#[test]
fn bench_profile_starts_with_tour_done() {
    let json: serde_json::Value =
        serde_json::from_str(&bench_profile_settings_json()).expect("valid JSON");
    assert_eq!(json["tutorial"]["offer"], "done");
    // The "what's new" tour is not offered either, whatever the tour version is.
    assert!(json["tutorial"]["version_seen"].as_u64().unwrap_or(0) >= 1);
    // The "not an antivirus" notice would be an open window during the whole measurement.
    assert_eq!(json["not_antivirus_notice_seen"], true);
}

#[test]
fn bench_profile_uses_a_throwaway_config_dir_and_never_the_real_settings() {
    let parent = tempfile::tempdir().expect("temp dir");
    let dir = prepare_bench_profile(parent.path()).expect("profile");
    // A fresh folder under the one given, never the user's own configuration folder.
    assert!(dir.starts_with(parent.path()));
    assert_ne!(dir, parent.path());
    let written = std::fs::read_to_string(dir.join("settings.json")).expect("settings.json");
    assert_eq!(written, bench_profile_settings_json());
    // Two profiles never share a folder (two benchmarks at once).
    let other = prepare_bench_profile(parent.path()).expect("second profile");
    assert_ne!(dir, other);

    // The child receives the folder through KERNELPULSE_CONFIG_DIR, and nothing else is changed
    // in its environment.
    #[cfg(unix)]
    {
        let out = parent.path().join("seen.txt");
        let script = format!(
            "printf %s \"$KERNELPULSE_CONFIG_DIR\" > '{}'; sleep 60",
            out.display()
        );
        let args = vec!["-c".to_string(), script];
        let env = vec![(
            "KERNELPULSE_CONFIG_DIR".to_string(),
            dir.display().to_string(),
        )];
        sample_command_with_env(std::path::Path::new("sh"), &args, &env, 2, 1000).unwrap();
        assert_eq!(
            std::fs::read_to_string(&out).expect("the child ran"),
            dir.display().to_string()
        );
    }
    // The signature the existing callers use did not change.
    let _: fn(&std::path::Path, &[String], u64, u64) -> anyhow::Result<Vec<BenchSample>> =
        sample_command;
}
