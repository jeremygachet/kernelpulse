//! Owned by T07.
//!
//! Parsers for the Linux `/proc/stat`, `/proc/vmstat` and `/proc/meminfo` files, and the CPU time
//! breakdown computed from two `/proc/stat` readings. The parsers take text so they run (and are
//! tested) on every platform; only the `read_*` helpers are Linux-specific.

use anyhow::{Context, Result, anyhow, bail};

use super::activity::NetCounter;
use crate::model::CpuBreakdown;

/// Cumulative CPU time of one CPU, in clock ticks (`/proc/stat` columns).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CpuTimes {
    pub user: u64,
    pub nice: u64,
    pub system: u64,
    pub idle: u64,
    pub iowait: u64,
    pub irq: u64,
    pub softirq: u64,
    pub steal: u64,
}

/// One reading of `/proc/stat`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProcStat {
    /// The aggregate `cpu` line first, then one entry per `cpuN` line.
    pub cpus: Vec<CpuTimes>,
    /// Context switches since boot.
    pub ctxt: Option<u64>,
}

impl ProcStat {
    /// The aggregate line over all CPUs.
    pub fn total(&self) -> &CpuTimes {
        // `parse_proc_stat` guarantees at least the aggregate line.
        &self.cpus[0]
    }

    /// The per-CPU lines.
    pub fn cores(&self) -> &[CpuTimes] {
        &self.cpus[1..]
    }
}

/// Parses the content of `/proc/stat`. Kernels older than 2.6.33 lack the trailing columns
/// (`steal`...): missing columns count as zero, but the first four are required.
pub fn parse_proc_stat(s: &str) -> Result<ProcStat> {
    let mut cpus = Vec::new();
    let mut ctxt = None;
    for line in s.lines() {
        let mut parts = line.split_ascii_whitespace();
        let Some(key) = parts.next() else { continue };
        if key == "ctxt" {
            ctxt = Some(
                parts
                    .next()
                    .ok_or_else(|| anyhow!("empty ctxt line"))?
                    .parse()
                    .context("invalid ctxt value")?,
            );
        } else if key
            .strip_prefix("cpu")
            .is_some_and(|rest| rest.is_empty() || rest.bytes().all(|b| b.is_ascii_digit()))
        {
            let nums = parts
                .take(8)
                .map(|p| p.parse::<u64>())
                .collect::<Result<Vec<_>, _>>()
                .with_context(|| format!("invalid number on line `{key}`"))?;
            if nums.len() < 4 {
                bail!("line `{key}` has only {} columns", nums.len());
            }
            let col = |i: usize| nums.get(i).copied().unwrap_or(0);
            cpus.push(CpuTimes {
                user: col(0),
                nice: col(1),
                system: col(2),
                idle: col(3),
                iowait: col(4),
                irq: col(5),
                softirq: col(6),
                steal: col(7),
            });
        }
    }
    if cpus.is_empty() {
        bail!("no cpu line in /proc/stat");
    }
    Ok(ProcStat { cpus, ctxt })
}

/// Where the CPU time went between two readings, in percent of the elapsed ticks.
///
/// Computed on the aggregate line. A counter that went backwards counts as no progress; when no
/// tick elapsed the machine is reported idle, so the six values always add up to 100.
pub fn breakdown(prev: &ProcStat, cur: &ProcStat) -> CpuBreakdown {
    let (p, c) = (prev.total(), cur.total());
    let d = |a: u64, b: u64| b.saturating_sub(a);
    let user = d(p.user, c.user) + d(p.nice, c.nice);
    let system = d(p.system, c.system);
    let iowait = d(p.iowait, c.iowait);
    let irq = d(p.irq, c.irq) + d(p.softirq, c.softirq);
    let steal = d(p.steal, c.steal);
    let idle = d(p.idle, c.idle);
    let total = user + system + iowait + irq + steal + idle;
    if total == 0 {
        return CpuBreakdown {
            idle: 100.0,
            ..CpuBreakdown::default()
        };
    }
    let pct = |v: u64| (v as f64 * 100.0 / total as f64) as f32;
    CpuBreakdown {
        user: pct(user),
        system: pct(system),
        iowait: pct(iowait),
        irq: pct(irq),
        steal: pct(steal),
        idle: pct(idle),
    }
}

/// Swap counters of `/proc/vmstat`, in pages since boot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VmStat {
    pub pswpin: Option<u64>,
    pub pswpout: Option<u64>,
}

/// Reads the swap counters out of `/proc/vmstat`; a missing or malformed counter is `None`.
pub fn parse_vmstat(s: &str) -> VmStat {
    let mut v = VmStat::default();
    // The file has about 150 lines and only two matter: skip the others without splitting them.
    for line in s.lines().filter(|l| l.starts_with("pswp")) {
        let mut parts = line.split_ascii_whitespace();
        match (parts.next(), parts.next().and_then(|n| n.parse().ok())) {
            (Some("pswpin"), n) => v.pswpin = n,
            (Some("pswpout"), n) => v.pswpout = n,
            _ => {}
        }
    }
    v
}

