//! Time gaps (suspend / resume of the machine): no absurd rate, no false sustained anomaly.

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kernelpulse_core::analyzer::{Analyzer, AnomalyKind, Severity};
use kernelpulse_core::config::Settings;
use kernelpulse_core::history::History;
use kernelpulse_core::model::{ProcEvent, ProcInfo, ProcState, Snapshot, SystemStats};
use kernelpulse_core::sampler::{Clock, Sampler};

const BASE_WALL: f64 = 1_700_000_000.0;
const THREE_HOURS: f64 = 3.0 * 3600.0;
const MEM_TOTAL: u64 = 16 << 30;

/// Clock that only moves when the test says so.
#[derive(Clone)]
struct TestClock(Arc<AtomicU64>);

impl TestClock {
    fn new() -> Self {
        Self(Arc::new(AtomicU64::new(0f64.to_bits())))
    }

    fn advance(&self, secs: f64) {
        let now = f64::from_bits(self.0.load(Ordering::SeqCst));
        self.0.store((now + secs).to_bits(), Ordering::SeqCst);
    }

    fn elapsed(&self) -> f64 {
        f64::from_bits(self.0.load(Ordering::SeqCst))
    }
}

impl Clock for TestClock {
    fn now_wall(&self) -> f64 {
        BASE_WALL + self.elapsed()
    }

    fn now_mono(&self) -> f64 {
        self.elapsed()
    }
}

/// Writes and syncs 8 MiB so that the storage layer counts written bytes for this process.
fn write_some_io(dir: &std::path::Path) {
    let mut f = std::fs::File::create(dir.join("io.bin")).unwrap();
    f.write_all(&vec![7u8; 8 << 20]).unwrap();
    f.sync_all().unwrap();
}

#[test]
fn rates_stay_finite_after_clock_gap() {
    let dir = tempfile::tempdir().unwrap();
    let clock = TestClock::new();
    let mut sampler = Sampler::with_clock(Box::new(clock.clone())).unwrap();
    let me = std::process::id();

    write_some_io(dir.path());
    clock.advance(5.0);
    let normal = sampler.sample();

    write_some_io(dir.path());
    clock.advance(THREE_HOURS);
    let gapped = sampler.sample();

    for p in &gapped.processes {
        assert!(
            p.read_bps.is_finite() && p.read_bps >= 0.0,
            "read rate of {}",
            p.name
        );
        assert!(
            p.write_bps.is_finite() && p.write_bps >= 0.0,
            "write rate of {}",
            p.name
        );
    }
    let own = |s: &Snapshot| {
        s.processes
            .iter()
            .find(|p| p.pid == me)
            .map(|p| (p.read_bps, p.write_bps))
            .expect("the test process is listed")
    };
    let (read_normal, write_normal) = own(&normal);
    let (read_gap, write_gap) = own(&gapped);
    assert!(read_gap <= read_normal, "{read_gap} > {read_normal}");
    assert!(write_gap <= write_normal, "{write_gap} > {write_normal}");
    if write_normal > 0.0 {
        // The same amount of data over 3 h is a tiny rate, not a burst.
        assert!(write_gap < write_normal / 100.0);
    }
}

fn busy_process(pid: u32) -> ProcInfo {
    ProcInfo {
        pid,
        ppid: Some(1),
        name: "busy".into(),
        exe: None,
        cmd: vec![],
        user: None,
        state: ProcState::Running,
        cpu: 100.0,
        mem: 1 << 20,
        vmem: 0,
        threads: None,
        read_bps: 80.0 * 1024.0 * 1024.0,
        write_bps: 80.0 * 1024.0 * 1024.0,
        start_time: 1,
        run_time: 0,
        nice: None,
    }
}

fn busy_snapshot(ts: f64) -> Snapshot {
    Snapshot {
        extras: Default::default(),
        system: SystemStats {
            ts,
            cpu_total: 100.0,
            mem_total: MEM_TOTAL,
            mem_used: 1 << 30,
            ..Default::default()
        },
        processes: vec![busy_process(7)],
    }
}

fn run_analyzer(h: &History, analyzer: &mut Analyzer, events: &[ProcEvent]) {
    let cfg = Settings::default();
    analyzer.run(h, events, MEM_TOTAL, &cfg);
}

