//! Data types shared between the collector, the history, the analyzer and the UI.
//! Everything that crosses the IPC boundary derives serde and `PartialEq`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::lang::Lang;

pub type Pid = u32;

/// Simplified process state (platform independent).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProcState {
    Running,
    Sleeping,
    /// Uninterruptible sleep (`D` state on Linux): often blocked on I/O.
    DiskSleep,
    Stopped,
    Zombie,
    Idle,
    Other,
}

impl ProcState {
    /// Single-letter code, `ps` / htop style.
    pub fn letter(self) -> &'static str {
        match self {
            ProcState::Running => "R",
            ProcState::Sleeping => "S",
            ProcState::DiskSleep => "D",
            ProcState::Stopped => "T",
            ProcState::Zombie => "Z",
            ProcState::Idle => "I",
            ProcState::Other => "?",
        }
    }

    /// Catalog key (domain `process`) of the localized state name.
    pub fn label_key(self) -> &'static str {
        match self {
            ProcState::Running => "process.state.running",
            ProcState::Sleeping => "process.state.sleeping",
            ProcState::DiskSleep => "process.state.disk_sleep",
            ProcState::Stopped => "process.state.stopped",
            ProcState::Zombie => "process.state.zombie",
            ProcState::Idle => "process.state.idle",
            ProcState::Other => "process.state.other",
        }
    }
}

/// Snapshot of a process at a given instant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcInfo {
    pub pid: Pid,
    pub ppid: Option<Pid>,
    pub name: String,
    pub exe: Option<String>,
    pub cmd: Vec<String>,
    pub user: Option<String>,
    pub state: ProcState,
    /// CPU in % of one core (like htop: can exceed 100 %).
    pub cpu: f32,
    /// Resident memory (bytes).
    pub mem: u64,
    /// Virtual memory (bytes).
    pub vmem: u64,
    pub threads: Option<usize>,
    /// Disk read rate (bytes/s).
    pub read_bps: f64,
    /// Disk write rate (bytes/s).
    pub write_bps: f64,
    /// Start time (Unix seconds).
    pub start_time: u64,
    /// Run time (seconds).
    pub run_time: u64,
    /// `nice`-style priority (-20..19; priority class converted on Windows).
    pub nice: Option<i32>,
}

impl ProcInfo {
    pub fn command_line(&self) -> String {
        if self.cmd.is_empty() {
            self.exe.clone().unwrap_or_else(|| self.name.clone())
        } else {
            self.cmd.join(" ")
        }
    }

    /// Command line with the secrets masked, built from the argument vector. Masking must run
    /// on the vector: once joined, a stray quote (`O'Brien`) would make a later lexer fuse the
    /// following arguments, hiding a password flag from the masking rules.
    pub fn redacted_command_line(&self) -> String {
        if self.cmd.is_empty() {
            self.command_line()
        } else {
            crate::redact::redact_args(&self.cmd).join(" ")
        }
    }
}

/// Global system metrics.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SystemStats {
    /// Timestamp (Unix seconds, fractional).
    pub ts: f64,
    pub cpu_total: f32,
    pub per_core: Vec<f32>,
    pub mem_total: u64,
    pub mem_used: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub load: [f64; 3],
    pub uptime: u64,
    pub proc_count: usize,
    pub thread_count: usize,
    pub running_count: usize,
    pub host_name: String,
    pub os_name: String,
    /// Memory the system can hand out without swapping (bytes).
    pub mem_available: u64,
    /// Buffers, page cache and reclaimable slab (bytes). `None` without a source (Windows).
    pub mem_cache: Option<u64>,
    /// Swap-in throughput (bytes/s). `None` without a source (Windows).
    pub swap_in_ps: Option<f64>,
    /// Swap-out throughput (bytes/s). `None` without a source (Windows).
    pub swap_out_ps: Option<f64>,
    /// Where the CPU time went since the previous sample. `None` without a source (Windows).
    pub cpu_breakdown: Option<CpuBreakdown>,
    /// Throughput per network interface (loopback excluded).
    pub net: Vec<NetRate>,
    /// Disk throughput summed over the physical devices.
    pub disk_io: DiskRate,
    /// Space used on each mounted disk.
    pub disks: Vec<DiskUsage>,
    /// Context switches per second. `None` without a source (Windows).
    pub ctx_switches_ps: Option<f64>,
}

