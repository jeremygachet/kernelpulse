//! Which metrics are available on this machine, and why not when they are not.

use super::{CapStatus, Capability};
use crate::access::{AccessSources, Source};
use crate::config::Os;
use crate::gpu_usage::GpuSource;

/// Stable metric keys, in the order `capabilities` returns them. Translated by the interface.
pub const METRIC_KEYS: &[&str] = &[
    "cpu.breakdown",
    "io.other_users",
    "sensors.temperature",
    "gpu.usage",
    "collector.history",
    "net.connections",
    "access.camera",
    "access.microphone",
    "access.location",
];

/// Stable reason keys, the sources of the GPU figures included. Translated by the interface.
pub const REASON_KEYS: &[&str] = &[
    "not_supported_on_os",
    "needs_admin",
    "access_denied",
    "no_sensors_detected",
    "no_gpu_detected",
    "gpu_no_counters",
    "gpu_engine_counters",
    "gpu_drm_clients",
    "gpu_drm_clients_own",
    "gpu_busy_percent",
    "collector_not_running",
    "no_access_records",
    "no_device_detected",
    "through_sound_server",
    "through_video_devices",
    "some_apps_unmatched",
    "records_partly_refused",
];

/// What the platform offers right now; injectable so the logic is testable on any OS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlatformEnv {
    pub os: Os,
    pub is_admin: bool,
    pub can_read_other_io: bool,
    pub sensors_available: bool,
    /// The inventory lists a GPU.
    pub gpu_available: bool,
    /// Where its figures come from (`gpu_usage::detect_source`).
    pub gpu_source: Option<GpuSource>,
    pub collector_running: bool,
    pub access: AccessSources,
}

fn cap(metric: &str, reason: Option<&str>) -> Capability {
    Capability {
        metric: metric.to_string(),
        status: if reason.is_some() {
            CapStatus::Unavailable
        } else {
            CapStatus::Available
        },
        reason: reason.map(str::to_string),
    }
}

/// The GPU line. It has several possible sources, so it names the one used.
fn gpu_cap(env: &PlatformEnv) -> Capability {
    use CapStatus::{Available, Partial, Unavailable};
    let (status, reason) = match env.gpu_source {
        Some(GpuSource::EngineCounters) => (Available, "gpu_engine_counters"),
        Some(GpuSource::DrmClients) if env.is_admin => (Available, "gpu_drm_clients"),
        Some(GpuSource::DrmClients) => (Partial, "gpu_drm_clients_own"),
        Some(GpuSource::BusyPercent) => (Partial, "gpu_busy_percent"),
        None if env.gpu_available => (Unavailable, "gpu_no_counters"),
        None => (Unavailable, "no_gpu_detected"),
    };
    Capability {
        metric: "gpu.usage".to_string(),
        status,
        reason: Some(reason.to_string()),
    }
}

fn source_cap(metric: &str, source: Source) -> Capability {
    match source {
        Source::Complete => cap(metric, None),
        Source::Limited(reason) => Capability {
            status: CapStatus::Partial,
            ..cap(metric, Some(reason))
        },
        Source::Missing(reason) => cap(metric, Some(reason)),
    }
}

/// Availability of every metric in `METRIC_KEYS`, in that order.
pub fn capabilities(env: &PlatformEnv) -> Vec<Capability> {
    let cpu = (env.os == Os::Windows).then_some("not_supported_on_os");
    let io = (!env.can_read_other_io).then_some(if env.is_admin {
        "access_denied"
    } else {
        "needs_admin"
    });
    let sensors = (!env.sensors_available).then_some("no_sensors_detected");
    let collector = (!env.collector_running).then_some("collector_not_running");
    vec![
        cap("cpu.breakdown", cpu),
        cap("io.other_users", io),
        cap("sensors.temperature", sensors),
        gpu_cap(env),
        cap("collector.history", collector),
        source_cap("net.connections", env.access.connections),
        source_cap("access.camera", env.access.camera),
        source_cap("access.microphone", env.access.microphone),
        source_cap("access.location", env.access.location),
    ]
}
