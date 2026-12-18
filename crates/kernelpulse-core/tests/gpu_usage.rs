//! GPU use: instance names, figures per process and in total, pace of the readings.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kernelpulse_core::gpu_usage::{
    DrmClient, EngineTime, EngineTimes, GpuReader, GpuSampler, Pace, busy_percent, drm_usage,
    engine_shares, engine_usage, parse_engine_instance, parse_engine_times, parse_fdinfo,
};
use kernelpulse_core::model::GpuUsage;

/// Instance name of the "GPU Engine" counters, as Windows writes it.
fn instance(pid: u32, luid: u32, engine: u32, kind: &str) -> String {
    format!("pid_{pid}_luid_0x00000000_0x{luid:08X}_phys_0_eng_{engine}_engtype_{kind}")
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

// ---------------------------------------------------------------------------------------------
// Windows: engine counters

#[test]
fn instance_name_gives_pid_engine_and_kind() {
    let name = instance(10940, 0x302b0, 3, "Video Engine 1");
    let e = parse_engine_instance(&name).unwrap();
    assert_eq!(e.pid, 10940);
    assert_eq!(e.adapter, "luid_0x00000000_0x000302B0_phys_0");
    assert_eq!(e.engine, "luid_0x00000000_0x000302B0_phys_0_eng_3");
    assert_eq!(e.kind, "Video Engine 1");
    // Some drivers leave the kind of an engine empty.
    let name = instance(4, 1, 0, "");
    assert_eq!(parse_engine_instance(&name).unwrap().kind, "");
}

#[test]
fn malformed_instance_names_are_ignored() {
    for name in [
        "",
        "_Total",
        "pid_",
        "pid_x_luid_0x0_0x1_phys_0_eng_0_engtype_3D",
        "pid_99999999999_luid_0x0_0x1_phys_0_eng_0_engtype_3D",
        "pid_12",
        "pid_12_luid_0x0_0x1_phys_0",
        "pid_12_luid_0x0_0x1_phys_0_engtype_3D",
        "pid_é_eng_0_engtype_3D",
    ] {
        assert!(parse_engine_instance(name).is_none(), "{name}");
    }
}

/// The block of data Windows returns for `instances`, taken at `at`. A `None` value is an instance
/// whose figure could not be read.
fn counter_block(at: i64, instances: &[(&str, Option<i64>)]) -> Vec<u8> {
    let mut items = Vec::new();
    for (name, value) in instances {
        let mut text: Vec<u8> = name
            .encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect();
        text.resize(text.len().next_multiple_of(8), 0);
        items.extend((8 + text.len() as u32).to_le_bytes());
        items.extend(5768u32.to_le_bytes());
        items.extend(text);
        items.extend(if value.is_some() { 8u32 } else { 4 }.to_le_bytes());
        items.extend(16u32.to_le_bytes());
        items.extend(value.unwrap_or(1168).to_le_bytes());
    }
    let mut block = Vec::new();
    block.extend((72 + items.len() as u32).to_le_bytes());
    block.extend(1u32.to_le_bytes());
    for n in [3_790_623_198_655, at, 10_000_000] {
        block.extend(i64::to_le_bytes(n));
    }
    block.extend([0; 16]); // SystemTime
    for n in [0, 4, 24 + items.len() as u32, 0] {
        block.extend(u32::to_le_bytes(n));
    }
    block.extend((8 + items.len() as u32).to_le_bytes());
    block.extend((instances.len() as u32).to_le_bytes());
    block.extend(items);
    block
}

#[test]
fn counter_block_gives_the_time_of_every_instance() {
    let block = counter_block(
        1_000,
        &[
            ("pid_1_a", Some(50)),
            ("pid_22_bc", None),
            ("pid_3_é", Some(7)),
        ],
    );
    let times = parse_engine_times(&block).unwrap();
    assert_eq!(times.at, 1_000);
    assert_eq!(
        times.busy,
        BTreeMap::from([("pid_1_a".to_string(), 50), ("pid_3_é".to_string(), 7)])
    );
}

#[test]
fn counter_block_cut_or_altered_never_panics() {
    let block = counter_block(1_000, &[("pid_1_a", Some(50)), ("pid_2_b", Some(60))]);
    for len in 0..block.len() {
        assert_eq!(parse_engine_times(&block[..len]), None, "cut at {len}");
    }
    for at in 0..block.len() {
        for value in [0, 1, 0x7f, 0xff] {
            let mut altered = block.clone();
            altered[at] = value;
            let _ = parse_engine_times(&altered);
        }
    }
    // An error instead of the instances, or no instance at all.
    let mut failed = block.clone();
    failed[48] = 2;
    assert_eq!(parse_engine_times(&failed), None);
    assert_eq!(parse_engine_times(&counter_block(1_000, &[])), None);
}

#[test]
fn share_is_the_busy_time_over_the_interval() {
    let times = |at, busy: &[(&str, i64)]| EngineTimes {
        at,
        busy: busy.iter().map(|&(n, t)| (n.to_string(), t)).collect(),
    };
    let prev = times(1_000, &[("a", 500), ("reused", 900), ("gone", 5)]);
    let cur = times(3_000, &[("a", 1_000), ("reused", 10), ("new", 1_500)]);
    assert_eq!(engine_shares(&prev, &cur), [("a".to_string(), 25.0)]);
    assert!(engine_shares(&cur, &cur).is_empty(), "no time has passed");
}

#[test]
fn process_use_is_the_busiest_kind_with_its_engines_added() {
    let usage = engine_usage(&[
        (instance(10, 1, 0, "3D"), 20.0),
        (instance(10, 1, 1, "3D"), 15.0),
        (instance(10, 1, 2, "VideoDecode"), 30.0),
        (instance(20, 1, 0, "3D"), 25.0),
    ])
    .unwrap();
    assert!(close(usage.per_process[&10], 35.0), "{usage:?}");
    assert!(close(usage.per_process[&20], 25.0), "{usage:?}");
    // Total: the busiest physical engine, all processes added (engine 0: 20 + 25).
    assert!(close(usage.total_pct, 45.0), "{usage:?}");
}

#[test]
fn figures_stay_between_0_and_100() {
    let usage = engine_usage(&[
        (instance(10, 1, 0, "3D"), 80.0),
        (instance(10, 1, 1, "3D"), 90.0),
        (instance(20, 1, 0, "3D"), 60.0),
        (instance(30, 1, 0, "3D"), -5.0),
        (instance(40, 1, 0, "3D"), f64::NAN),
        (instance(50, 1, 0, "3D"), f64::INFINITY),
    ])
    .unwrap();
    assert_eq!(usage.total_pct, 100.0);
    assert_eq!(usage.per_process, BTreeMap::from([(10, 100.0), (20, 60.0)]));
}

#[test]
fn idle_gpu_is_zero_and_lists_nobody() {
    let usage = engine_usage(&[(instance(10, 1, 0, "3D"), 0.0)]).unwrap();
    assert_eq!(usage, GpuUsage::default());
}

#[test]
fn no_instance_is_not_measured() {
    assert_eq!(engine_usage(&[]), None);
    assert_eq!(engine_usage(&[("_Total".into(), 12.0)]), None);
}

/// The neural processors publish "GPU Engine" counters too, with compute engines only.
#[test]
fn adapter_without_a_3d_engine_is_not_a_gpu() {
    let npu = (instance(10, 2, 0, "Compute"), 90.0);
    assert_eq!(engine_usage(std::slice::from_ref(&npu)), None);
    let usage = engine_usage(&[
        npu,
        (instance(10, 1, 0, "3d"), 5.0),
        (instance(10, 1, 4, "Compute"), 7.0),
    ])
    .unwrap();
    assert!(close(usage.total_pct, 7.0), "{usage:?}");
    assert!(close(usage.per_process[&10], 7.0), "{usage:?}");
}

// ---------------------------------------------------------------------------------------------
// Linux: DRM clients

const FDINFO: &str = "pos:\t0\nflags:\t02100002\nmnt_id:\t26\nino:\t632\n\
    drm-driver:\ti915\ndrm-client-id:\t18\ndrm-pdev:\t0000:00:02.0\n\
    drm-total-system0:\t125 MiB\n\
    drm-engine-render:\t25662044495 ns\ndrm-engine-copy:\t0 ns\n\
    drm-engine-video:\t100 ns\ndrm-engine-capacity-video:\t2\n";

fn client(pid: u32, engines: &[(&str, u64, u32)]) -> DrmClient {
    DrmClient {
        pid,
        engines: engines
            .iter()
            .map(|&(name, busy_ns, capacity)| (name.to_string(), EngineTime { busy_ns, capacity }))
            .collect(),
    }
}

fn key(id: &str) -> (String, String) {
    ("0000:00:02.0".into(), id.into())
}

#[test]
fn fdinfo_gives_client_and_engine_times() {
    let (id, engines) = parse_fdinfo(FDINFO).unwrap();
    assert_eq!(id, key("18"));
    let time = |busy_ns, capacity| EngineTime { busy_ns, capacity };
    assert_eq!(
        engines,
        BTreeMap::from([
            ("copy".to_string(), time(0, 1)),
            ("render".to_string(), time(25_662_044_495, 1)),
            ("video".to_string(), time(100, 2)),
        ])
    );
}

#[test]
fn fdinfo_without_client_or_engine_times_is_ignored() {
    assert!(parse_fdinfo("pos:\t0\nflags:\t02\n").is_none());
    assert!(parse_fdinfo("drm-driver:\tx\ndrm-engine-gfx:\t5 ns\n").is_none());
    assert!(parse_fdinfo("drm-driver:\tx\ndrm-client-id:\t5\n").is_none());
    // A driver that does not name its PCI device (embedded GPUs): the driver name stands for it.
    let (id, _) =
        parse_fdinfo("drm-driver:\tmsm\ndrm-client-id:\t5\ndrm-engine-gpu:\t5 ns\n").unwrap();
    assert_eq!(id, ("msm".to_string(), "5".to_string()));
}

#[test]
fn drm_use_is_the_engine_time_over_the_interval() {
    let prev = BTreeMap::from([
        (
            key("1"),
            client(10, &[("render", 1_000, 1), ("video", 0, 2)]),
        ),
        (key("2"), client(20, &[("render", 500, 1)])),
    ]);
    let cur = BTreeMap::from([
        (
            key("1"),
            client(
                10,
                &[("render", 500_001_000, 1), ("video", 1_600_000_000, 2)],
            ),
        ),
        (key("2"), client(20, &[("render", 400_000_500, 1)])),
    ]);
    let usage = drm_usage(&prev, &cur, 2.0);
    // Two video engines: 1.6 s out of 2 × 2 s.
    assert!(close(usage.per_process[&10], 40.0), "{usage:?}");
    assert!(close(usage.per_process[&20], 20.0), "{usage:?}");
    assert!(close(usage.total_pct, 45.0), "render: 25 + 20, {usage:?}");
}

#[test]
fn drm_client_new_or_reset_or_reused_counts_from_the_next_reading() {
    let prev = BTreeMap::from([
        (key("1"), client(10, &[("render", 9_000_000_000, 1)])),
        (key("2"), client(20, &[("render", 0, 1)])),
    ]);
    let cur = BTreeMap::from([
        (key("1"), client(10, &[("render", 5, 1)])),
        (key("2"), client(21, &[("render", 1_000_000_000, 1)])),
        (key("3"), client(30, &[("render", 1_000_000_000, 1)])),
    ]);
    assert_eq!(drm_usage(&prev, &cur, 1.0), GpuUsage::default());
    assert_eq!(drm_usage(&prev, &prev, 0.0), GpuUsage::default());
}

#[test]
fn busy_percent_reads_the_busiest_card() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(busy_percent(dir.path()), None);
    assert_eq!(busy_percent(&dir.path().join("missing")), None);
    for (card, value) in [
        ("card0", "12\n"),
        ("card1", "63\n"),
        ("card2", "garbage"),
        ("card0-DP-1", "99\n"),
        ("renderD128", "98\n"),
    ] {
        let device = dir.path().join(card).join("device");
        std::fs::create_dir_all(&device).unwrap();
        std::fs::write(device.join("gpu_busy_percent"), value).unwrap();
    }
    assert_eq!(busy_percent(dir.path()), Some(63.0));
}

