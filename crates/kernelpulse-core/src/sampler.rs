//! Sampling of the system: reads processes and system metrics into a [`Snapshot`].
//!
//! Extracted from the former collector thread: no GUI, no thread, no persistence. Time is read
//! through a [`Clock`] so that tests can inject it.

use std::time::Instant;

use anyhow::{Result, anyhow};
use sysinfo::{
    DiskRefreshKind, Disks, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System,
    UpdateKind, Users,
};

use crate::access::AccessSampler;
use crate::diag::activity::{ActivityTracker, Counters, NetCounter};
use crate::diag::procstat::{ProcStat, breakdown};
use crate::gpu_usage::GpuSampler;
use crate::model::{DiskUsage, ProcInfo, ProcState, Snapshot, SnapshotExtras, SystemStats, now_ts};

/// Source of time of a [`Sampler`].
pub trait Clock: Send {
    /// Wall-clock time (Unix seconds, fractional): the timestamp of a sample.
    fn now_wall(&self) -> f64;
    /// Monotonic time (seconds from an arbitrary origin): the interval between two samples.
    fn now_mono(&self) -> f64;
}

/// The real clock.
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now_wall(&self) -> f64 {
        now_ts()
    }

    fn now_mono(&self) -> f64 {
        self.origin.elapsed().as_secs_f64()
    }
}

/// The account list rarely changes: refreshed once a minute (monotonic seconds).
const USERS_REFRESH_SECS: f64 = 60.0;

/// Disk capacity changes slowly and listing the mounts is the costly part of a disk refresh:
/// done every 30 s on Linux, where the I/O counters come from `/proc/diskstats` instead.
#[cfg(target_os = "linux")]
const DISKS_REFRESH_SECS: f64 = 30.0;

pub struct Sampler {
    sys: System,
    users: Option<Users>,
    hw: Hardware,
    activity: ActivityTracker,
    gpu: GpuSampler,
    access: AccessSampler,
    /// Previous `/proc/stat` reading (Linux), the base of the CPU time breakdown.
    prev_stat: Option<ProcStat>,
    clock: Box<dyn Clock>,
    last_mono: f64,
    last_users_mono: f64,
}

/// Disks and network interfaces, with what is needed to read their counters cheaply.
struct Hardware {
    disks: Disks,
    /// Capacity of every mounted disk, as of the last refresh of `disks`.
    disk_usage: Vec<DiskUsage>,
    #[cfg(target_os = "linux")]
    last_disks_mono: f64,
    /// Block devices backed by hardware: the ones whose `/proc/diskstats` counters are summed.
    #[cfg(target_os = "linux")]
    physical: std::collections::HashSet<String>,
    #[cfg(not(target_os = "linux"))]
    networks: sysinfo::Networks,
}

/// Raw readings of one cycle that are not plain sysinfo system fields.
#[derive(Default)]
struct Readings {
    /// `/proc/stat` (Linux only).
    stat: Option<ProcStat>,
    /// Buffers and page cache (Linux only).
    mem_cache: Option<u64>,
    swap_in_bytes: Option<u64>,
    swap_out_bytes: Option<u64>,
    net: Vec<NetCounter>,
    disk_read_total: u64,
    disk_write_total: u64,
}

impl Hardware {
    fn new(now_mono: f64) -> Result<Self> {
        #[cfg(target_os = "linux")]
        {
            let mut disks = Disks::new().map_err(|e| anyhow!("disk collection failed: {e}"))?;
            disks.refresh_specifics(true, DiskRefreshKind::nothing().with_storage());
            let disk_usage = disk_usage(&disks);
            Ok(Self {
                disks,
                disk_usage,
                last_disks_mono: now_mono,
                physical: crate::diag::procstat::physical_block_devices(),
            })
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = now_mono;
            Ok(Self {
                disks: Disks::new().map_err(|e| anyhow!("disk collection failed: {e}"))?,
                disk_usage: Vec::new(),
                networks: sysinfo::Networks::new()
                    .map_err(|e| anyhow!("network collection failed: {e}"))?,
            })
        }
    }