/// Share of the CPU time spent in each state over one sampling interval, in percent. The six
/// values add up to 100.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct CpuBreakdown {
    pub user: f32,
    pub system: f32,
    pub iowait: f32,
    /// Hardware and software interrupts.
    pub irq: f32,
    /// Time stolen by the hypervisor.
    pub steal: f32,
    pub idle: f32,
}

/// Throughput of one network interface (bytes/s).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NetRate {
    pub name: String,
    pub rx_bps: f64,
    pub tx_bps: f64,
}

/// Disk throughput (bytes/s).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskRate {
    pub read_bps: f64,
    pub write_bps: f64,
}

/// Space on one mounted disk (bytes).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskUsage {
    pub name: String,
    pub mount_point: String,
    pub file_system: String,
    pub total_bytes: u64,
    pub available_bytes: u64,
}

/// A complete collection: system + processes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub system: SystemStats,
    pub processes: Vec<ProcInfo>,
    pub extras: SnapshotExtras,
}

/// Measures that not every machine can provide. Each one is `None` when it has no source: the
/// interface then says "not measured", never zero.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SnapshotExtras {
    pub gpu: Option<GpuUsage>,
    /// Established TCP connections and open UDP endpoints of each process that has some. Only the
    /// count is kept, never an address.
    pub connections: Option<BTreeMap<Pid, u32>>,
    /// Some processes could not be read (those of other users, on Linux without administrator
    /// rights): one that is missing from `connections` is then unknown, not idle.
    pub connections_partial: bool,
    /// Camera, microphone and location use.
    pub access: Option<Vec<AppAccess>>,
}

impl SnapshotExtras {
    /// How many connections the process `pid` has; `None` when it was not measured.
    pub fn connections_of(&self, pid: Pid) -> Option<u32> {
        let known = self.connections.as_ref()?;
        known
            .get(&pid)
            .copied()
            .or((!self.connections_partial).then_some(0))
    }
}

/// GPU use, in percent (0 to 100), of the busiest engine. The interface reads the use of a process
/// through [`Self::of`] only: the fields alone do not tell an idle process from an unknown one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GpuUsage {
    /// Without the processes that could not be read, when `partial`.
    pub total_pct: f32,
    /// Only the processes that use the GPU. `None`: the source only gives a total, so nothing is
    /// known about any process.
    pub per_process: Option<BTreeMap<Pid, f32>>,
    /// Some processes could not be read (those of other users, on Linux without administrator
    /// rights): one that is missing from `per_process` is then unknown, not idle.
    pub partial: bool,
}

impl GpuUsage {
    /// The use of the process `pid`; `None` when it was not measured.
    pub fn of(&self, pid: Pid) -> Option<f32> {
        let known = self.per_process.as_ref()?;
        known.get(&pid).copied().or((!self.partial).then_some(0.0))
    }

    /// The use of a group of processes: the sum of the figures that are known, at most what the
    /// whole GPU gives. `None` when no member has a figure.
    pub fn of_group(&self, pids: impl IntoIterator<Item = Pid>) -> Option<GroupGpu> {
        let mut sum = None;
        let mut partial = false;
        for pid in pids {
            match self.of(pid) {
                Some(pct) => *sum.get_or_insert(0.0) += pct,
                None => partial = true,
            }
        }
        sum.map(|pct: f32| GroupGpu {
            pct: pct.min(100.0),
            partial,
        })
    }
}

/// The GPU use of a group of processes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroupGpu {
    /// What the known members use.
    pub pct: f32,
    /// Some members were not measured: `pct` is a lower bound.
    pub partial: bool,
}

/// A device or a piece of information the system protects with a permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AccessKind {
    Camera,
    Microphone,
    Location,
}

/// The last use of a protected device by one application. It says that an access took place, not
/// whether it was legitimate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppAccess {
    /// Full path of the executable, or the package family name of a packaged application.
    pub app: String,
    pub kind: AccessKind,
    /// Unix seconds.
    pub last_start: Option<f64>,
    /// Unix seconds; `None` while the access is in progress.
    pub last_stop: Option<f64>,
    pub in_use: bool,
}

/// Process lifecycle event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProcEventKind {
    Started,
    Exited,
}

