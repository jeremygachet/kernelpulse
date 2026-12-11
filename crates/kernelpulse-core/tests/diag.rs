//! Tests of the diagnostic inventory, the `/proc/stat` parser and the activity rates (T07).

use kernelpulse_core::diag::activity::{ActivityTracker, Counters, NetCounter};
use kernelpulse_core::diag::inventory::{GpuProbe, inventory, select_gpu};
use kernelpulse_core::diag::procstat::{
    CpuTimes, ProcStat, breakdown, parse_diskstats, parse_meminfo_cache, parse_net_dev,
    parse_proc_stat, parse_vmstat,
};
use kernelpulse_core::model::CpuBreakdown;
use kernelpulse_core::sampler::Sampler;
use proptest::prelude::*;

const STAT_A: &str = include_str!("fixtures/proc_stat_8core_a.txt");
const STAT_B_IOWAIT: &str = include_str!("fixtures/proc_stat_8core_b_iowait.txt");
const STAT_OLD_KERNEL: &str = include_str!("fixtures/proc_stat_old_kernel.txt");
const VMSTAT: &str = include_str!("fixtures/proc_vmstat_a.txt");
const MEMINFO: &str = include_str!("fixtures/proc_meminfo_a.txt");
const NET_DEV: &str = include_str!("fixtures/proc_net_dev_a.txt");
const DISKSTATS: &str = include_str!("fixtures/proc_diskstats_a.txt");

fn sum(b: &CpuBreakdown) -> f32 {
    b.user + b.system + b.iowait + b.irq + b.steal + b.idle
}

#[test]
fn parse_proc_stat_reads_all_cpus() {
    let stat = parse_proc_stat(STAT_A).unwrap();
    // One aggregate line plus eight cores.
    assert_eq!(stat.cpus.len(), 9);
    assert_eq!(stat.cores().len(), 8);
    assert_eq!(stat.total().user, 8280);
    assert_eq!(stat.cores()[0].idle, 20_000);
    assert_eq!(stat.ctxt, Some(5_000_000));
}

#[test]
fn parse_proc_stat_accepts_old_kernels_with_four_columns() {
    let stat = parse_proc_stat(STAT_OLD_KERNEL).unwrap();
    assert_eq!(stat.cpus.len(), 2);
    assert_eq!(stat.total().iowait, 0);
    assert_eq!(stat.total().steal, 0);
    assert_eq!(stat.ctxt, Some(42));
}

#[test]
fn parse_proc_stat_rejects_garbage() {
    assert!(parse_proc_stat("").is_err());
    assert!(parse_proc_stat("intr 1 2 3\nctxt 5\n").is_err());
    assert!(parse_proc_stat("cpu  1 two 3 4\n").is_err());
    assert!(parse_proc_stat("cpu  1 2\n").is_err());
}

#[test]
fn breakdown_sums_to_100() {
    let a = parse_proc_stat(STAT_A).unwrap();
    let b = parse_proc_stat(STAT_B_IOWAIT).unwrap();
    let br = breakdown(&a, &b);
    assert!((sum(&br) - 100.0).abs() < 0.1, "sum was {}", sum(&br));
}

#[test]
fn breakdown_iowait_detected() {
    let a = parse_proc_stat(STAT_A).unwrap();
    let b = parse_proc_stat(STAT_B_IOWAIT).unwrap();
    let br = breakdown(&a, &b);
    // Per core: 200 user, 100 system, 300 idle, 350 iowait, 10 irq + 20 softirq, 20 steal.
    assert!((br.iowait - 35.0).abs() < 0.1, "iowait was {}", br.iowait);
    assert!((br.user - 20.0).abs() < 0.1, "user was {}", br.user);
    assert!((br.system - 10.0).abs() < 0.1);
    assert!((br.irq - 3.0).abs() < 0.1);
    assert!((br.steal - 2.0).abs() < 0.1);
    assert!((br.idle - 30.0).abs() < 0.1);
}

#[test]
fn breakdown_without_elapsed_time_is_all_idle() {
    let a = parse_proc_stat(STAT_A).unwrap();
    let br = breakdown(&a, &a);
    assert!((br.idle - 100.0).abs() < 0.1);
    assert!((sum(&br) - 100.0).abs() < 0.1);
}

#[test]
fn breakdown_survives_counter_going_backwards() {
    let a = parse_proc_stat(STAT_B_IOWAIT).unwrap();
    let b = parse_proc_stat(STAT_A).unwrap();
    let br = breakdown(&a, &b);
    assert!(sum(&br).is_finite());
    assert!(br.user >= 0.0 && br.idle >= 0.0 && br.iowait >= 0.0);
}

fn times(v: [u64; 8]) -> CpuTimes {
    CpuTimes {
        user: v[0],
        nice: v[1],
        system: v[2],
        idle: v[3],
        iowait: v[4],
        irq: v[5],
        softirq: v[6],
        steal: v[7],
    }
}