// ---------------------------------------------------------------------------------------------
// Pace and sampler

#[test]
fn cheap_readings_are_taken_every_time() {
    let mut pace = Pace::default();
    for i in 0..5 {
        let now = f64::from(i) * 0.5;
        assert!(pace.due(now));
        pace.record(now, 0.004);
    }
}

#[test]
fn costly_readings_are_spaced_out_then_come_back() {
    let mut pace = Pace::default();
    pace.record(100.0, 0.020);
    assert!(!pace.due(109.0), "20 ms: one reading every 10 s");
    assert!(pace.due(110.5));
    // Never further apart than 30 s, whatever the cost.
    let mut slow = Pace::default();
    slow.record(0.0, 2.0);
    assert!(!slow.due(29.0));
    assert!(slow.due(30.0));
    // Cheap again: the average follows.
    for i in 1..20 {
        pace.record(100.0 + f64::from(i) * 30.0, 0.001);
    }
    assert!(pace.due(100.0 + 19.0 * 30.0));
}

/// Answers one prepared reading per call, and counts the calls.
struct Script {
    answers: Vec<Option<GpuUsage>>,
    calls: Arc<Mutex<usize>>,
    cost: Duration,
}

impl GpuReader for Script {
    fn read(&mut self, _now_mono: f64) -> Option<GpuUsage> {
        std::thread::sleep(self.cost);
        *self.calls.lock().unwrap() += 1;
        self.answers.remove(0)
    }
}

