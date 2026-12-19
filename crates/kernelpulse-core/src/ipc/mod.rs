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
use crate::history::buffer::PendingRow;
use crate::jobs::{JobAction, JobInfo};
use crate::model::{ProcEvent, Snapshot};

/// Version of the protocol, checked in the `Hello` exchange: both sides must speak the same one
/// (no negotiation). Version 2 added `Pending` / `FlushNow`, version 3 `Snapshot::extras`,
/// version 4 `ProcEvent::parent` and the background tasks (`Jobs` / `JobControl`).
///
/// New variants go at the end of `Request` and `Response`: postcard encodes a variant by its
/// position, and a peer of another version must still read the greeting and the refusal.
pub const PROTO_VERSION: u16 = 4;

/// Most internal rows (a per-process window counts one per process) in one `Response::Pending`.
pub const MAX_PENDING_ROWS: usize = 5_000;
/// Most encoded bytes of the rows of one `Response::Pending`.
pub const MAX_PENDING_BYTES: usize = 1 << 20;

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
    /// What waits in the write buffer, and its rows from `since_ts` on (none when `since_ts` is
    /// infinite). Version 2.
    Pending {
        since_ts: f64,
    },
    /// Write the buffer now ("Write now"). Version 2.
    FlushNow,
    /// The background tasks of the collector. Version 4.
    Jobs,
    /// Suspend, resume or cancel one task. Version 4.
    JobControl {
        id: u64,
        action: JobAction,
    },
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
    /// Answer to `Request::Pending`: at most [`MAX_PENDING_ROWS`] rows and [`MAX_PENDING_BYTES`],
    /// oldest first, masked; `truncated` when some were left out. Version 2.
    Pending {
        info: PendingInfo,
        rows: Vec<PendingRow>,
        truncated: bool,
    },
    /// Answer to `Request::FlushNow`. Version 2.
    Flushed(FlushReport),
    /// Answer to `Request::Jobs`: every task, the finished ones included while they are kept.
    /// Version 4.
    Jobs(Vec<JobInfo>),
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

/// What waits in the write buffer of the collector. Counts are unsigned, timestamps are Unix
/// seconds.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PendingInfo {
    /// Rows waiting to be written.
    pub rows: u64,
    /// Their approximate size in memory (bytes).
    pub bytes: u64,
    /// When the oldest waiting row was recorded.
    pub since_ts: f64,
    /// When the next write is planned.
    pub next_flush_ts: f64,
    /// Rows abandoned since the collector started because the buffer was full.
    pub dropped_total: u64,
    /// Why the last write failed, while it keeps failing.
    pub last_error: Option<String>,
}

/// Outcome of a write asked for with [`WriteControl::flush_now`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct FlushReport {
    pub rows_written: u64,
    pub at_ts: f64,
}

/// What waits in the write buffer, with the waiting rows themselves (bounded).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PendingRows {
    pub info: PendingInfo,
    /// Oldest first, already masked.
    pub rows: Vec<PendingRow>,
    /// Some rows were left out to keep the answer bounded.
    pub truncated: bool,
}

/// Looks at and drives the write buffer of the collector on behalf of the interface, which never
/// writes the history itself while a collector runs. Every call may block (they talk to the
/// collector): the interface runs them on a worker thread.
pub trait WriteControl: Send + Sync {
    /// What is waiting to be written.
    fn pending(&self) -> anyhow::Result<PendingInfo>;
    /// Write the buffer now.
    fn flush_now(&self) -> anyhow::Result<FlushReport>;
    /// What is waiting, with the waiting rows from `since_ts` on (the History tab extends its
    /// curves with them).
    fn pending_rows(&self, _since_ts: f64) -> anyhow::Result<PendingRows> {
        anyhow::bail!("the waiting rows are not available")
    }
    /// False when no call can succeed (no collector): the interface then does not even ask.
    fn is_available(&self) -> bool {
        true
    }
}

/// The control used while no collector is reachable: every call fails with "unavailable".
#[derive(Debug, Clone, Copy, Default)]
pub struct NoWriteControl;

impl WriteControl for NoWriteControl {
    fn pending(&self) -> anyhow::Result<PendingInfo> {
        anyhow::bail!("the collector is not available")
    }

    fn flush_now(&self) -> anyhow::Result<FlushReport> {
        anyhow::bail!("the collector is not available")
    }

    fn pending_rows(&self, _since_ts: f64) -> anyhow::Result<PendingRows> {
        anyhow::bail!("the collector is not available")
    }

    fn is_available(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod write_control_tests {
    use super::*;

    #[test]
    fn pending_info_and_flush_report_roundtrip_postcard() {
        let info = PendingInfo {
            rows: 312,
            bytes: 31_200,
            since_ts: 1_700_000_000.5,
            next_flush_ts: 1_700_000_120.25,
            dropped_total: 40,
            last_error: Some("disk full".to_string()),
        };
        let bytes = postcard::to_stdvec(&info).expect("encode");
        assert_eq!(
            postcard::from_bytes::<PendingInfo>(&bytes).expect("decode"),
            info
        );

        let none = PendingInfo::default();
        let bytes = postcard::to_stdvec(&none).expect("encode");
        assert_eq!(
            postcard::from_bytes::<PendingInfo>(&bytes).expect("decode"),
            none
        );

        let report = FlushReport {
            rows_written: 312,
            at_ts: 1_700_000_030.0,
        };
        let bytes = postcard::to_stdvec(&report).expect("encode");
        assert_eq!(
            postcard::from_bytes::<FlushReport>(&bytes).expect("decode"),
            report
        );
    }

    #[test]
    fn no_write_control_reports_unavailable() {
        assert!(NoWriteControl.pending().is_err());
        assert!(NoWriteControl.flush_now().is_err());
        assert!(NoWriteControl.pending_rows(0.0).is_err());
        assert!(!NoWriteControl.is_available());
    }
}