proptest! {
    #[test]
    fn breakdown_is_always_a_percentage_split(
        a in proptest::array::uniform8(0u64..1_000_000),
        b in proptest::array::uniform8(0u64..1_000_000),
    ) {
        let prev = ProcStat { cpus: vec![times(a)], ctxt: None };
        let cur = ProcStat { cpus: vec![times(b)], ctxt: None };
        let br = breakdown(&prev, &cur);
        prop_assert!((sum(&br) - 100.0).abs() < 0.1);
        for v in [br.user, br.system, br.iowait, br.irq, br.steal, br.idle] {
            prop_assert!((0.0..=100.1).contains(&v));
        }
    }
}

#[test]
fn vmstat_reads_swap_counters() {
    let v = parse_vmstat(VMSTAT);
    assert_eq!(v.pswpin, Some(100));
    assert_eq!(v.pswpout, Some(200));
    let empty = parse_vmstat("nr_free_pages 1\n");
    assert_eq!(empty.pswpin, None);
    assert_eq!(empty.pswpout, None);
}

#[test]
fn meminfo_cache_is_buffers_plus_cached_plus_reclaimable() {
    // (200000 + 3000000 + 500000) kB.
    assert_eq!(parse_meminfo_cache(MEMINFO), Some(3_700_000 * 1024));
    assert_eq!(parse_meminfo_cache("MemTotal: 1 kB\n"), None);
}

#[test]
fn net_dev_reads_totals_and_skips_loopback() {
    let nets = parse_net_dev(NET_DEV);
    let names: Vec<&str> = nets.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["eth0", "wlp3s0"]);
    assert_eq!(nets[0].rx_total, 123_456_789);
    assert_eq!(nets[0].tx_total, 987_654_321);
    assert_eq!(nets[1].rx_total, 4096);
    assert_eq!(nets[1].tx_total, 2048);
}

#[test]
fn net_dev_ignores_garbage_lines() {
    assert!(parse_net_dev("").is_empty());
    assert!(parse_net_dev("no colon here\n eth0: not numbers\n").is_empty());
}

#[test]
fn diskstats_sums_only_the_selected_devices() {
    // Sectors are 512 bytes: sda reads 2000 and writes 4000, nvme0n1 reads 100 and writes 200.
    let (read, written) = parse_diskstats(DISKSTATS, |name| name == "sda" || name == "nvme0n1");
    assert_eq!(read, (2000 + 100) * 512);
    assert_eq!(written, (4000 + 200) * 512);
    assert_eq!(parse_diskstats(DISKSTATS, |_| false), (0, 0));
}

#[test]
fn inventory_has_all_logical_cpus() {
    // Not `available_parallelism()`: it honours cgroup quotas, the inventory lists the machine.
    let mut sys = sysinfo::System::new().unwrap();
    sys.refresh_cpu_usage();
    let inv = inventory();
    assert!(inv.cpu.logical_cores >= 1);
    assert_eq!(inv.cpu.logical_cores, sys.cpus().len());
}

#[test]
fn inventory_physical_le_logical() {
    let inv = inventory();
    assert!(inv.cpu.physical_cores >= 1);
    assert!(inv.cpu.physical_cores <= inv.cpu.logical_cores);
    assert!(inv.mem_total > 0);
}

#[test]
fn gpu_absent_gives_none_not_zero() {
    assert_eq!(select_gpu(&[]), None);
    // A device without any name is no information at all.
    let nameless = GpuProbe {
        vendor: None,
        model: None,
        total_memory: Some(1 << 30),
    };
    assert_eq!(select_gpu(&[nameless]), None);
}

#[test]
fn gpu_zero_vram_is_unknown_not_zero() {
    let probe = GpuProbe {
        vendor: Some("Acme".into()),
        model: Some("X1".into()),
        total_memory: Some(0),
    };
    let gpu = select_gpu(&[probe]).unwrap();
    assert_eq!(gpu.name, "Acme X1");
    assert_eq!(gpu.vram_bytes, None);
}

#[test]
fn gpu_picks_the_one_with_most_vram() {
    let small = GpuProbe {
        vendor: Some("Intel".into()),
        model: Some("iGPU".into()),
        total_memory: None,
    };
    let big = GpuProbe {
        vendor: Some("NVIDIA".into()),
        model: Some("RTX".into()),
        total_memory: Some(8 << 30),
    };
    let gpu = select_gpu(&[small, big]).unwrap();
    assert_eq!(gpu.name, "NVIDIA RTX");
    assert_eq!(gpu.vram_bytes, Some(8 << 30));
}

fn counters(rx: u64, tx: u64, read: u64, write: u64) -> Counters {
    Counters {
        net: vec![NetCounter {
            name: "eth0".into(),
            rx_total: rx,
            tx_total: tx,
        }],
        disk_read_total: read,
        disk_write_total: write,
        swap_in_total: Some(0),
        swap_out_total: Some(0),
        ctx_switches_total: Some(0),
    }
}

