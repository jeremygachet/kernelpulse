//! Contracts shared by every task of lot 1: wire formats, settings, retention, sampling,
//! secret masking and crate boundaries. A later task that breaks one of them must say so loudly.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::config::{
    AutostartRecord, IgnoreBinding, IgnoreRule, Os, ProviderKind, Settings, ThemePref, UiMode,
    is_valid_model_name,
};
use kernelpulse_core::history::buffer::PendingRow;
use kernelpulse_core::history::store::persist::ProcessRow;
use kernelpulse_core::ipc::{
    CollectorStatus, FlushReport, MaintenanceReport, PROTO_VERSION, PendingInfo, Request, Response,
};
use kernelpulse_core::jobs::{
    Conditions, JobAction, JobInfo, JobKind, JobState, Trigger, UnknownSources, WaitReason,
};
use kernelpulse_core::lang::{Lang, lang_from_locale};
use kernelpulse_core::model::{
    ProcEvent, ProcEventKind, ProcInfo, ProcState, Snapshot, SystemStats,
};
use kernelpulse_core::platform::user::{current_uid, current_user_key};
use kernelpulse_core::redact::{MAX_PERSISTED_CMDLINE, redact_for_storage};
use kernelpulse_core::retention::{Preset, RetentionPolicy, Tiers};
use kernelpulse_core::sampler::{Clock, Sampler};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("the crate lives in <root>/crates/<name>")
        .to_path_buf()
}

fn sample_process() -> ProcInfo {
    ProcInfo {
        pid: 4242,
        ppid: Some(1),
        name: "worker".into(),
        exe: Some("/usr/bin/worker".into()),
        cmd: vec!["worker".into(), "--port".into(), "80".into()],
        user: Some("alice".into()),
        state: ProcState::Running,
        cpu: 12.5,
        mem: 1 << 20,
        vmem: 1 << 22,
        threads: Some(4),
        read_bps: 10.0,
        write_bps: 20.0,
        start_time: 1_700_000_000,
        run_time: 99,
        nice: None,
    }
}

fn sample_snapshot() -> Snapshot {
    Snapshot {
        extras: Default::default(),
        system: SystemStats {
            ts: 1_700_000_100.5,
            cpu_total: 33.0,
            per_core: vec![10.0, 56.0],
            mem_total: 8 << 30,
            mem_used: 3 << 30,
            swap_total: 2 << 30,
            swap_used: 0,
            load: [0.5, 0.4, 0.3],
            uptime: 1234,
            proc_count: 1,
            thread_count: 4,
            running_count: 1,
            host_name: "host".into(),
            os_name: "Linux".into(),
            ..Default::default()
        },
        processes: vec![sample_process()],
    }
}

fn sample_anomaly() -> Anomaly {
    Anomaly {
        pid: 4242,
        name: "worker".into(),
        kind: AnomalyKind::SustainedCpu,
        severity: Severity::Warning,
        message: "CPU stays high".into(),
        since: 1_700_000_050.0,
    }
}

fn sample_event() -> ProcEvent {
    ProcEvent {
        ts: 1_700_000_090.0,
        pid: 4243,
        name: "child".into(),
        kind: ProcEventKind::Exited,
        lifetime: 3.5,
        cmd: "child --flag".into(),
        parent: "services.exe".into(),
    }
}

fn sample_status() -> CollectorStatus {
    CollectorStatus {
        pid: 777,
        interval_ms: 5000,
        last_sample_ts: 1_700_000_100.0,
        store_error: Some("disk full".into()),
        self_cpu: 0.2,
        self_rss: 20 << 20,
        store_bytes: 5 << 20,
        last_maintenance_ts: Some(1_700_000_000.0),
        warnings: vec!["autostart_hash_changed".into()],
    }
}

