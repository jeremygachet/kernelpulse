//! Applications active at an instant, top application of a period, and the idle helpers of the
//! timeline.

use kernelpulse_core::config::Os;
use kernelpulse_core::diag::CapStatus;
use kernelpulse_core::diag::activity::{IDLE_THRESHOLD_SECS, IdleTracker, idle_capability};
use kernelpulse_core::history::curve::Measure;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::history::store::persist::ProcessRow;

fn row(pid: u32, name: &str, cpu: f32, mem_mib: u64, read: f64, write: f64) -> ProcessRow {
    ProcessRow {
        pid,
        name: name.to_string(),
        cpu,
        mem: mem_mib << 20,
        read_bps: read,
        write_bps: write,
    }
}

/// Three applications: `firefox` and `code` run around t = 1000, `cargo` only around t = 5000.
fn fixture() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().expect("temp dir");
    let mut store = Store::open(&dir.path().join("history.sqlite3")).expect("store");
    for (ts, ff_cpu) in [(1000.0, 40.0), (1010.0, 50.0)] {
        store
            .record_process_rows(
                ts,
                &[
                    row(10, "firefox", ff_cpu, 1400, 1000.0, 500.0),
                    // A second instance of the same program: the figures are added up.
                    row(11, "firefox", 5.0, 400, 0.0, 0.0),
                    row(20, "code", 10.0, 900, 200.0, 100.0),
                ],
            )
            .expect("record");
    }
    store
        .record_process_rows(5000.0, &[row(30, "cargo", 90.0, 200, 5000.0, 0.0)])
        .expect("record");
    (dir, store)
}

#[test]
fn apps_at_returns_apps_active_at_instant() {
    let (_dir, store) = fixture();
    let apps = store.apps_at(1005.0, 30.0).expect("apps_at");
    let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(
        names,
        ["firefox", "code"],
        "most CPU first, cargo is not active"
    );
    assert!(
        (apps[0].avg_cpu - 50.0).abs() < 1e-6,
        "instances are added up"
    );
    assert!((apps[0].max_cpu - 55.0).abs() < 1e-6);
    assert_eq!(apps[1].samples, 2);

    // Far from every sample: nobody.
    assert!(store.apps_at(3000.0, 30.0).expect("apps_at").is_empty());
}

#[test]
fn top_app_in_range_is_highest_cpu() {
    let (_dir, store) = fixture();
    let top = store
        .top_app_in((900.0, 1100.0))
        .expect("top_app_in")
        .expect("an application");
    assert_eq!(top.name, "firefox");

    let top = store
        .top_app_in((0.0, 6000.0))
        .expect("top_app_in")
        .expect("an application");
    assert_eq!(top.name, "cargo", "90 % beats 50 % and 10 %");

    assert!(
        store
            .top_app_in((2000.0, 3000.0))
            .expect("top_app_in")
            .is_none()
    );
    // A reversed range is tolerated.
    let top = store.top_app_in((1100.0, 900.0)).expect("top_app_in");
    assert_eq!(top.map(|a| a.name), Some("firefox".to_string()));
}

#[test]
fn disk_curve_adds_reads_and_writes_of_every_program() {
    let (_dir, store) = fixture();
    let curve = store
        .curve(Measure::Disk, (900.0, 1100.0), 10, &[], &[])
        .expect("disk curve");
    assert!(!curve.is_empty());
    // 1000 + 500 + 200 + 100 = 1800 bytes/s at both instants.
    for p in &curve {
        assert!((p.values[0] - 1800.0).abs() < 1e-6, "got {p:?}");
    }
}

#[test]
fn idle_capability_is_unavailable_on_linux_with_a_reason() {
    let cap = idle_capability(Os::Linux);
    assert_eq!(cap.status, CapStatus::Unavailable);
    assert_eq!(cap.reason.as_deref(), Some("not_supported_on_os"));
    assert_eq!(idle_capability(Os::Windows).status, CapStatus::Available);
}

#[test]
fn idle_tracker_records_one_span_per_idle_period() {
    let mut t = IdleTracker::new();
    // Active, then 2 minutes without input, still idle 30 s later, then back.
    t.update(1000.0, Some(2.0));
    t.update(1130.0, Some(IDLE_THRESHOLD_SECS + 60.0));
    t.update(1160.0, Some(IDLE_THRESHOLD_SECS + 90.0));
    t.update(1170.0, Some(1.0));
    assert_eq!(t.spans().len(), 1);
    let (start, end) = t.spans()[0];
    assert!((start - (1130.0 - IDLE_THRESHOLD_SECS - 60.0)).abs() < 1e-6);
    assert!((end - 1160.0).abs() < 1e-6);

    // Unknown idle time never opens a span.
    t.update(1200.0, None);
    assert_eq!(t.spans().len(), 1);
}