#[test]
fn rates_zero_on_first_sample() {
    let mut t = ActivityTracker::new();
    let a = t.update(counters(5_000_000, 7_000_000, 9_000_000, 11_000_000), 100.0);
    assert_eq!(a.net.len(), 1);
    assert_eq!(a.net[0].rx_bps, 0.0);
    assert_eq!(a.net[0].tx_bps, 0.0);
    assert_eq!(a.disk_io.read_bps, 0.0);
    assert_eq!(a.disk_io.write_bps, 0.0);
    assert_eq!(a.swap_in_ps, Some(0.0));
    assert_eq!(a.swap_out_ps, Some(0.0));
    assert_eq!(a.ctx_switches_ps, Some(0.0));
}

#[test]
fn rates_are_deltas_over_elapsed_time() {
    let mut t = ActivityTracker::new();
    t.update(counters(1_000, 2_000, 3_000, 4_000), 10.0);
    let mut c = counters(3_000, 2_500, 3_000, 10_000);
    c.swap_in_total = Some(4_096);
    c.ctx_switches_total = Some(1_000);
    let a = t.update(c, 12.0);
    assert_eq!(a.net[0].rx_bps, 1_000.0);
    assert_eq!(a.net[0].tx_bps, 250.0);
    assert_eq!(a.disk_io.read_bps, 0.0);
    assert_eq!(a.disk_io.write_bps, 3_000.0);
    assert_eq!(a.swap_in_ps, Some(2_048.0));
    assert_eq!(a.ctx_switches_ps, Some(500.0));
}

#[test]
fn rates_never_negative_when_a_counter_resets() {
    let mut t = ActivityTracker::new();
    t.update(counters(9_000, 9_000, 9_000, 9_000), 0.0);
    let a = t.update(counters(10, 10, 10, 10), 1.0);
    assert_eq!(a.net[0].rx_bps, 0.0);
    assert_eq!(a.disk_io.read_bps, 0.0);
}

#[test]
fn rates_are_zero_when_time_does_not_advance() {
    let mut t = ActivityTracker::new();
    t.update(counters(0, 0, 0, 0), 5.0);
    let a = t.update(counters(100, 100, 100, 100), 5.0);
    assert_eq!(a.net[0].rx_bps, 0.0);
    assert!(a.net[0].rx_bps.is_finite());
}

#[test]
fn new_interface_starts_at_zero_rate() {
    let mut t = ActivityTracker::new();
    t.update(counters(0, 0, 0, 0), 0.0);
    let mut c = counters(0, 0, 0, 0);
    c.net.push(NetCounter {
        name: "wlan0".into(),
        rx_total: 8_000_000,
        tx_total: 8_000_000,
    });
    let a = t.update(c, 1.0);
    let wlan = a.net.iter().find(|n| n.name == "wlan0").unwrap();
    assert_eq!(wlan.rx_bps, 0.0);
}

#[test]
fn missing_sources_stay_none() {
    let mut t = ActivityTracker::new();
    let mut c = counters(0, 0, 0, 0);
    c.swap_in_total = None;
    c.swap_out_total = None;
    c.ctx_switches_total = None;
    let a = t.update(c.clone(), 0.0);
    let b = t.update(c, 1.0);
    for x in [a, b] {
        assert_eq!(x.swap_in_ps, None);
        assert_eq!(x.swap_out_ps, None);
        assert_eq!(x.ctx_switches_ps, None);
    }
}

#[test]
fn sampler_fills_the_activity_fields() {
    let mut sampler = Sampler::new().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    let snap = sampler.sample();
    let s = &snap.system;
    assert!(s.mem_available > 0 && s.mem_available <= s.mem_total);
    assert!(s.disk_io.read_bps >= 0.0 && s.disk_io.read_bps.is_finite());
    assert!(s.disk_io.write_bps >= 0.0 && s.disk_io.write_bps.is_finite());
    for n in &s.net {
        assert!(n.rx_bps >= 0.0 && n.rx_bps.is_finite());
        assert!(n.tx_bps >= 0.0 && n.tx_bps.is_finite());
    }
    #[cfg(target_os = "linux")]
    {
        let br = s.cpu_breakdown.as_ref().expect("cpu breakdown on Linux");
        assert!((sum(br) - 100.0).abs() < 0.1);
        assert!(s.ctx_switches_ps.is_some());
        assert!(s.swap_in_ps.is_some());
        assert!(s.mem_cache.is_some());
    }
    #[cfg(windows)]
    {
        assert!(s.cpu_breakdown.is_none());
        assert!(s.ctx_switches_ps.is_none());
    }
}

#[test]
fn disk_usage_has_root_partition() {
    let mut sampler = Sampler::new().unwrap();
    let snap = sampler.sample();
    #[cfg(unix)]
    let root = "/";
    #[cfg(windows)]
    let root = "C:\\";
    let d = snap
        .system
        .disks
        .iter()
        .find(|d| d.mount_point == root)
        .unwrap_or_else(|| panic!("no {root} in {:?}", snap.system.disks));
    assert!(d.total_bytes > 0);
    assert!(d.available_bytes <= d.total_bytes);
}
