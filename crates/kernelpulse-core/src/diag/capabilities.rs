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
    "sensors_need_admin",
    "no_gpu_detected",
    "gpu_no_counters",
    "gpu_engine_counters",
    "gpu_drm_clients",
    "gpu_drm_clients_own",
    "gpu_drm_clients_collector",
    "gpu_busy_percent",
    "collector_not_running",
    "collector_refused",
    "collector_other_version",
    "collector_state_pending",
    "collector_own_rights",
    "history_write_failed",
    "no_access_records",
    "no_device_detected",
    "through_sound_server",
    "through_video_devices",
    "some_apps_unmatched",
    "records_partly_refused",
];

/// What is known of the collector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollectorState {
    /// Looked for, no answer yet.
    Searching,
    /// It measures; its state has not arrived yet.
    Connected,
    /// It measures and writes the history.
    Recording,
    /// It measures, but cannot write the history.
    WriteFailed,
    /// One of another version runs, which cannot be talked to.
    OtherVersion,
    /// The program that answers is not the expected one.
    Refused,
    Absent,
}

impl CollectorState {
    /// Whether the figures come from it: its rights count then, not those of this program.
    fn measures(self) -> bool {
        matches!(self, Self::Connected | Self::Recording | Self::WriteFailed)
    }
}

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
    pub collector: CollectorState,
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
        Some(GpuSource::DrmClients) if env.collector.measures() => {
            (Partial, "gpu_drm_clients_collector")
        }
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

/// A metric that cannot be told from here.
fn unknown(metric: &str, reason: &str) -> Capability {
    Capability {
        status: CapStatus::Unknown,
        ..cap(metric, Some(reason))
    }
}

/// Disk activity of the other users' programs.
fn io_cap(env: &PlatformEnv) -> Capability {
    const METRIC: &str = "io.other_users";
    if env.collector.measures() {
        return unknown(METRIC, "collector_own_rights");
    }
    let refused = if env.is_admin {
        "access_denied"
    } else {
        "needs_admin"
    };
    cap(METRIC, (!env.can_read_other_io).then_some(refused))
}

/// The temperatures. Windows gives them to administrators only, so without these rights an empty
/// answer does not mean that there is no sensor.
fn sensors_cap(env: &PlatformEnv) -> Capability {
    const METRIC: &str = "sensors.temperature";
    let windows = env.os == Os::Windows;
    if windows && env.collector.measures() {
        return unknown(METRIC, "collector_own_rights");
    }
    let reason = if windows && !env.is_admin {
        "sensors_need_admin"
    } else {
        "no_sensors_detected"
    };
    cap(METRIC, (!env.sensors_available).then_some(reason))
}

fn history_cap(state: CollectorState) -> Capability {
    const METRIC: &str = "collector.history";
    match state {
        CollectorState::Recording => cap(METRIC, None),
        CollectorState::WriteFailed => cap(METRIC, Some("history_write_failed")),
        CollectorState::Refused => cap(METRIC, Some("collector_refused")),
        CollectorState::Absent => cap(METRIC, Some("collector_not_running")),
        CollectorState::OtherVersion => unknown(METRIC, "collector_other_version"),
        CollectorState::Searching | CollectorState::Connected => {
            unknown(METRIC, "collector_state_pending")
        }
    }
}

/// Availability of every metric in `METRIC_KEYS`, in that order.
pub fn capabilities(env: &PlatformEnv) -> Vec<Capability> {
    let cpu = (env.os == Os::Windows).then_some("not_supported_on_os");
    // On Linux, what a program sees of the other users depends on its rights: while the collector
    // measures, what this program found says nothing, as for the disk activity. On Windows the
    // tables and the consent records do not depend on administrator rights, and the collector
    // runs as the same user: they are the same for both.
    let by_collector = env.os == Os::Linux && env.collector.measures();
    let access = |metric, source| match source {
        Source::Complete | Source::Limited("needs_admin") if by_collector => {
            unknown(metric, "collector_own_rights")
        }
        other => source_cap(metric, other),
    };
    vec![
        cap("cpu.breakdown", cpu),
        io_cap(env),
        sensors_cap(env),
        gpu_cap(env),
        history_cap(env.collector),
        access("net.connections", env.access.connections),
        access("access.camera", env.access.camera),
        access("access.microphone", env.access.microphone),
        access("access.location", env.access.location),
    ]
}
