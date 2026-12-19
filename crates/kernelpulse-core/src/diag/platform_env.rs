//! Reads what the platform offers, for [`super::capabilities::capabilities`].

use sysinfo::Components;

use super::capabilities::{CollectorState, PlatformEnv};
use crate::config::Os;
use crate::platform::user::is_elevated;
use crate::{access, gpu_usage};

/// Every platform fact the Diagnostic tells, gathered here and nowhere else. `gpu_available`
/// comes from the inventory. Whether the collector runs is known by the caller: `false` here.
/// Reads the system (registry, `/proc`, performance counters): never on the interface thread.
pub fn read_platform_env(gpu_available: bool) -> PlatformEnv {
    let is_admin = is_elevated();
    PlatformEnv {
        os: Os::current(),
        is_admin,
        can_read_other_io: can_read_other_io(is_admin),
        sensors_available: sensors_available(),
        gpu_available,
        gpu_source: gpu_usage::detect_source(),
        collector: CollectorState::Absent,
        access: access::sources(),
    }
}

/// The first process belongs to the administrator: its counters tell for the other users' ones.
#[cfg(target_os = "linux")]
fn can_read_other_io(_is_admin: bool) -> bool {
    std::fs::read("/proc/1/io").is_ok()
}

/// Windows opens the programs of other users only to an elevated one.
#[cfg(not(target_os = "linux"))]
fn can_read_other_io(is_admin: bool) -> bool {
    is_admin
}

/// A sensor that is listed but gives no temperature does not count.
fn sensors_available() -> bool {
    Components::new_with_refreshed_list()
        .is_ok_and(|list| list.iter().any(|c| c.temperature().is_some()))
}