    /// Reads the counters that feed the activity rates, and the kernel-only extras.
    #[cfg(target_os = "linux")]
    fn read(&mut self, now_mono: f64) -> Readings {
        use crate::diag::procstat::{
            page_size, physical_block_devices, read_disk_totals, read_mem_cache, read_net_dev,
            read_proc_stat, read_vmstat,
        };
        if now_mono - self.last_disks_mono > DISKS_REFRESH_SECS {
            self.disks
                .refresh_specifics(true, DiskRefreshKind::nothing().with_storage());
            self.disk_usage = disk_usage(&self.disks);
            self.physical = physical_block_devices();
            self.last_disks_mono = now_mono;
        }
        let vm = read_vmstat();
        let page = page_size();
        let (disk_read_total, disk_write_total) =
            read_disk_totals(&self.physical).unwrap_or_default();
        Readings {
            stat: read_proc_stat(),
            mem_cache: read_mem_cache(),
            swap_in_bytes: vm.and_then(|v| v.pswpin).map(|p| p.saturating_mul(page)),
            swap_out_bytes: vm.and_then(|v| v.pswpout).map(|p| p.saturating_mul(page)),
            net: read_net_dev().unwrap_or_default(),
            disk_read_total,
            disk_write_total,
        }
    }

    /// Without `/proc`: sysinfo gives the network and disk counters; the CPU breakdown, cache
    /// size, swap throughput and context switches have no source.
    #[cfg(not(target_os = "linux"))]
    fn read(&mut self, _now_mono: f64) -> Readings {
        self.networks.refresh(true);
        self.disks.refresh_specifics(
            true,
            DiskRefreshKind::nothing().with_storage().with_io_usage(),
        );
        self.disk_usage = disk_usage(&self.disks);
        let net = self
            .networks
            .iter()
            .filter(|(_, data)| !crate::diag::inventory::is_loopback(data))
            .map(|(name, data)| NetCounter {
                name: name.to_string_lossy().into_owned(),
                rx_total: data.total_received(),
                tx_total: data.total_transmitted(),
            })
            .collect();
        let (disk_read_total, disk_write_total) = sum_disk_io(self.disks.iter().map(|d| {
            let usage = d.usage();
            DiskIo {
                name: d.name().to_string_lossy().into_owned(),
                file_system: d.file_system().to_string_lossy().into_owned(),
                total_space: d.total_space(),
                read: usage.total_read_bytes,
                written: usage.total_written_bytes,
            }
        }));
        Readings {
            net,
            disk_read_total,
            disk_write_total,
            ..Readings::default()
        }
    }
}

fn map_state(s: ProcessStatus) -> ProcState {
    match s {
        ProcessStatus::Run => ProcState::Running,
        ProcessStatus::Sleep => ProcState::Sleeping,
        ProcessStatus::UninterruptibleDiskSleep => ProcState::DiskSleep,
        ProcessStatus::Stop | ProcessStatus::Tracing => ProcState::Stopped,
        ProcessStatus::Zombie | ProcessStatus::Dead => ProcState::Zombie,
        ProcessStatus::Idle => ProcState::Idle,
        _ => ProcState::Other,
    }
}

fn refresh_kind() -> ProcessRefreshKind {
    ProcessRefreshKind::nothing()
        .with_cpu()
        .with_memory()
        .with_disk_usage()
        .with_tasks()
        .with_exe(UpdateKind::OnlyIfNotSet)
        .with_cmd(UpdateKind::OnlyIfNotSet)
        .with_user(UpdateKind::OnlyIfNotSet)
}

impl Sampler {
    /// Sampler on the real clock. The first `sample` call should come at least a short while
    /// after construction: CPU usage is a delta between two refreshes.
    pub fn new() -> Result<Self> {
        Self::with_clock(Box::new(SystemClock::new()))
    }