fn use_of(pct: f32) -> Option<GpuUsage> {
    Some(GpuUsage {
        total_pct: pct,
        per_process: BTreeMap::from([(10, pct)]),
    })
}

fn scripted(answers: Vec<Option<GpuUsage>>, cost_ms: u64) -> (GpuSampler, Arc<Mutex<usize>>) {
    let calls = Arc::new(Mutex::new(0));
    let sampler = GpuSampler::with_reader(Box::new(Script {
        answers,
        calls: calls.clone(),
        cost: Duration::from_millis(cost_ms),
    }));
    (sampler, calls)
}

#[test]
fn counters_that_vanish_are_not_measured_then_come_back() {
    let (mut sampler, _) = scripted(vec![None, use_of(10.0), None, use_of(20.0)], 0);
    assert_eq!(sampler.sample(0.0), None);
    // Far apart, so that a slow machine spacing the readings out does not matter.
    assert_eq!(sampler.sample(100.0), use_of(10.0));
    assert_eq!(sampler.sample(200.0), None, "never the old figure");
    assert_eq!(sampler.sample(300.0), use_of(20.0));
}

#[test]
fn costly_reading_is_reused_between_two_readings() {
    let (mut sampler, calls) = scripted(vec![use_of(10.0), use_of(20.0)], 20);
    assert_eq!(sampler.sample(0.0), use_of(10.0));
    assert_eq!(sampler.sample(1.0), use_of(10.0));
    assert_eq!(sampler.sample(5.0), use_of(10.0));
    assert_eq!(*calls.lock().unwrap(), 1);
    assert_eq!(sampler.sample(40.0), use_of(20.0));
}