/// 120 s of sustained load, a gap, then one more busy sample.
fn gap_scenario(window_secs: f64, gap_secs: f64) {
    let mut h = History::new(window_secs);
    h.set_expected_interval(5.0);
    let mut analyzer = Analyzer::new();

    // 120 s at 100 % CPU and heavy I/O: both conditions are legitimately sustained.
    let mut t = BASE_WALL;
    for _ in 0..=24 {
        let ev = h.push(&busy_snapshot(t));
        run_analyzer(&h, &mut analyzer, &ev);
        t += 5.0;
    }
    let before = &analyzer.active;
    assert!(
        before
            .iter()
            .any(|a| a.kind == AnomalyKind::SustainedCpu && a.severity == Severity::Critical),
        "precondition: 120 s at 100 % is a critical sustained CPU, got {before:?}"
    );
    assert!(before.iter().any(|a| a.kind == AnomalyKind::IoStorm));

    // The machine sleeps for 3 h, then one more busy sample arrives.
    t = BASE_WALL + 120.0 + gap_secs;
    let ev = h.push(&busy_snapshot(t));
    run_analyzer(&h, &mut analyzer, &ev);

    assert!(
        analyzer
            .active
            .iter()
            .all(|a| a.severity != Severity::Critical),
        "a gap must not turn two busy periods into one critical window: {:?}",
        analyzer.active
    );
    assert!(
        analyzer
            .active
            .iter()
            .all(|a| a.kind != AnomalyKind::IoStorm && a.kind != AnomalyKind::SustainedCpu),
        "nothing is sustained yet after the gap: {:?}",
        analyzer.active
    );
    assert_eq!(h.series(7).unwrap().samples.len(), 1, "series restart");
    assert_eq!(h.system.len(), 1, "system buffer restarts");

    // The sustained duration restarts from zero: it takes 30 s again to raise a warning.
    for _ in 0..6 {
        t += 5.0;
        let ev = h.push(&busy_snapshot(t));
        run_analyzer(&h, &mut analyzer, &ev);
    }
    let cpu: Vec<_> = analyzer
        .active
        .iter()
        .filter(|a| a.kind == AnomalyKind::SustainedCpu)
        .collect();
    assert_eq!(cpu.len(), 1, "{:?}", analyzer.active);
    assert_eq!(cpu[0].severity, Severity::Warning);
    assert!(cpu[0].message.contains("30 s"), "{}", cpu[0].message);
}

#[test]
fn analyzer_gap_resets_sustained_windows() {
    // A long memory window keeps the old samples: only the gap detection can reset them.
    gap_scenario(6.0 * 3600.0, THREE_HOURS);
}

#[test]
fn analyzer_gap_shorter_than_the_window_resets_too() {
    // Default 10 min window, 5 min of suspend: the old samples are still inside the window.
    gap_scenario(600.0, 300.0);
}

#[test]
fn gap_threshold_follows_the_expected_interval() {
    // Expected interval 60 s: a 150 s step is below max(3 x 60, 30) = 180 s, not a gap.
    let mut h = History::new(3600.0);
    h.set_expected_interval(60.0);
    h.push(&busy_snapshot(BASE_WALL));
    h.push(&busy_snapshot(BASE_WALL + 150.0));
    assert_eq!(h.series(7).unwrap().samples.len(), 2);
    h.push(&busy_snapshot(BASE_WALL + 150.0 + 181.0));
    assert_eq!(h.series(7).unwrap().samples.len(), 1);

    // Default interval: the floor of 30 s applies.
    let mut h = History::new(3600.0);
    h.push(&busy_snapshot(BASE_WALL));
    h.push(&busy_snapshot(BASE_WALL + 29.0));
    assert_eq!(h.series(7).unwrap().samples.len(), 2);
    h.push(&busy_snapshot(BASE_WALL + 29.0 + 31.0));
    assert_eq!(h.series(7).unwrap().samples.len(), 1);
}

#[test]
fn clock_stepping_backwards_restarts_the_series() {
    let mut h = History::new(3600.0);
    h.push(&busy_snapshot(BASE_WALL + 100.0));
    h.push(&busy_snapshot(BASE_WALL + 105.0));
    h.push(&busy_snapshot(BASE_WALL));
    assert_eq!(h.series(7).unwrap().samples.len(), 1);
    assert_eq!(h.system.len(), 1);
}