    /// Sampler on an injected clock. Reads the monotonic clock once here and once per
    /// `sample`, and the wall clock once per `sample`.
    pub fn with_clock(clock: Box<dyn Clock>) -> Result<Self> {
        let mut sys = System::new().map_err(|e| anyhow!("system collection failed: {e}"))?;
        let users = Users::new_with_refreshed_list().ok();
        // Prime the CPU and process counters: the first real sample needs a previous refresh.
        sys.refresh_cpu_usage();
        sys.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind());
        let now = clock.now_mono();
        let mut hw = Hardware::new(now)?;
        // Prime the activity counters: the first real sample gets rates, not zeros.
        let first = hw.read(now);
        let mut activity = ActivityTracker::new();
        activity.update(counters(&first), now);
        Ok(Self {
            sys,
            users,
            hw,
            activity,
            gpu: GpuSampler::new(),
            access: AccessSampler::new(),
            prev_stat: first.stat,
            clock,
            last_mono: now,
            last_users_mono: now,
        })
    }

    /// Refreshes the system and returns a snapshot of the system and of every process.
    ///
    /// The priority (`nice`) is not read: `ProcInfo.nice` is `None`, the table reads it for the
    /// rows it displays.
    pub fn sample(&mut self) -> Snapshot {
        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();
        self.sys
            .refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind());
        let mono = self.clock.now_mono();
        if mono - self.last_users_mono > USERS_REFRESH_SECS {
            if let Some(u) = self.users.as_mut() {
                u.refresh();
            }
            self.last_users_mono = mono;
        }
        let elapsed = (mono - self.last_mono).max(0.001);
        self.last_mono = mono;
        let readings = self.hw.read(mono);
        let activity = self.activity.update(counters(&readings), mono);
        let cpu_breakdown = match (&self.prev_stat, &readings.stat) {
            (Some(prev), Some(cur)) => Some(breakdown(prev, cur)),
            _ => None,
        };
        let mut snap = snapshot(
            &self.sys,
            self.users.as_ref(),
            elapsed,
            self.clock.now_wall(),
        );
        self.prev_stat = readings.stat;
        let system = &mut snap.system;
        system.mem_cache = readings.mem_cache;
        system.cpu_breakdown = cpu_breakdown;
        system.swap_in_ps = activity.swap_in_ps;
        system.swap_out_ps = activity.swap_out_ps;
        system.ctx_switches_ps = activity.ctx_switches_ps;
        system.net = activity.net;
        system.disk_io = activity.disk_io;
        system.disks = self.hw.disk_usage.clone();
        snap.extras = SnapshotExtras {
            gpu: self.gpu.sample(mono),
            connections: self.access.connections(mono),
            connections_partial: self.access.connections_partial(),
            access: self.access.access(mono),
        };
        snap
    }
}

/// The cumulative counters of one cycle, in the shape the rate tracker takes.
fn counters(r: &Readings) -> Counters {
    Counters {
        net: r.net.clone(),
        disk_read_total: r.disk_read_total,
        disk_write_total: r.disk_write_total,
        swap_in_total: r.swap_in_bytes,
        swap_out_total: r.swap_out_bytes,
        ctx_switches_total: r.stat.as_ref().and_then(|s| s.ctxt),
    }
}

/// One mounted disk, as far as its I/O counters are concerned.
#[cfg(any(not(target_os = "linux"), test))]
struct DiskIo {
    name: String,
    file_system: String,
    total_space: u64,
    read: u64,
    written: u64,
}

/// Total bytes read and written by the disks, counting a volume once even when it is mounted
/// in several places.
///
/// sysinfo exposes no device identifier: on Windows `name()` is the volume *label*, which is
/// empty or identical on many machines, so it cannot identify a volume alone. A volume mounted
/// twice reports the very same label, file system, size and counters; two distinct volumes
/// that match on all of them are indistinguishable only when they are equally idle.
#[cfg(any(not(target_os = "linux"), test))]
fn sum_disk_io(disks: impl IntoIterator<Item = DiskIo>) -> (u64, u64) {
    let mut seen = std::collections::HashSet::new();
    let (mut read, mut written) = (0u64, 0u64);
    for d in disks {
        let key = (d.name, d.file_system, d.total_space, d.read, d.written);
        if seen.insert(key) {
            read = read.saturating_add(d.read);
            written = written.saturating_add(d.written);
        }
    }
    (read, written)
}