#[test]
fn ipc_messages_roundtrip_postcard() {
    // Version 2 (W5) adds `Pending` / `FlushNow`, version 3 (E0) `Snapshot::extras`, version 4
    // (lot 3) `ProcEvent::parent` and the tasks.
    assert_eq!(PROTO_VERSION, 4);

    let requests = vec![
        Request::Hello {
            proto: PROTO_VERSION,
        },
        Request::Subscribe { interval_ms: 1000 },
        Request::Unsubscribe,
        Request::Status,
        Request::ReloadSettings,
        Request::MaintenanceNow,
    ];
    for request in requests {
        let bytes = postcard::to_stdvec(&request).expect("encode request");
        let back: Request = postcard::from_bytes(&bytes).expect("decode request");
        assert_eq!(back, request);
    }

    let responses = vec![
        Response::Hello {
            proto: PROTO_VERSION,
            collector_version: "0.1.0".into(),
        },
        Response::Refused {
            reason: "protocol mismatch".into(),
        },
        Response::Live {
            snapshot: sample_snapshot(),
            anomalies: vec![sample_anomaly()],
            events: vec![sample_event()],
        },
        Response::Live {
            snapshot: Snapshot::default(),
            anomalies: vec![],
            events: vec![],
        },
        Response::Status(sample_status()),
        Response::Status(CollectorStatus::default()),
        Response::MaintenanceDone(MaintenanceReport {
            purged_rows: 12,
            size_bytes: 4096,
        }),
        Response::Error("boom".into()),
    ];
    for response in responses {
        let bytes = postcard::to_stdvec(&response).expect("encode response");
        let back: Response = postcard::from_bytes(&bytes).expect("decode response");
        assert_eq!(back, response);
    }
}

#[test]
fn ipc_messages_roundtrip_postcard_v2() {
    let requests = vec![
        Request::Pending { since_ts: 0.0 },
        Request::Pending {
            since_ts: 1_700_000_000.25,
        },
        Request::Pending {
            since_ts: f64::INFINITY,
        },
        Request::FlushNow,
    ];
    for request in requests {
        let bytes = postcard::to_stdvec(&request).expect("encode request");
        let back: Request = postcard::from_bytes(&bytes).expect("decode request");
        assert_eq!(back, request);
    }

    let rows = vec![
        PendingRow::System(SystemStats {
            ts: 1_700_000_000.0,
            cpu_total: 12.5,
            mem_used: 3 << 30,
            ..SystemStats::default()
        }),
        PendingRow::Processes {
            ts: 1_700_000_005.0,
            rows: vec![ProcessRow {
                pid: 42,
                name: "worker".into(),
                cpu: 3.5,
                mem: 1 << 20,
                read_bps: 1.0,
                write_bps: 2.0,
            }],
        },
        PendingRow::Event(sample_event()),
        PendingRow::Anomaly(sample_anomaly()),
    ];
    let responses = vec![
        Response::Pending {
            info: PendingInfo {
                rows: 4,
                bytes: 400,
                since_ts: 1_700_000_000.0,
                next_flush_ts: 1_700_000_300.0,
                dropped_total: 2,
                last_error: Some("database or disk is full".into()),
            },
            rows,
            truncated: false,
        },
        Response::Pending {
            info: PendingInfo::default(),
            rows: vec![],
            truncated: true,
        },
        Response::Flushed(FlushReport {
            rows_written: 312,
            at_ts: 1_700_000_030.0,
        }),
    ];
    for response in responses {
        let bytes = postcard::to_stdvec(&response).expect("encode response");
        let back: Response = postcard::from_bytes(&bytes).expect("decode response");
        assert_eq!(back, response);
    }

    // The messages an interface or a collector of version 1 exchanges keep their encoding: the
    // greeting of an old interface is still understood, and its refusal is still readable.
    assert_eq!(
        postcard::to_stdvec(&Request::Hello { proto: 1 }).unwrap(),
        vec![0, 1]
    );
    let refused = Response::Refused { reason: "x".into() };
    assert_eq!(postcard::to_stdvec(&refused).unwrap(), vec![1, 1, b'x']);
}

