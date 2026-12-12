//! Owned by T07.
//!
//! Hardware and system inventory, read once.

use std::sync::OnceLock;

use sysinfo::{Disks, Gpus, Networks, System};

use super::{CpuInfo, DiskInfo, GpuInfo, Inventory, NetInfo};

/// The machine inventory. It is read from the system on the first call only (it takes a few
/// hundred milliseconds with a GPU driver around) and cloned from memory afterwards.
pub fn inventory() -> Inventory {
    static INVENTORY: OnceLock<Inventory> = OnceLock::new();
    INVENTORY.get_or_init(read_inventory).clone()
}

fn read_inventory() -> Inventory {
    let Ok(mut sys) = System::new() else {
        return Inventory::default();
    };
    sys.refresh_memory();
    sys.refresh_cpu_usage();
    sys.refresh_cpu_frequency();
    let cpus = sys.cpus();
    // The CPUs the system lists, not `available_parallelism()` (cgroup quotas lower it).
    let logical_cores = cpus.len();
    let physical = System::physical_core_count().unwrap_or(logical_cores);
    let cpu = CpuInfo {
        model: cpus
            .first()
            .map(|c| c.brand().trim().to_string())
            .unwrap_or_default(),
        vendor: cpus
            .first()
            .map(|c| c.vendor_id().trim().to_string())
            .unwrap_or_default(),
        // Containers and exotic topologies can report more physical than logical cores.
        physical_cores: physical.clamp(1, logical_cores.max(1)),
        logical_cores,
        max_freq_mhz: max_freq_mhz(cpus.iter().map(|c| c.frequency())),
    };

    let disks = Disks::new_with_refreshed_list()
        .map(|d| {
            d.iter()
                .map(|d| DiskInfo {
                    name: d.name().to_string_lossy().into_owned(),
                    mount_point: d.mount_point().display().to_string(),
                    file_system: d.file_system().to_string_lossy().into_owned(),
                    total_bytes: d.total_space(),
                    removable: d.is_removable(),
                })
                .collect()
        })
        .unwrap_or_default();

    let nets = Networks::new_with_refreshed_list()
        .map(|n| {
            n.iter()
                .filter(|(_, data)| !is_loopback(data))
                .map(|(name, data)| NetInfo {
                    name: name.to_string_lossy().into_owned(),
                    mac: Some(data.mac_address().to_string()).filter(|m| m != "00:00:00:00:00:00"),
                })
                .collect()
        })
        .unwrap_or_default();

    let probes: Vec<GpuProbe> = Gpus::new_with_refreshed_list()
        .map(|g| {
            g.iter()
                .map(|g| GpuProbe {
                    vendor: g.vendor().map(str::to_string),
                    model: g.model().map(str::to_string),
                    total_memory: g.total_memory(),
                })
                .collect()
        })
        .unwrap_or_default();

    Inventory {
        host_name: System::host_name().unwrap_or_default(),
        os_name: System::long_os_version().unwrap_or_default(),
        kernel: System::kernel_version().ok(),
        cpu,
        mem_total: sys.total_memory(),
        swap_total: sys.total_swap(),
        disks,
        nets,
        gpu: select_gpu(&probes),
    }
}

/// Whether an interface only carries local traffic (every address it has is a loopback one).
/// Its traffic is noise for the user, so it is left out of the inventory and of the rates.
pub(crate) fn is_loopback(data: &sysinfo::NetworkData) -> bool {
    let nets = data.ip_networks();
    !nets.is_empty() && nets.iter().all(|n| n.addr.is_loopback())
}

/// Highest CPU frequency known, in MHz. Linux publishes the hardware maximum; elsewhere the
/// highest frequency the system reports is the best available figure. Zero means unknown.
fn max_freq_mhz(reported: impl Iterator<Item = u64>) -> Option<u64> {
    #[cfg(target_os = "linux")]
    if let Some(khz) =
        std::fs::read_to_string("/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .filter(|&k| k > 0)
    {
        return Some(khz / 1000);
    }
    reported.max().filter(|&mhz| mhz > 0)
}

/// What the system says about one graphics device (the raw material of [`select_gpu`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GpuProbe {
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub total_memory: Option<u64>,
}

/// Picks the GPU to show: the one with the most video memory (a discrete card over an integrated
/// one). Devices with no name are ignored, and a memory size of zero means "unknown": the result
/// is `None` or carries `vram_bytes: None`, never a zeroed value.
pub fn select_gpu(probes: &[GpuProbe]) -> Option<GpuInfo> {
    probes
        .iter()
        .filter_map(|p| {
            let name = [p.vendor.as_deref(), p.model.as_deref()]
                .into_iter()
                .flatten()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            (!name.is_empty()).then(|| GpuInfo {
                name,
                vram_bytes: p.total_memory.filter(|&b| b > 0),
            })
        })
        .max_by_key(|g| g.vram_bytes.unwrap_or(0))
}