/// Space used on each mounted disk (a device mounted twice is listed once per mount point).
fn disk_usage(disks: &Disks) -> Vec<DiskUsage> {
    disks
        .iter()
        .filter(|d| d.total_space() > 0)
        .map(|d| DiskUsage {
            name: d.name().to_string_lossy().into_owned(),
            mount_point: d.mount_point().display().to_string(),
            file_system: d.file_system().to_string_lossy().into_owned(),
            total_bytes: d.total_space(),
            available_bytes: d.available_space(),
        })
        .collect()
}

/// Collects a snapshot from an already refreshed `System`.
fn snapshot(sys: &System, users: Option<&Users>, elapsed: f64, ts: f64) -> Snapshot {
    let mut processes = Vec::with_capacity(sys.processes().len());
    let mut thread_count = 0usize;
    let mut running = 0usize;
    for (pid, p) in sys.processes() {
        // On Linux, sysinfo also lists threads: keep only processes.
        if p.thread_kind().is_some() {
            continue;
        }
        let threads = p.tasks().map(|t| t.len().max(1));
        thread_count += threads.unwrap_or(1);
        let state = map_state(p.status());
        if state == ProcState::Running {
            running += 1;
        }
        let du = p.disk_usage();
        processes.push(ProcInfo {
            pid: pid.as_u32(),
            ppid: p.parent().map(|pp| pp.as_u32()),
            name: p.name().to_string_lossy().into_owned(),
            exe: p.exe().map(|e| e.display().to_string()),
            cmd: p
                .cmd()
                .iter()
                .map(|c| c.to_string_lossy().into_owned())
                .collect(),
            user: p
                .user_id()
                .and_then(|uid| users?.get_user_by_id(uid))
                .map(|u| u.name().to_string()),
            state,
            cpu: p.cpu_usage(),
            mem: p.memory(),
            vmem: p.virtual_memory(),
            threads,
            read_bps: du.read_bytes as f64 / elapsed,
            write_bps: du.written_bytes as f64 / elapsed,
            start_time: p.start_time(),
            run_time: p.run_time(),
            nice: None,
        });
    }

    let load = System::load_average().unwrap_or_default();
    let system = SystemStats {
        ts,
        cpu_total: sys.global_cpu_usage(),
        per_core: sys.cpus().iter().map(|c| c.usage()).collect(),
        mem_total: sys.total_memory(),
        mem_used: sys.used_memory(),
        swap_total: sys.total_swap(),
        swap_used: sys.used_swap(),
        load: [load.one, load.five, load.fifteen],
        uptime: System::uptime().unwrap_or(0),
        proc_count: processes.len(),
        thread_count,
        running_count: running,
        host_name: System::host_name().unwrap_or_default(),
        os_name: System::long_os_version().unwrap_or_default(),
        mem_available: sys.available_memory(),
        // The activity fields are filled by `Sampler::sample`, which owns their state.
        ..SystemStats::default()
    };
    Snapshot {
        system,
        processes,
        extras: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn io(name: &str, read: u64, written: u64) -> DiskIo {
        DiskIo {
            name: name.into(),
            file_system: "NTFS".into(),
            total_space: 500 << 30,
            read,
            written,
        }
    }

    #[test]
    fn volumes_with_the_same_label_are_all_counted() {
        // CR15: C: is labelled, D: and E: are two distinct unlabelled volumes.
        let disks = [io("Windows", 100, 50), io("", 10, 5), io("", 20, 7)];
        assert_eq!(sum_disk_io(disks), (130, 62));
    }

    #[test]
    fn one_volume_on_several_mount_points_is_counted_once() {
        let disks = [io("Data", 10, 5), io("Data", 10, 5), io("Other", 1, 1)];
        assert_eq!(sum_disk_io(disks), (11, 6));
    }
}
