//! Diagnostic data: the machine inventory and which metrics are available.

pub mod activity;
pub mod capabilities;
pub mod inventory;
pub mod platform_env;
pub mod procstat;

use serde::{Deserialize, Serialize};

/// What the machine is made of.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Inventory {
    pub host_name: String,
    pub os_name: String,
    pub kernel: Option<String>,
    pub cpu: CpuInfo,
    pub mem_total: u64,
    pub swap_total: u64,
    pub disks: Vec<DiskInfo>,
    pub nets: Vec<NetInfo>,
    /// `None` when no GPU information is available (never a zeroed value).
    pub gpu: Option<GpuInfo>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CpuInfo {
    pub model: String,
    pub vendor: String,
    /// Physical cores; equals `logical_cores` when the system does not tell.
    pub physical_cores: usize,
    /// Logical CPUs as listed by the system (not the cgroup-limited parallelism).
    pub logical_cores: usize,
    pub max_freq_mhz: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskInfo {
    pub name: String,
    pub mount_point: String,
    pub file_system: String,
    pub total_bytes: u64,
    pub removable: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NetInfo {
    pub name: String,
    pub mac: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GpuInfo {
    pub name: String,
    pub vram_bytes: Option<u64>,
}

/// Whether a metric can be measured on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CapStatus {
    Available,
    /// Measured, but with a limitation (see `reason`).
    Partial,
    Unavailable,
    /// It cannot be told from here (see `reason`).
    Unknown,
}

/// Availability of one metric. `metric` and `reason` are stable keys (`cpu.breakdown`,
/// `needs_admin`) that the interface translates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Capability {
    pub metric: String,
    pub status: CapStatus,
    /// Why the metric is limited or missing, or the source of one that can have several.
    pub reason: Option<String>,
}
