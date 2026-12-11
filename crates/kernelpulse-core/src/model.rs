//! Data types shared between the collector, the history, the analyzer and the UI.
//! Everything that crosses the IPC boundary derives serde and `PartialEq`.

use serde::{Deserialize, Serialize};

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

    pub fn label(self) -> &'static str {
        match self {
            ProcState::Running => "En cours",
            ProcState::Sleeping => "En attente",
            ProcState::DiskSleep => "Bloqué (I/O)",
            ProcState::Stopped => "Arrêté",
            ProcState::Zombie => "Zombie",
            ProcState::Idle => "Inactif",
            ProcState::Other => "Autre",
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
}

/// Global system metrics.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SystemStats {
    /// Horodatage (secondes Unix, fractionnaire).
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
}

pub fn now_ts() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Human-readable size in bytes (KiB, MiB, GiB...).
pub fn fmt_bytes(b: u64) -> String {
    const UNITS: [&str; 6] = ["o", "Kio", "Mio", "Gio", "Tio", "Pio"];
    let mut v = b as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{b} o")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

pub fn fmt_rate(bps: f64) -> String {
    if bps < 1.0 {
        "0".into()
    } else {
        format!("{}/s", fmt_bytes(bps as u64))
    }
}

/// Duration in htop format: `1d 02:03:04` or `02:03:04`.
pub fn fmt_duration(secs: u64) -> String {
    let d = secs / 86_400;
    let h = (secs % 86_400) / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if d > 0 {
        format!("{d}j {h:02}:{m:02}:{s:02}")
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