/// Reads the real counters of this machine and prints the figures and the cost:
/// `cargo test -p kernelpulse-core --test gpu_usage -- --ignored --nocapture`.
#[test]
#[ignore = "needs a GPU; prints figures for a person to read"]
fn real_counters_figures_and_cost() {
    use kernelpulse_core::gpu_usage::{detect_source, system_reader};
    use sysinfo::{ProcessesToUpdate, System};

    const READINGS: u32 = 60;

    let me = sysinfo::get_current_pid().unwrap();
    let mut sys = System::new().unwrap();
    let mut own = || {
        sys.refresh_processes(ProcessesToUpdate::Some(&[me]), true);
        let p = sys.process(me).unwrap();
        (p.memory() / 1024, p.accumulated_cpu_time())
    };
    let (mem_before, _) = own();
    let origin = Instant::now();
    let mut reader = system_reader();
    assert_eq!(reader.read(0.0), None, "the first reading is only a base");
    println!("opening: {:?}", origin.elapsed());

    let (_, cpu_before) = own();
    let (mut wall, mut worst) = (Duration::ZERO, Duration::ZERO);
    for i in 0..READINGS {
        std::thread::sleep(Duration::from_millis(200));
        let start = Instant::now();
        let usage = reader.read(origin.elapsed().as_secs_f64());
        let cost = start.elapsed();
        wall += cost;
        worst = worst.max(cost);
        let usage = usage.expect("a real GPU is measured");
        if i % 6 == 0 {
            println!("total {:5.1} %, {:?}", usage.total_pct, usage.per_process);
        }
        assert!((0.0..=100.0).contains(&usage.total_pct));
        assert!(usage.per_process.values().all(|p| *p > 0.0 && *p <= 100.0));
    }
    let (mem_after, cpu_after) = own();
    println!(
        "reading: average {:?}, worst {worst:?}, processor {:.2} ms; memory {mem_before} KiB -> {mem_after} KiB",
        wall / READINGS,
        (cpu_after - cpu_before) as f64 / f64::from(READINGS),
    );
    println!("source: {:?}", detect_source());
}