impl ProcEventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ProcEventKind::Started => "start",
            ProcEventKind::Exited => "exit",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcEvent {
    pub ts: f64,
    pub pid: Pid,
    pub name: String,
    pub kind: ProcEventKind,
    /// Lifetime known at the time of the event (seconds).
    pub lifetime: f64,
    pub cmd: String,
    /// Name of the parent program: the one the process had when it started, also at its exit
    /// (the parent may be gone by then). Empty when the parent was not known; the rows written
    /// before schema v4 have none.
    pub parent: String,
}

pub fn now_ts() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Formats a number with `decimals` fraction digits and the separators of `lang`: `1,234.5` in
/// English, `1 234,5` in French (plain space as group separator).
pub fn fmt_number(v: f64, decimals: usize, lang: Lang) -> String {
    let raw = format!("{v:.decimals$}");
    let (sign, unsigned) = match raw.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", raw.as_str()),
    };
    let (int_part, frac_part) = match unsigned.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (unsigned, None),
    };
    let (group, point) = match lang {
        Lang::En => (',', '.'),
        Lang::Fr => (' ', ','),
    };
    let mut out = String::with_capacity(raw.len() + int_part.len() / 3 + 1);
    out.push_str(sign);
    for (i, c) in int_part.chars().enumerate() {
        if i > 0 && (int_part.len() - i) % 3 == 0 {
            out.push(group);
        }
        out.push(c);
    }
    if let Some(f) = frac_part {
        out.push(point);
        out.push_str(f);
    }
    out
}

/// Human-readable size in bytes: binary units, named `KiB` / `MiB` in English and `Kio` / `Mio`
/// in French.
pub fn fmt_bytes(b: u64, lang: Lang) -> String {
    const UNITS_EN: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    const UNITS_FR: [&str; 6] = ["o", "Kio", "Mio", "Gio", "Tio", "Pio"];
    let units = match lang {
        Lang::En => UNITS_EN,
        Lang::Fr => UNITS_FR,
    };
    let mut v = b as f64;
    let mut u = 0;
    while v >= 1024.0 && u < units.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{} {}", fmt_number(b as f64, 0, lang), units[0])
    } else {
        format!("{} {}", fmt_number(v, 1, lang), units[u])
    }
}

pub fn fmt_rate(bps: f64, lang: Lang) -> String {
    if bps < 1.0 {
        "0".into()
    } else {
        format!("{}/s", fmt_bytes(bps as u64, lang))
    }
}

/// Duration in htop format: `1d 02:03:04` (`1j 02:03:04` in French) or `02:03:04`.
pub fn fmt_duration(secs: u64, lang: Lang) -> String {
    let d = secs / 86_400;
    let h = (secs % 86_400) / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if d > 0 {
        let day = match lang {
            Lang::En => 'd',
            Lang::Fr => 'j',
        };
        format!("{d}{day} {h:02}:{m:02}:{s:02}")
    } else {
        format!("{h:02}:{m:02}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_formatting() {
        assert_eq!(fmt_bytes(512, Lang::En), "512 B");
        assert_eq!(fmt_bytes(512, Lang::Fr), "512 o");
        assert_eq!(fmt_bytes(1536, Lang::En), "1.5 KiB");
        assert_eq!(fmt_bytes(1536, Lang::Fr), "1,5 Kio");
        assert_eq!(fmt_bytes(3 * 1024 * 1024 * 1024, Lang::En), "3.0 GiB");
        assert_eq!(fmt_bytes(3 * 1024 * 1024 * 1024, Lang::Fr), "3,0 Gio");
    }

    #[test]
    fn duration_formatting() {
        assert_eq!(fmt_duration(59, Lang::En), "00:00:59");
        assert_eq!(fmt_duration(3_723, Lang::Fr), "01:02:03");
        assert_eq!(fmt_duration(90_000, Lang::En), "1d 01:00:00");
        assert_eq!(fmt_duration(90_000, Lang::Fr), "1j 01:00:00");
    }

    #[test]
    fn number_formatting() {
        assert_eq!(fmt_number(1234.5, 1, Lang::En), "1,234.5");
        assert_eq!(fmt_number(1234.5, 1, Lang::Fr), "1 234,5");
        assert_eq!(fmt_number(-1_234_567.0, 0, Lang::En), "-1,234,567");
        assert_eq!(fmt_number(12.0, 0, Lang::Fr), "12");
        assert_eq!(fmt_number(0.25, 2, Lang::Fr), "0,25");
    }
}
