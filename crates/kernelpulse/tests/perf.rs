//! Owned by T17: the interface costs next to nothing when nobody looks at it, and reads the
//! priority of a process only for the rows that are on screen.

mod common;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use eframe::egui::{self, ViewportInfo};
use kernelpulse::ui::live::{LiveLink, LiveSource, Visibility};
use kernelpulse::ui::process_table::{PRIORITY_TTL, PriorityCache, PriorityProvider};
use kernelpulse::ui::{App, should_subscribe};
use kernelpulse_core::config::Settings;
use kernelpulse_core::ipc::LiveState;
use kernelpulse_core::ipc::client::PeerPolicy;
use kernelpulse_core::ipc::server::{IpcServer, ServerConfig};
use kernelpulse_core::ipc::transport::Endpoint;
use kernelpulse_core::model::{Pid, ProcInfo, ProcState};

/// A provider that counts how often it is asked.
struct Counting {
    calls: Arc<AtomicUsize>,
}

impl PriorityProvider for Counting {
    fn priority(&self, pid: Pid) -> Option<i32> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Some(i32::try_from(pid % 40).unwrap_or(0) - 20)
    }
}

fn counting() -> (Counting, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    (
        Counting {
            calls: calls.clone(),
        },
        calls,
    )
}

fn process(pid: Pid) -> ProcInfo {
    ProcInfo {
        pid,
        ppid: Some(1),
        name: format!("proc-{pid}"),
        exe: None,
        cmd: Vec::new(),
        user: Some("alice".into()),
        state: ProcState::Sleeping,
        cpu: 0.0,
        mem: 1 << 20,
        vmem: 1 << 21,
        threads: Some(1),
        read_bps: 0.0,
        write_bps: 0.0,
        start_time: 0,
        run_time: 60,
        // As the sampler delivers it: the priority is not read.
        nice: None,
    }
}

#[test]
fn priority_queried_only_for_visible_rows() {
    let mut snapshot = common::fixture_snapshot();
    snapshot.processes = (1..=1000).map(process).collect();
    let mut app = App::new_for_test(
        common::test_settings(None),
        snapshot,
        common::temp_db_path(),
    );
    let (provider, calls) = counting();
    app.set_priority_provider(Box::new(provider));

    let mut harness = common::harness(app);
    harness.run();

    let n = calls.load(Ordering::SeqCst);
    assert!(n > 0, "the priority of the visible rows is not read at all");
    assert!(
        n <= 40,
        "{n} priority reads for 1000 processes: only the 40 visible rows may be read"
    );
}