#[test]
fn ipc_messages_roundtrip_postcard_v4() {
    let job = JobInfo {
        id: 7,
        kind: JobKind::HistoryScan,
        state: JobState::Waiting(WaitReason::OnBattery),
        progress: Some((3, 40)),
        trigger: Trigger::WhenIdle,
        conditions: Conditions {
            only_on_ac: true,
            only_if_idle: false,
        },
        created: 1_700_000_000.0,
        updated: 1_700_000_030.5,
        unchecked: UnknownSources {
            idle: true,
            power: false,
        },
    };
    let requests = vec![
        Request::Jobs,
        Request::JobControl {
            id: 7,
            action: JobAction::Suspend,
        },
        Request::JobControl {
            id: u64::MAX,
            action: JobAction::Cancel,
        },
    ];
    for request in requests {
        let bytes = postcard::to_stdvec(&request).expect("encode request");
        let back: Request = postcard::from_bytes(&bytes).expect("decode request");
        assert_eq!(back, request);
    }
    for response in [
        Response::Jobs(vec![]),
        Response::Jobs(vec![job.clone(), JobInfo { id: 8, ..job }]),
    ] {
        let bytes = postcard::to_stdvec(&response).expect("encode response");
        let back: Response = postcard::from_bytes(&bytes).expect("decode response");
        assert_eq!(back, response);
    }

    // The new variants come last: the older ones keep their encoding.
    assert_eq!(postcard::to_stdvec(&Request::FlushNow).unwrap(), vec![7]);
    assert_eq!(postcard::to_stdvec(&Request::Jobs).unwrap(), vec![8]);
    assert_eq!(
        postcard::to_stdvec(&Response::Jobs(vec![])).unwrap(),
        vec![8, 0]
    );
    assert_eq!(
        postcard::to_stdvec(&Response::Error("x".into())).unwrap(),
        vec![5, 1, b'x']
    );

    // The parent of an event travels with it.
    let live = Response::Live {
        snapshot: Snapshot::default(),
        anomalies: vec![],
        events: vec![sample_event()],
    };
    let bytes = postcard::to_stdvec(&live).expect("encode");
    let Response::Live { events, .. } = postcard::from_bytes(&bytes).expect("decode") else {
        panic!("a Live response");
    };
    assert_eq!(events[0].parent, "services.exe");
}

const SETTINGS_V1_JSON: &str = r#"{
  "refresh_ms": 1500,
  "memory_window_secs": 600.0,
  "persist_every_secs": 10.0,
  "retention_days": 14,
  "persist_top_n": 30,
  "thresholds": {
    "cpu_sustained_pct": 90.0,
    "cpu_sustained_secs": 30.0,
    "mem_share_warn": 0.25,
    "mem_share_crit": 0.5,
    "leak_window_secs": 300.0,
    "leak_min_bytes_per_min": 2097152.0,
    "io_bps": 52428800.0,
    "io_sustained_secs": 30.0,
    "stuck_secs": 15.0,
    "crash_loop_count": 5,
    "crash_loop_window_secs": 120.0,
    "max_children": 200
  },
  "ai_model": "claude-opus-5-5",
  "ai_effort": "high"
}"#;

#[test]
fn settings_v1_json_still_loads() {
    let s: Settings = serde_json::from_str(SETTINGS_V1_JSON).expect("v1 settings must load");

    // v1 fields keep their value.
    assert_eq!(s.refresh_ms, 1500);
    assert_eq!(s.persist_top_n, 30);
    assert_eq!(s.ai_effort, "high");
    assert_eq!(s.thresholds.max_children, 200);
    // `ai_model` is copied into the per-provider map.
    assert_eq!(
        s.ai_models
            .get(&ProviderKind::ClaudeApi)
            .map(String::as_str),
        Some("claude-opus-5-5")
    );
    // Every field added by lot 1 starts at its default.
    assert_eq!(s.background_interval_ms, 5000);
    assert_eq!(s.persist_process_secs, 30);
    assert_eq!(s.retention, RetentionPolicy::default());
    assert_eq!(s.ai_provider, ProviderKind::ClaudeApi);
    assert!(s.ignore.is_empty());
    assert!(s.notifications);
    assert_eq!(s.language, None);
    assert_eq!(s.ui_mode, None);
    assert_eq!(s.theme, ThemePref::System);
    assert_eq!(s.text_scale, 1.0);
    assert!(!s.not_antivirus_notice_seen);

    // The legacy fields are read, never written back.
    let written = serde_json::to_string(&s).expect("serialize settings");
    assert!(!written.contains("retention_days"), "{written}");
    assert!(!written.contains("\"ai_model\""), "{written}");
    let again: Settings = serde_json::from_str(&written).expect("round trip");
    assert_eq!(again, s);
}

