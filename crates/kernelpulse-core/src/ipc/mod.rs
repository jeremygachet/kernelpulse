//! Messages exchanged between the interface and the collector, and the state the collector
//! shares with its IPC server.
//!
//! Wire format: postcard. Every type here derives `Serialize + Deserialize + PartialEq` and must
//! not use `skip_serializing_if`, `flatten` or `untagged`, which postcard cannot decode.
//!
//! Transport, server and client live in the submodules (T13).

pub mod client;
pub mod server;
pub mod transport;

pub use transport::IpcError;

use serde::{Deserialize, Serialize};

use crate::analyzer::Anomaly;
use crate::model::{ProcEvent, Snapshot};

/// Version of the protocol, negotiated in the `Hello` exchange.
pub const PROTO_VERSION: u16 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Request {
    /// First message of every connection.
    Hello {
        proto: u16,
    },
    /// Start receiving `Response::Live` every `interval_ms`.
    Subscribe {
        interval_ms: u32,
    },
    Unsubscribe,
    Status,
    /// The settings file changed: re-read it.
    ReloadSettings,
    /// Run the maintenance (purge, roll-up) now.
    MaintenanceNow,
}

// `Live` carries a whole snapshot, far larger than the other variants. Boxing it would change how
// every producer builds the message, for no gain: a response lives for one send.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Response {
    Hello {
        proto: u16,
        collector_version: String,
    },
    Refused {
        reason: String,
    },
    Live {
        snapshot: Snapshot,
        anomalies: Vec<Anomaly>,
        events: Vec<ProcEvent>,
    },
    Status(CollectorStatus),
    MaintenanceDone(MaintenanceReport),
    Error(String),
}

/// Health of the collector, shown in the diagnostic tab.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CollectorStatus {
    pub pid: u32,
    pub interval_ms: u32,
    pub last_sample_ts: f64,
    pub store_error: Option<String>,
    /// CPU used by the collector itself (% of one core).
    pub self_cpu: f32,
    /// Resident memory of the collector (bytes).
    pub self_rss: u64,
    pub store_bytes: u64,
    pub last_maintenance_ts: Option<f64>,
    /// Stable warning keys (for example `autostart_hash_changed`), translated by the interface.
    pub warnings: Vec<String>,
}

/// Outcome of one maintenance run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaintenanceReport {
    pub purged_rows: u64,
    pub size_bytes: u64,
}

/// What the collector knows right now; the IPC server reads it, the sampling loop writes it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LiveState {
    pub snapshot: Snapshot,
    pub anomalies: Vec<Anomaly>,
    pub events: Vec<ProcEvent>,
    pub status: CollectorStatus,
}

impl LiveState {
    /// A state that holds `snapshot` and nothing else (no anomaly, no event, default status).
    pub fn from_snapshot(snapshot: Snapshot) -> Self {
        Self {
            snapshot,
            ..Self::default()
        }
    }
}

/// Runs the maintenance of the database on behalf of the interface, which never writes to the
/// database itself.
pub trait MaintenanceRunner: Send + Sync {
    /// Purge and roll up now.
    fn run_now(&self) -> anyhow::Result<MaintenanceReport>;
    /// Tell the writer that the settings changed. Has no effect for `DirectMaintenance` (the
    /// interface writes only when no collector runs, and reads the settings itself).
    fn reload_settings(&self) -> anyhow::Result<()>;
}