/// Buffers + page cache + reclaimable slab of `/proc/meminfo`, in bytes. `None` when none of the
/// three lines is present.
pub fn parse_meminfo_cache(s: &str) -> Option<u64> {
    let mut found = false;
    let mut kib = 0u64;
    for line in s.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        if matches!(key, "Buffers" | "Cached" | "SReclaimable")
            && let Some(n) = rest
                .split_ascii_whitespace()
                .next()
                .and_then(|n| n.parse::<u64>().ok())
        {
            kib = kib.saturating_add(n);
            found = true;
        }
    }
    found.then(|| kib.saturating_mul(1024))
}

/// Cumulative traffic per interface from `/proc/net/dev`, loopback excluded. Lines that do not
/// parse are skipped.
pub fn parse_net_dev(s: &str) -> Vec<NetCounter> {
    s.lines()
        .filter_map(|line| {
            let (name, counters) = line.split_once(':')?;
            let name = name.trim();
            if name == "lo" {
                return None;
            }
            // 16 columns: 8 for receive (bytes first), 8 for transmit (bytes first).
            let nums: Vec<u64> = counters
                .split_ascii_whitespace()
                .map(|n| n.parse().ok())
                .collect::<Option<_>>()?;
            Some(NetCounter {
                name: name.to_owned(),
                rx_total: *nums.first()?,
                tx_total: *nums.get(8)?,
            })
        })
        .collect()
}

/// Bytes read and written since boot by the devices of `/proc/diskstats` that `wanted` accepts.
/// Sectors are always 512 bytes here, whatever the device's own sector size.
pub fn parse_diskstats(s: &str, wanted: impl Fn(&str) -> bool) -> (u64, u64) {
    const SECTOR: u64 = 512;
    let (mut read, mut written) = (0u64, 0u64);
    for line in s.lines() {
        // major minor name reads reads_merged sectors_read ms writes writes_merged sectors_written
        let mut f = line.split_ascii_whitespace().skip(2);
        let (Some(name), Some(sectors_read), Some(sectors_written)) = (
            f.next(),
            f.nth(2).and_then(|n| n.parse::<u64>().ok()),
            f.nth(3).and_then(|n| n.parse::<u64>().ok()),
        ) else {
            continue;
        };
        if wanted(name) {
            read = read.saturating_add(sectors_read.saturating_mul(SECTOR));
            written = written.saturating_add(sectors_written.saturating_mul(SECTOR));
        }
    }
    (read, written)
}

/// Memory page size in bytes (swap counters are in pages). Read once from the ELF auxiliary
/// vector; 4 KiB when it cannot be read.
#[cfg(target_os = "linux")]
pub fn page_size() -> u64 {
    use std::sync::OnceLock;
    static PAGE: OnceLock<u64> = OnceLock::new();
    *PAGE.get_or_init(|| {
        const AT_PAGESZ: u64 = 6;
        let word = std::mem::size_of::<usize>();
        let Ok(auxv) = std::fs::read("/proc/self/auxv") else {
            return 4096;
        };
        let read = |b: &[u8]| -> u64 {
            let mut buf = [0u8; 8];
            buf[..word].copy_from_slice(b);
            u64::from_ne_bytes(buf)
        };
        auxv.chunks_exact(2 * word)
            .map(|pair| (read(&pair[..word]), read(&pair[word..])))
            .find(|&(key, value)| key == AT_PAGESZ && value > 0)
            .map_or(4096, |(_, value)| value)
    })
}

/// Reads and parses `/proc/stat`; `None` when it is unreadable.
#[cfg(target_os = "linux")]
pub fn read_proc_stat() -> Option<ProcStat> {
    parse_proc_stat(&std::fs::read_to_string("/proc/stat").ok()?).ok()
}

/// Reads and parses `/proc/vmstat`; `None` when it is unreadable.
#[cfg(target_os = "linux")]
pub fn read_vmstat() -> Option<VmStat> {
    Some(parse_vmstat(&std::fs::read_to_string("/proc/vmstat").ok()?))
}

/// Reads and parses `/proc/net/dev`; `None` when it is unreadable.
#[cfg(target_os = "linux")]
pub fn read_net_dev() -> Option<Vec<NetCounter>> {
    Some(parse_net_dev(
        &std::fs::read_to_string("/proc/net/dev").ok()?,
    ))
}

/// Names of the block devices backed by hardware (or a virtio disk): the entries of `/sys/block`
/// that have a `device` link. Partitions and stacked devices (LVM, RAID, loop) are not in it, so
/// summing only these counts each byte once.
#[cfg(target_os = "linux")]
pub fn physical_block_devices() -> std::collections::HashSet<String> {
    std::fs::read_dir("/sys/block")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join("device").exists())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect()
}

/// Bytes read and written since boot by the given block devices; `None` when `/proc/diskstats`
/// is unreadable.
#[cfg(target_os = "linux")]
pub fn read_disk_totals(devices: &std::collections::HashSet<String>) -> Option<(u64, u64)> {
    let s = std::fs::read_to_string("/proc/diskstats").ok()?;
    Some(parse_diskstats(&s, |name| devices.contains(name)))
}

/// Reads the cache size out of `/proc/meminfo`.
#[cfg(target_os = "linux")]
pub fn read_mem_cache() -> Option<u64> {
    parse_meminfo_cache(&std::fs::read_to_string("/proc/meminfo").ok()?)
}