#[test]
fn priority_cache_expires_after_5s() {
    assert_eq!(PRIORITY_TTL, Duration::from_secs(5));
    let (provider, calls) = counting();
    let mut cache = PriorityCache::new(Box::new(provider));
    let t0 = Instant::now();

    assert_eq!(cache.get(7, t0), Some(7 - 20));
    assert_eq!(cache.get(7, t0 + Duration::from_millis(4900)), Some(7 - 20));
    assert_eq!(calls.load(Ordering::SeqCst), 1, "served from the cache");

    cache.get(7, t0 + Duration::from_secs(5));
    assert_eq!(calls.load(Ordering::SeqCst), 2, "read again once expired");
    // The new reading starts a new period.
    cache.get(7, t0 + Duration::from_secs(9));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn priority_known_rows_sort_before_unknown_ones() {
    use kernelpulse::ui::process_table::compare_priority;
    use std::cmp::Ordering::{Equal, Greater, Less};

    assert_eq!(compare_priority(Some(-5), Some(3), false), Less);
    assert_eq!(compare_priority(Some(-5), Some(3), true), Greater);
    // A row whose priority was never read goes last, whatever the direction.
    assert_eq!(compare_priority(Some(3), None, false), Less);
    assert_eq!(compare_priority(Some(3), None, true), Less);
    assert_eq!(compare_priority(None, Some(3), false), Greater);
    assert_eq!(compare_priority(None, Some(3), true), Greater);
    assert_eq!(compare_priority(None, None, true), Equal);
}

#[test]
fn priority_peek_never_reads() {
    let (provider, calls) = counting();
    let mut cache = PriorityCache::new(Box::new(provider));
    let t0 = Instant::now();
    assert_eq!(cache.peek(9), None);
    cache.get(9, t0);
    assert_eq!(cache.peek(9), Some(9 - 20));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn should_subscribe_false_when_minimized() {
    let info = ViewportInfo {
        minimized: Some(true),
        ..Default::default()
    };
    assert!(!should_subscribe(&info));
}

#[test]
fn should_subscribe_false_when_hidden() {
    let info = ViewportInfo {
        occluded: Some(true),
        ..Default::default()
    };
    assert!(!should_subscribe(&info));
}

#[test]
fn should_subscribe_true_when_visible() {
    assert!(should_subscribe(&ViewportInfo::default()));
    let info = ViewportInfo {
        minimized: Some(false),
        occluded: Some(false),
        focused: Some(false),
        ..Default::default()
    };
    assert!(
        should_subscribe(&info),
        "an unfocused window is still visible"
    );
}

#[test]
fn hidden_window_requests_no_repaint() {
    let ctx = egui::Context::default();
    let requests = Arc::new(AtomicUsize::new(0));
    let counter = requests.clone();
    ctx.set_request_repaint_callback(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    let visibility = Visibility::new();

    visibility.set(false);
    visibility.request_repaint(&ctx);
    visibility.request_repaint_after(&ctx, Duration::from_millis(250));
    assert_eq!(requests.load(Ordering::SeqCst), 0, "nothing to repaint");

    visibility.set(true);
    visibility.request_repaint(&ctx);
    assert_eq!(requests.load(Ordering::SeqCst), 1);
}

#[test]
fn window_state_reaches_the_live_source() {
    let app = common::test_app(None);
    let visible = app.collector.visible.clone();
    let mut harness = common::harness(app);
    harness.run();
    assert!(visible.is_visible());

    harness
        .input_mut()
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .minimized = Some(true);
    harness.step();
    assert!(!visible.is_visible(), "a minimized window is not watched");

    harness
        .input_mut()
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .minimized = Some(false);
    harness.step();
    assert!(visible.is_visible());
}

/// Waits up to `secs` seconds for the source to deliver a state.
fn wait_for_view(source: &mut LiveSource, secs: u64) -> Option<kernelpulse::ui::live::LiveView> {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if let Some(view) = source.latest() {
            return Some(view);
        }
    }
    None
}

#[test]
fn hidden_window_unsubscribes_from_the_collector() {
    let dir = tempfile::tempdir().unwrap();
    let name = format!(
        "kernelpulse-test-{}",
        dir.path().file_name().unwrap().to_string_lossy()
    );
    let endpoint = Endpoint::in_dir(dir.path(), &name);
    let live = Arc::new(RwLock::new(LiveState::from_snapshot(
        common::fixture_snapshot(),
    )));
    let mut config = ServerConfig::new(
        live.clone(),
        Arc::new(AtomicU32::new(1000)),
        Arc::new(RwLock::new(Settings::default())),
        Arc::new(AtomicBool::new(false)),
    );
    config.endpoint = endpoint.clone();
    let _server = IpcServer::start(config).unwrap();
    let link = LiveLink {
        endpoint,
        policy: PeerPolicy {
            expected_exes: vec![std::env::current_exe().unwrap()],
            expected_sha256: None,
        },
    };

    let mut source = LiveSource::connect(&link, 1000);
    assert!(matches!(source, LiveSource::Collector { .. }));
    assert!(wait_for_view(&mut source, 5).is_some(), "first state");

    // Minimized: a new sample is published, and nothing reaches the interface.
    source.set_subscribed(false);
    live.write().unwrap().snapshot.system.ts += 10.0;
    assert!(
        wait_for_view(&mut source, 3).is_none(),
        "the collector still pushes to a hidden window"
    );

    // Shown again: the current state arrives at once.
    source.set_subscribed(true);
    let view = wait_for_view(&mut source, 5).expect("state after resuming");
    assert!((view.snapshot.system.ts - (common::FIXTURE_TS + 10.0)).abs() < 1e-6);
}