#[test]
fn settings_legacy_model_fills_missing_claude_entry_only() {
    let json = r#"{"ai_model":"legacy-model","ai_models":{"gemini_api":"gemini-x"}}"#;
    let s: Settings = serde_json::from_str(json).expect("settings");
    assert_eq!(s.ai_models[&ProviderKind::ClaudeApi], "legacy-model");
    assert_eq!(s.ai_models[&ProviderKind::GeminiApi], "gemini-x");

    let json = r#"{"ai_model":"legacy-model","ai_models":{"claude_api":"explicit"}}"#;
    let s: Settings = serde_json::from_str(json).expect("settings");
    assert_eq!(s.ai_models[&ProviderKind::ClaudeApi], "explicit");

    let s: Settings = serde_json::from_str("{}").expect("empty settings");
    assert_eq!(s.ai_models[&ProviderKind::ClaudeApi], "claude-opus-5-5");
}

#[test]
fn refresh_ms_is_clamped_on_load() {
    // A hand-edited or damaged file must not make `Instant + Duration` overflow at every start.
    let huge: Settings =
        serde_json::from_str(r#"{"refresh_ms":18446744073709551615}"#).expect("settings");
    assert_eq!(huge.refresh_ms, 60_000);
    let tiny: Settings = serde_json::from_str(r#"{"refresh_ms":0}"#).expect("settings");
    assert_eq!(tiny.refresh_ms, 200);
    let fine: Settings = serde_json::from_str(r#"{"refresh_ms":2500}"#).expect("settings");
    assert_eq!(fine.refresh_ms, 2500);
}

#[test]
fn settings_defaults_match_contract() {
    let s = Settings::default();
    assert_eq!(s.background_interval_ms, 5000);
    assert_eq!(s.persist_process_secs, 30);
    assert!(s.notifications);
    // Notification settings (N5): the balanced preset, nothing muted, no snooze.
    assert_eq!(
        s.notification_policy.preset,
        kernelpulse_core::config::NotifyPreset::Balanced
    );
    assert!(s.notification_policy.muted_kinds.is_empty());
    assert_eq!(s.notifications_snoozed_until, None);
    assert_eq!(s.text_scale, 1.0);
    assert_eq!(s.ui_mode, None);
    assert_eq!(s.language, None);
    assert_eq!(UiMode::Simple, UiMode::Simple);
}

#[test]
fn retention_default_is_standard() {
    let standard = RetentionPolicy::preset(Preset::Standard);
    assert_eq!(RetentionPolicy::default(), standard);
    assert_eq!(
        standard.system,
        Tiers {
            raw_hours: 24,
            minute_days: 30,
            hour_days: 365
        }
    );
    assert_eq!(
        standard.process,
        Tiers {
            raw_hours: 6,
            minute_days: 14,
            hour_days: 90
        }
    );
    assert_eq!(standard.events_days, 30);
    assert_eq!(standard.anomalies_days, 90);
    assert_eq!(standard.max_db_mb, 300);
}

#[test]
fn lang_from_locale_maps_fr_and_defaults_en() {
    for fr in ["fr_FR", "fr-CA", "fr", "fr_FR.UTF-8", "FR_be"] {
        assert_eq!(lang_from_locale(fr), Lang::Fr, "{fr}");
    }
    for other in ["en_US", "en-GB", "de_DE", "frisian", "", "C", "POSIX"] {
        assert_eq!(lang_from_locale(other), Lang::En, "{other}");
    }
}

#[test]
fn provider_kind_roundtrips_as_json_map_key() {
    let mut map: HashMap<ProviderKind, String> = HashMap::new();
    map.insert(ProviderKind::ClaudeApi, "claude-opus-5-5".into());
    map.insert(ProviderKind::GeminiApi, "gemini-x".into());
    map.insert(ProviderKind::ClaudeCodeCli, "cli".into());
    let json = serde_json::to_string(&map).expect("serialize map");
    let back: HashMap<ProviderKind, String> = serde_json::from_str(&json).expect("parse map");
    assert_eq!(back, map);
}

/// Runs `cargo tree` with the feature edges for one package, one target and one inverted package.
fn feature_tree(package: &str, target: &str, inverted: &str) -> String {
    let output = Command::new(env!("CARGO"))
        .args([
            "tree",
            "--offline",
            "-p",
            package,
            "--target",
            target,
            "-e",
            "normal,features",
            "-i",
            inverted,
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run cargo tree");
    assert!(
        output.status.success(),
        "cargo tree failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn windows_msvc_tls_build_needs_no_nasm_install() {
    // ureq's rustls provider pulls aws-lc-sys, which on Windows x86-64 MSVC needs NASM unless
    // `prebuilt-nasm` is enabled (rustls' `aws_lc_rs` feature does it; guard against a change).
    let tree = feature_tree("kernelpulse-ai", "x86_64-pc-windows-msvc", "aws-lc-sys");
    assert!(
        tree.contains("aws-lc-sys feature \"prebuilt-nasm\""),
        "aws-lc-sys must build with prebuilt-nasm on Windows MSVC:\n{tree}"
    );
}

#[test]
fn linux_gui_draws_wayland_window_decorations() {
    // eframe without `winit/default` loses the client-side decorations: on GNOME/Mutter Wayland the
    // window would have no title bar.
    let tree = feature_tree("kernelpulse", "x86_64-unknown-linux-gnu", "sctk-adwaita");
    assert!(
        tree.contains("sctk-adwaita v"),
        "sctk-adwaita must be part of the Linux GUI build:\n{tree}"
    );
}

#[test]
fn core_depends_on_neither_gui_nor_ai() {
    let output = Command::new(env!("CARGO"))
        .args([
            "tree",
            "--offline",
            "-p",
            "kernelpulse-core",
            "-e",
            "normal",
            "--prefix",
            "none",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run cargo tree");
    assert!(
        output.status.success(),
        "cargo tree failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let tree = String::from_utf8_lossy(&output.stdout);
    let names: Vec<&str> = tree
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert!(
        names.contains(&"kernelpulse-core"),
        "unexpected tree:\n{tree}"
    );
    for name in &names {
        let forbidden = name.starts_with("egui")
            || name.starts_with("eframe")
            || name.starts_with("winit")
            || *name == "kernelpulse-ai"
            || *name == "kernelpulse"
            || *name == "tokio";
        assert!(!forbidden, "kernelpulse-core must not depend on {name}");
    }
}

#[test]
fn sampler_does_not_read_priority() {
    let mut sampler = Sampler::new().expect("sampler");
    let snapshot = sampler.sample();
    assert!(!snapshot.processes.is_empty(), "no process sampled");
    assert!(
        snapshot.processes.iter().all(|p| p.nice.is_none()),
        "the sampler must not read the priority"
    );
}

#[test]
fn no_github_workflow_left() {
    let workflows = workspace_root().join(".github").join("workflows");
    assert!(
        !workflows.exists(),
        "lot 1 has no CI: {} must not exist",
        workflows.display()
    );
}

/// Clock whose readings are set by the test (f64 bit patterns in atomics).
struct TestClock {
    wall: Arc<AtomicU64>,
    mono: Arc<AtomicU64>,
}

impl Clock for TestClock {
    fn now_wall(&self) -> f64 {
        f64::from_bits(self.wall.load(Ordering::SeqCst))
    }
    fn now_mono(&self) -> f64 {
        f64::from_bits(self.mono.load(Ordering::SeqCst))
    }
}

#[test]
fn sampler_with_clock_uses_injected_time() {
    let wall = Arc::new(AtomicU64::new(1_800_000_000.25_f64.to_bits()));
    let mono = Arc::new(AtomicU64::new(100.0_f64.to_bits()));
    let clock = TestClock {
        wall: wall.clone(),
        mono: mono.clone(),
    };
    let mut sampler = Sampler::with_clock(Box::new(clock)).expect("sampler");

    let first = sampler.sample();
    assert_eq!(first.system.ts, 1_800_000_000.25);

    wall.store(1_800_003_600.5_f64.to_bits(), Ordering::SeqCst);
    mono.store(3700.0_f64.to_bits(), Ordering::SeqCst);
    let second = sampler.sample();
    assert_eq!(second.system.ts, 1_800_003_600.5);
    // A long gap (sleep / resume) never yields a non-finite rate.
    assert!(
        second
            .processes
            .iter()
            .all(|p| p.read_bps.is_finite() && p.write_bps.is_finite())
    );
}

#[test]
fn current_user_key_is_stable_and_nonempty() {
    let first = current_user_key();
    assert!(!first.is_empty());
    assert_eq!(first, current_user_key());
    assert!(
        first
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
        "the key is used in socket / pipe names: {first}"
    );
    if cfg!(unix) {
        assert!(current_uid().is_some());
    } else {
        assert!(current_uid().is_none());
    }
}

// The check that `kernelpulse_ai::redact` re-exports this module lives in
// `crates/kernelpulse-ai/tests/redact_reexport.rs` (core must not depend on ai, not even in tests).

#[test]
fn redact_for_storage_masks_then_truncates() {
    let masked = redact_for_storage("tool --password hunter2 --port 80");
    assert!(!masked.contains("hunter2"), "{masked}");
    assert!(masked.contains("--port 80"), "{masked}");
    assert_eq!(redact_for_storage("plain command"), "plain command");

    // 10 KiB of two-byte characters: cut on a character boundary, within the limit.
    let long = format!("tool {}", "é".repeat(5 * 1024));
    assert!(long.len() > 10 * 1024);
    let out = redact_for_storage(&long);
    assert!(out.len() <= MAX_PERSISTED_CMDLINE, "{} bytes", out.len());
    assert!(out.ends_with("…[truncated]"));
    assert!(out.starts_with("tool "));
    assert_eq!(MAX_PERSISTED_CMDLINE, 4096);

    // Many short arguments, with a secret near the start.
    let many = format!("tool --password s3cr3t {}", "x ".repeat(5000));
    let out = redact_for_storage(&many);
    assert!(out.len() <= MAX_PERSISTED_CMDLINE);
    assert!(!out.contains("s3cr3t"));
}

#[test]
fn quoted_secret_with_space_is_masked() {
    let inputs = [
        r#"prog --password "a b" --token='x y'"#,
        r#"prog --password='a b' --token "x y""#,
        r#"prog "--password=a b" '--token=x y'"#,
        r#"prog DB_PASSWORD="a b" API_TOKEN='x y'"#,
    ];
    for input in inputs {
        let out = redact_for_storage(input);
        for needle in ["a b", "x y"] {
            assert!(!out.contains(needle), "{input} -> {out}");
        }
        for word in out.split_whitespace() {
            let word = word.trim_matches(['"', '\'']);
            assert!(
                !matches!(word, "a" | "b" | "x" | "y"),
                "leaked fragment {word:?}: {input} -> {out}"
            );
        }
        assert!(out.starts_with("prog "), "{out}");
    }
}

#[test]
fn ignore_rule_roundtrips_json() {
    let rules = vec![
        IgnoreRule {
            display_name: "Backup tool".into(),
            exe_path: "/opt/backup/run".into(),
            binding: IgnoreBinding::Publisher("Example Corp".into()),
            kind: Some(AnomalyKind::SustainedCpu),
        },
        IgnoreRule {
            display_name: "Local build".into(),
            exe_path: "C:\\tools\\build.exe".into(),
            binding: IgnoreBinding::Sha256("ab".repeat(32)),
            kind: None,
        },
    ];
    let json = serde_json::to_string(&rules).expect("serialize rules");
    let back: Vec<IgnoreRule> = serde_json::from_str(&json).expect("parse rules");
    assert_eq!(back, rules);
}

#[test]
fn all_anomaly_kinds_listed() {
    assert!(AnomalyKind::ALL.contains(&AnomalyKind::Impersonation));
    assert!(AnomalyKind::ALL.contains(&AnomalyKind::NewApplication));
    assert_eq!(
        AnomalyKind::Impersonation.default_severity(),
        Severity::Critical
    );
    assert_eq!(AnomalyKind::ALL.len(), 10);
    for (i, kind) in AnomalyKind::ALL.iter().enumerate() {
        assert!(!kind.label_key().is_empty());
        assert!(
            !AnomalyKind::ALL[i + 1..].contains(kind),
            "{kind:?} listed twice"
        );
    }
}

#[test]
fn os_and_autostart_record_contracts() {
    let expected = if cfg!(windows) {
        Os::Windows
    } else {
        Os::Linux
    };
    assert_eq!(Os::current(), expected);

    let path = AutostartRecord::path(Path::new("/cfg"));
    assert_eq!(path, Path::new("/cfg").join("autostart.json"));
    let record = AutostartRecord {
        exe: PathBuf::from("/opt/kernelpulse-collector"),
        sha256: "00".repeat(32),
    };
    let json = serde_json::to_string(&record).expect("serialize record");
    let back: AutostartRecord = serde_json::from_str(&json).expect("parse record");
    assert_eq!(back, record);
}

#[test]
fn label_keys_are_unique_and_namespaced() {
    use kernelpulse_core::actions::Action;
    use kernelpulse_core::model::ProcState;

    let states = [
        ProcState::Running,
        ProcState::Sleeping,
        ProcState::DiskSleep,
        ProcState::Stopped,
        ProcState::Zombie,
        ProcState::Idle,
        ProcState::Other,
    ];
    let mut keys: Vec<&str> = states.iter().map(|s| s.label_key()).collect();
    assert!(keys.iter().all(|k| k.starts_with("process.state.")));
    let actions: Vec<&str> = Action::all().iter().map(|a| a.label_key()).collect();
    assert_eq!(actions.len(), 6);
    assert!(actions.iter().all(|k| k.starts_with("process.action.")));
    keys.extend(actions);
    keys.extend(AnomalyKind::ALL.iter().map(|k| k.label_key()));
    keys.extend([Severity::Info, Severity::Warning, Severity::Critical].map(Severity::label_key));
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), keys.len(), "a label key is used twice");
}

#[test]
fn chrono_is_gone_from_the_dependency_graph() {
    // RUSTSEC-2026-0543: chrono is unmaintained and has no patched version. Timestamps are
    // formatted with `jiff`, which the tree already contained through env_logger.
    let root = workspace_root();
    let lock = std::fs::read_to_string(root.join("Cargo.lock")).expect("read Cargo.lock");
    assert!(
        !lock.contains("name = \"chrono\""),
        "Cargo.lock still contains chrono"
    );
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(
        !manifest
            .lines()
            .any(|l| l.trim_start().starts_with("chrono")),
        "the workspace manifest still declares chrono"
    );
    let deny = std::fs::read_to_string(root.join("deny.toml")).expect("read deny.toml");
    assert!(
        !deny.contains("RUSTSEC-2026-0543"),
        "deny.toml still ignores the chrono advisory"
    );
}

#[test]
fn snapshot_extras_roundtrip_and_default_to_not_measured() {
    use std::collections::BTreeMap;

    use kernelpulse_core::model::{AccessKind, AppAccess, GpuUsage, SnapshotExtras};

    let none = Snapshot::default().extras;
    assert!(none.gpu.is_none() && none.connections.is_none() && none.access.is_none());

    let mut snapshot = sample_snapshot();
    snapshot.extras = SnapshotExtras {
        gpu: Some(GpuUsage {
            total_pct: 42.5,
            per_process: Some(BTreeMap::from([(7, 40.0), (9, 2.5)])),
            partial: true,
        }),
        connections: Some(BTreeMap::from([(7, 12)])),
        connections_partial: true,
        access: Some(vec![AppAccess {
            app: "/opt/call".into(),
            kind: AccessKind::Camera,
            last_start: Some(1_700_000_000.0),
            last_stop: None,
            in_use: true,
        }]),
    };
    let bytes = postcard::to_stdvec(&snapshot).expect("encode snapshot");
    let back: Snapshot = postcard::from_bytes(&bytes).expect("decode snapshot");
    assert_eq!(back, snapshot);

    let mut extras = snapshot.extras;
    assert_eq!(extras.connections_of(7), Some(12));
    assert_eq!(extras.connections_of(8), None, "unreadable is not idle");
    extras.connections_partial = false;
    assert_eq!(extras.connections_of(8), Some(0));
    assert_eq!(SnapshotExtras::default().connections_of(7), None);

    let mut gpu = extras.gpu.expect("a GPU");
    assert_eq!(gpu.of(7), Some(40.0));
    assert_eq!(gpu.of(8), None, "unreadable is not idle");
    gpu.partial = false;
    assert_eq!(gpu.of(8), Some(0.0));
    gpu.per_process = None;
    assert_eq!(gpu.of(7), None, "the source only gives a total");
}

#[test]
fn model_per_kind_of_analysis_is_read_tolerantly() {
    // A file from before lot 3 has none: every kind uses the model of the provider.
    let s: Settings = serde_json::from_str("{}").expect("settings");
    assert!(s.ai_kind_models.is_empty());
    let s: Settings = serde_json::from_str(
        r#"{"ai_kind_models":{"claude_api.alert":"claude-small","gemini_api.alert":"gemini-2.5-flash"}}"#,
    )
    .expect("settings");
    // Each provider has its own model for a kind: a Claude id never reaches Gemini.
    assert_eq!(
        s.kind_model(ProviderKind::ClaudeApi, "alert"),
        Some("claude-small")
    );
    assert_eq!(
        s.kind_model(ProviderKind::GeminiApi, "alert"),
        Some("gemini-2.5-flash")
    );
    assert_eq!(s.kind_model(ProviderKind::ClaudeCodeCli, "alert"), None);
    assert_eq!(s.kind_model(ProviderKind::ClaudeApi, "report"), None);
    let written = serde_json::to_string(&s).expect("serialize settings");
    let again: Settings = serde_json::from_str(&written).expect("round trip");
    assert_eq!(again, s);
}

#[test]
fn a_model_name_is_letters_digits_and_a_few_signs_and_nothing_else_is_read() {
    for ok in [
        "claude-opus-5-5",
        "gemini-2.5-pro",
        "a",
        "x:y_z.1",
        &"m".repeat(80),
    ] {
        assert!(is_valid_model_name(ok), "{ok}");
    }
    for bad in [
        "",
        " ",
        "two words",
        "a/b",
        "../x",
        "m?key=1",
        "m#x",
        "m\\x",
        "m%2F",
        "caf\u{e9}",
        "a\nb",
        &"m".repeat(81),
    ] {
        assert!(!is_valid_model_name(bad), "{bad:?}");
    }
    // Read: an entry that is not a provider and a kind, or whose model is not a name, is ignored;
    // the old key without a provider too (the field was never released).
    let s: Settings = serde_json::from_str(
        r#"{"ai_kind_models":{
            "claude_api.alert":" claude-small ",
            "claude_api.report":"two words",
            "claude_api.sheet":"../../x",
            "claude_api.":"claude-x",
            "alert":"claude-old",
            "nobody.alert":"x",
            "gemini_api.sheet":""}}"#,
    )
    .expect("settings");
    assert_eq!(s.ai_kind_models.len(), 1, "{:?}", s.ai_kind_models);
    assert_eq!(
        s.kind_model(ProviderKind::ClaudeApi, "alert"),
        Some("claude-small")
    );
    assert_eq!(
        Settings::kind_model_key(ProviderKind::GeminiApi, "report"),
        "gemini_api.report"
    );
}
