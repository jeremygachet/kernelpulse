//! Diagnostic tab: inventory, activity, capabilities, collector and database health, AI provider
//! state and the copyable report. The screen is driven with plain data (no `App`): nothing here
//! reads the machine, the keyring or the real history database.

mod common;

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use std::time::Duration;

use eframe::egui::{self, Vec2, accesskit::Role};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use kernelpulse::i18n;
use kernelpulse::ui::diagnostic_view::{
    AiState, DbInfo, DiagnosticInput, DiagnosticUi, NotifyInfo, ProviderBuilder, build_report, show,
};
use kernelpulse::ui::live::{FallbackReason, SourceMode};
use kernelpulse_ai::keys::{MemoryStore, SecretStore};
use kernelpulse_ai::{AiProvider, AiReport, ProviderKind};
use kernelpulse_core::config::Settings;
use kernelpulse_core::diag::capabilities::{METRIC_KEYS, REASON_KEYS};
use kernelpulse_core::diag::{
    CapStatus, Capability, CpuInfo, DiskInfo, GpuInfo, Inventory, NetInfo,
};
use kernelpulse_core::ipc::CollectorStatus;
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{CpuBreakdown, DiskUsage, NetRate, fmt_bytes};

const NOW: f64 = common::FIXTURE_TS + 2.0;

fn inventory() -> Inventory {
    Inventory {
        host_name: "testhost".into(),
        os_name: "TestOS 1.0".into(),
        kernel: Some("6.1.0-test".into()),
        cpu: CpuInfo {
            model: "Test CPU 9000".into(),
            vendor: "TestVendor".into(),
            physical_cores: 4,
            logical_cores: 8,
            max_freq_mhz: Some(4200),
        },
        mem_total: 16 * 1024 * 1024 * 1024,
        swap_total: 4 * 1024 * 1024 * 1024,
        disks: vec![DiskInfo {
            name: "nvme0n1p2".into(),
            mount_point: "/".into(),
            file_system: "ext4".into(),
            total_bytes: 500 * 1024 * 1024 * 1024,
            removable: false,
        }],
        nets: vec![NetInfo {
            name: "enp3s0".into(),
            mac: Some("aa:bb:cc:dd:ee:ff".into()),
        }],
        gpu: Some(GpuInfo {
            name: "Test GPU".into(),
            vram_bytes: Some(8 * 1024 * 1024 * 1024),
        }),
    }
}

fn input() -> DiagnosticInput {
    let mut system = common::fixture_snapshot().system;
    system.mem_available = 6 * 1024 * 1024 * 1024;
    system.mem_cache = Some(2 * 1024 * 1024 * 1024);
    system.cpu_breakdown = Some(CpuBreakdown {
        user: 30.0,
        system: 10.0,
        iowait: 1.0,
        irq: 1.0,
        steal: 0.0,
        idle: 58.0,
    });
    system.disks = vec![DiskUsage {
        name: "nvme0n1p2".into(),
        mount_point: "/".into(),
        file_system: "ext4".into(),
        total_bytes: 500 * 1024 * 1024 * 1024,
        available_bytes: 200 * 1024 * 1024 * 1024,
    }];
    system.net = vec![NetRate {
        name: "enp3s0".into(),
        rx_bps: 2048.0,
        tx_bps: 1024.0,
    }];
    DiagnosticInput {
        inventory: inventory(),
        system,
        capabilities: vec![Capability {
            metric: "cpu.breakdown".into(),
            status: CapStatus::Available,
            reason: None,
        }],
        source: SourceMode::Collector,
        status: Some(CollectorStatus {
            pid: 4242,
            interval_ms: 5000,
            last_sample_ts: common::FIXTURE_TS,
            self_cpu: 0.2,
            self_rss: 20 * 1024 * 1024,
            ..CollectorStatus::default()
        }),
        db: DbInfo {
            size_bytes: Some(3 * 1024 * 1024),
            last_maintenance_ts: Some(common::FIXTURE_TS),
            error: None,
        },
        notify: NotifyInfo::default(),
        read_at: Ok(common::FIXTURE_TS),
        paused: false,
        now: NOW,
    }
}

/// An interface state that reads nothing from the machine: the given key store, no environment,
/// no Claude Code.
fn ui_with_store(store: MemoryStore) -> DiagnosticUi {
    let mut ui = DiagnosticUi::default();
    ui.set_store(Arc::new(store));
    ui.set_env(Arc::new(|_| None));
    ui.set_cli_detector(Arc::new(|| None));
    ui
}

fn hermetic_ui() -> DiagnosticUi {
    ui_with_store(MemoryStore::default())
}

struct World {
    ui: DiagnosticUi,
    input: DiagnosticInput,
    settings: Settings,
}

fn harness_with(ui: DiagnosticUi, input: DiagnosticInput) -> Harness<'static, World> {
    i18n::set_lang(Lang::En);
    Harness::builder()
        .with_size(Vec2::new(1100.0, 3200.0))
        .with_context_setup(|ctx| kernelpulse::ui::init_context(ctx, Default::default(), 1.0))
        .build_ui_state(
            |ui, w: &mut World| show(ui, &mut w.ui, &w.input, &w.settings),
            World {
                ui,
                input,
                settings: common::test_settings(None),
            },
        )
}

fn harness(input: DiagnosticInput) -> Harness<'static, World> {
    harness_with(hermetic_ui(), input)
}

/// Steps the harness until `cond` holds (the AI jobs finish on their own threads).
fn wait_until(h: &mut Harness<'static, World>, what: &str, cond: impl Fn(&World) -> bool) {
    for _ in 0..300 {
        h.run();
        if cond(h.state()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for: {what}");
}

fn has(h: &Harness<'static, World>, text: &str) -> bool {
    h.query_by_label_contains(text).is_some()
}

// ---------------------------------------------------------------------------------------------
// Inventory and activity

#[test]
fn lists_every_logical_cpu() {
    let mut h = harness(input());
    h.run();
    for i in 0..8 {
        h.get_by_label(&format!("CPU {i}"));
    }
    assert!(h.query_by_label("CPU 8").is_none());
    assert!(has(&h, "Test CPU 9000"));
    assert!(has(&h, "8 logical"));
}

#[test]
fn unavailable_metric_shows_reason() {
    let mut input = input();
    input.capabilities = vec![Capability {
        metric: "cpu.breakdown".into(),
        status: CapStatus::Unavailable,
        reason: Some("not_supported_on_os".into()),
    }];
    let mut h = harness(input);
    h.run();
    assert!(has(&h, "CPU time breakdown"));
    assert!(has(&h, "Not supported on this operating system"));
    // Never a raw key.
    assert!(!has(&h, "not_supported_on_os"));
    assert!(!has(&h, "cpu.breakdown"));
}

#[test]
fn gpu_line_shows_its_source() {
    let mut input = input();
    input.capabilities = vec![Capability {
        metric: "gpu.usage".into(),
        status: CapStatus::Available,
        reason: Some("gpu_engine_counters".into()),
    }];
    let mut h = harness(input);
    h.run();
    assert!(has(&h, "GPU usage"));
    assert!(has(&h, "Source: Windows GPU engine counters"));
}

#[test]
fn every_capability_key_has_translation() {
    let warnings = [
        "autostart_hash_changed",
        "autostart_exe_missing",
        "autostart_record_missing",
        "data_dir_exposed",
    ];
    for lang in [Lang::En, Lang::Fr] {
        for key in METRIC_KEYS {
            assert!(
                i18n::lookup(lang, &format!("diagnostic.metric.{key}")).is_some(),
                "{lang:?}: metric {key}"
            );
        }
        for key in REASON_KEYS {
            assert!(
                i18n::lookup(lang, &format!("diagnostic.reason.{key}")).is_some(),
                "{lang:?}: reason {key}"
            );
        }
        for key in warnings {
            assert!(
                i18n::lookup(lang, &format!("diagnostic.warning.{key}")).is_some(),
                "{lang:?}: warning {key}"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Collector and database

#[test]
fn collector_absent_is_explicit() {
    let mut absent = input();
    absent.source = SourceMode::InProcess(FallbackReason::NoCollector);
    absent.status = None;
    let mut h = harness(absent);
    h.run();
    assert!(has(&h, "Collector stopped \u{2014} live data only"));

    let mut rejected = input();
    rejected.source = SourceMode::InProcess(FallbackReason::PeerRejected);
    rejected.status = None;
    let mut h = harness(rejected);
    h.run();
    assert!(has(&h, "Collector refused"));
    assert!(!has(&h, "live data only"));
}

#[test]
fn collector_status_shows_last_sample_and_consumption() {
    let mut h = harness(input());
    h.run();
    assert!(has(&h, "Collector running"));
    assert!(has(&h, "Last sample: 2 s ago"));
    assert!(has(&h, "CPU 0.2 %"));
    assert!(has(&h, "20.0 MiB"));
}

#[test]
fn shows_db_size_and_last_purge() {
    let mut h = harness(input());
    h.run();
    assert!(has(
        &h,
        &format!("Size: {}", fmt_bytes(3 * 1024 * 1024, Lang::En))
    ));
    let when = jiff::Timestamp::from_second(common::FIXTURE_TS as i64)
        .unwrap()
        .to_zoned_datetime(jiff::tz::TimeZone::system())
        .strftime("%Y-%m-%d %H:%M")
        .to_string();
    assert!(has(&h, &format!("Last purge: {when}")));

    let mut empty = input();
    empty.db = DbInfo::default();
    let mut h = harness(empty);
    h.run();
    assert!(has(&h, "Last purge: never"));
    assert!(has(&h, "Size: no history file yet"));
}

#[test]
fn collector_warnings_are_listed_and_translated() {
    let mut input = input();
    input.status.as_mut().unwrap().warnings = vec!["autostart_hash_changed".into()];

    let mut h = harness(input.clone());
    h.run();
    assert!(has(
        &h,
        "The automatic start program changed since it was installed"
    ));
    assert!(!has(&h, "autostart_hash_changed"));

    let mut h = harness_with(hermetic_ui(), input.clone());
    i18n::set_lang(Lang::Fr);
    h.run();
    assert!(has(
        &h,
        "Le programme de démarrage automatique a changé depuis l'installation"
    ));
    assert!(!has(&h, "autostart_hash_changed"));
    i18n::set_lang(Lang::En);

    // A key the catalog does not know is still shown as a readable line, not as the key alone.
    input.status.as_mut().unwrap().warnings = vec!["brand_new_warning".into()];
    let mut h = harness(input);
    h.run();
    assert!(has(&h, "Unknown warning"));
}

// ---------------------------------------------------------------------------------------------
// AI provider

/// Provider whose connection test fails (or blocks until released) and records its thread.
struct FakeProvider {
    thread: Arc<Mutex<Option<ThreadId>>>,
    release: Option<Mutex<Receiver<()>>>,
    fail: bool,
}

impl AiProvider for FakeProvider {
    fn converse(&self, _: &str, _: &str, _: &[kernelpulse_ai::Turn]) -> anyhow::Result<AiReport> {
        unreachable!("the diagnostic tab never analyzes")
    }

    fn test_connection(&self) -> anyhow::Result<String> {
        *self.thread.lock().unwrap() = Some(std::thread::current().id());
        if let Some(rx) = &self.release {
            let _ = rx.lock().unwrap().recv_timeout(Duration::from_secs(10));
        }
        if self.fail {
            Err(kernelpulse_ai::AiError::Timeout.into())
        } else {
            Ok("fake-model".into())
        }
    }
}

fn provider_builder(
    fail: bool,
    release: Option<Receiver<()>>,
    thread: Arc<Mutex<Option<ThreadId>>>,
) -> ProviderBuilder {
    let release = Mutex::new(release);
    Arc::new(move |_, _| {
        Ok(Box::new(FakeProvider {
            thread: thread.clone(),
            release: release.lock().unwrap().take().map(Mutex::new),
            fail,
        }) as Box<dyn AiProvider>)
    })
}

fn store_with_key() -> MemoryStore {
    let store = MemoryStore::default();
    store.set(ProviderKind::ClaudeApi, "test-key").unwrap();
    store
}

fn click_check(h: &mut Harness<'static, World>) {
    h.get_by_role_and_label(Role::Button, "Check").click();
}

#[test]
fn ai_provider_configured_and_unreachable_states() {
    // No key: not configured.
    let mut h = harness(input());
    wait_until(&mut h, "state read", |w| {
        w.ui.ai_state() == &AiState::NotConfigured
    });
    assert!(has(&h, "Not configured"));

    // A key is present, the provider fails: configured, then unreachable.
    let mut ui = ui_with_store(store_with_key());
    ui.set_provider_builder(provider_builder(true, None, Arc::default()));
    let mut h = harness_with(ui, input());
    wait_until(&mut h, "configured", |w| {
        w.ui.ai_state() == &AiState::Configured
    });
    assert!(has(&h, "Configured"));
    click_check(&mut h);
    wait_until(&mut h, "unreachable", |w| {
        matches!(w.ui.ai_state(), AiState::Unreachable(_))
    });
    assert!(has(&h, "Unreachable"));
}

#[test]
fn ai_check_runs_off_ui_thread() {
    let (release_tx, release_rx): (Sender<()>, Receiver<()>) = channel();
    let provider_thread = Arc::new(Mutex::new(None));
    let mut ui = ui_with_store(store_with_key());
    ui.set_provider_builder(provider_builder(
        false,
        Some(release_rx),
        provider_thread.clone(),
    ));
    let mut h = harness_with(ui, input());
    wait_until(&mut h, "configured", |w| {
        w.ui.ai_state() == &AiState::Configured
    });

    click_check(&mut h);
    // The provider is blocked: frames still run, and the state says so.
    let started = std::time::Instant::now();
    for _ in 0..5 {
        h.step();
    }
    assert!(started.elapsed() < Duration::from_secs(5), "the UI blocked");
    assert_eq!(h.state().ui.ai_state(), &AiState::Checking);
    assert!(has(&h, "Checking"));

    release_tx.send(()).unwrap();
    wait_until(&mut h, "reachable", |w| {
        matches!(w.ui.ai_state(), AiState::Reachable(_))
    });
    assert!(has(&h, "Reachable"));
    let worker = provider_thread
        .lock()
        .unwrap()
        .expect("the provider was called");
    assert_ne!(worker, std::thread::current().id());
}

// ---------------------------------------------------------------------------------------------
// Report

#[test]
fn copy_report_contains_inventory() {
    let input = input();
    i18n::set_lang(Lang::En);
    let report = build_report(&input, &AiState::NotConfigured);
    for needle in [
        "testhost",
        "TestOS 1.0",
        "6.1.0-test",
        "Test CPU 9000",
        "8 logical",
        "nvme0n1p2",
        "enp3s0",
        "Test GPU",
    ] {
        assert!(report.contains(needle), "missing {needle:?} in:\n{report}");
    }

    // The button puts the report on the clipboard.
    let mut h = harness(input);
    h.run();
    h.get_by_role_and_label(Role::Button, "Copy the diagnostic report")
        .click();
    // The copy command is in the output of the frame that handled the click.
    h.step();
    let copied = h
        .output()
        .platform_output
        .commands
        .iter()
        .find_map(|c| match c {
            egui::OutputCommand::CopyText(t) => Some(t.clone()),
            _ => None,
        })
        .expect("the report was copied");
    assert!(copied.contains("Test CPU 9000"));
}

// ---------------------------------------------------------------------------------------------
// N6: notifications block

const STATS_JSON: &str = r#"{"v":1,"since":1699990000.0,"updated":1700000000.0,"sent":4,"grouped":7,"deferred":2,"suppressed":{"cooldown":5,"severity":120,"episode":3,"brand_new_reason":1}}"#;

fn input_with_stats(json: &str) -> DiagnosticInput {
    let mut input = input();
    input.notify = NotifyInfo::parse(json).expect("valid statistics");
    input
}

#[test]
fn diagnostic_shows_notification_stats() {
    let mut h = harness(input_with_stats(STATS_JSON));
    h.run();
    h.get_by_label_contains("Notifications");
    h.get_by_label_contains("Sent: 4");
    h.get_by_label_contains("Grouped into a summary: 7");
    h.get_by_label_contains("Deferred: 2");
    h.get_by_label_contains("Suppressed: 129");
    h.get_by_label_contains("120");
    h.get_by_label_contains("once an hour");
    // A reason this version does not know is not a raw key alone.
    assert!(has(&h, "brand_new_reason"));
    assert!(!has(&h, "diagnostic.notify"));
    // The report carries the same figures.
    let report = build_report(&h.state().input, &AiState::Unknown);
    assert!(report.contains("Sent: 4"), "{report}");
}

#[test]
fn diagnostic_empty_stats_state_is_explained() {
    let mut h = harness(input());
    h.run();
    h.get_by_label_contains("Notifications");
    h.get_by_label_contains("No notification statistics yet");
    h.get_by_label_contains("once an hour");
    assert!(!has(&h, "Sent:"));
    // Garbage in the database is the same as nothing, never a crash.
    assert!(NotifyInfo::parse("not json").is_none());
    assert!(NotifyInfo::parse(&"x".repeat(200_000)).is_none());
}
