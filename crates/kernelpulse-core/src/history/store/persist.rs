//! Separate write paths for system rows and per-process rows.
//!
//! The collector writes system rows every `persist_every_secs` and per-process rows, aggregated
//! in memory, every `persist_process_secs`: the two cadences differ, whereas
//! [`Store::record_snapshot`] writes both at once (the interface still uses it).
//!
//! It also holds the atomic batched write of the collector's buffer ([`Store::write_batch`]).
//!
//! Added by T04 as a child module of `store` (it needs the private connection) so that the
//! retention work of T05 on `store.rs` itself does not overlap with it.

use anyhow::Result;
use rusqlite::{ErrorCode, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use super::Store;
use crate::history::buffer::{Batch, PendingRow};
use crate::model::{Pid, SystemStats};
use crate::redact::redact_for_storage;

// One text per kind of row, shared by every write path so that they cannot drift apart.
pub(super) const INSERT_SYSTEM: &str = "INSERT INTO system_samples (ts, cpu, mem_used, mem_total, swap_used, load1) VALUES (?1, ?2, ?3, ?4, ?5, ?6)";
pub(super) const INSERT_PROCESS: &str = "INSERT INTO process_samples (ts, pid, name, cpu, mem, read_bps, write_bps) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
pub(super) const INSERT_EVENT: &str = "INSERT INTO process_events (ts, pid, name, kind, lifetime, cmd, parent) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
pub(super) const INSERT_ANOMALY: &str = "INSERT INTO anomalies (ts, pid, name, kind, severity, message) VALUES (?1, ?2, ?3, ?4, ?5, ?6)";

/// One per-process row to persist: the aggregate of a process over a write window. Also sent
/// over IPC inside a pending row (postcard-compatible).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessRow {
    pub pid: Pid,
    pub name: String,
    /// Mean CPU (% of one core) over the window.
    pub cpu: f32,
    /// Peak resident memory (bytes) over the window.
    pub mem: u64,
    /// Mean read rate (bytes/s) over the window.
    pub read_bps: f64,
    /// Mean write rate (bytes/s) over the window.
    pub write_bps: f64,
}

/// What a batched write did.
#[derive(Debug, Clone, PartialEq)]
pub struct WriteReport {
    /// Internal rows written (a per-process row set counts one row per process): the unit of
    /// [`Batch::row_count`].
    pub rows_written: usize,
    pub checkpoint: CheckpointOutcome,
}

/// Result of the passive WAL checkpoint run after a batch. Never an error of the write itself:
/// the rows are already committed.
#[derive(Debug, Clone, PartialEq)]
pub enum CheckpointOutcome {
    /// Nothing was written, so no checkpoint was tried.
    Skipped,
    /// The checkpoint ran. A reader still holding the WAL can leave `checkpointed_frames` below
    /// `wal_frames` (the rest is folded back by a later checkpoint); both are `-1` for a
    /// database without a WAL (in memory).
    Completed {
        wal_frames: i64,
        checkpointed_frames: i64,
    },
    /// The checkpoint failed (reason inside); the data is safe, the WAL just stays longer.
    Failed(String),
}

/// How a failed batched write should be handled by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorClass {
    /// A row is invalid (constraint violation, row too big): retrying the same batch fails the
    /// same way, so the caller must not retry it unchanged.
    Permanent,
    /// Busy or locked database, full disk, I/O trouble: the same batch may succeed later.
    Transient,
}

impl ErrorClass {
    /// Class of a SQLite error. Anything not known to be permanent is transient, so that data
    /// is never given up on a guess.
    pub fn of(error: &rusqlite::Error) -> Self {
        match error {
            rusqlite::Error::SqliteFailure(e, _)
                if matches!(e.code, ErrorCode::ConstraintViolation | ErrorCode::TooBig) =>
            {
                Self::Permanent
            }
            _ => Self::Transient,
        }
    }
}

impl std::fmt::Display for ErrorClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Permanent => "permanent",
            Self::Transient => "transient",
        })
    }
}

/// A batched write that failed: nothing of the batch was written.
#[derive(Debug, thiserror::Error)]
#[error("history batch write failed ({class}): {source}")]
pub struct WriteError {
    class: ErrorClass,
    entry_index: Option<usize>,
    #[source]
    source: rusqlite::Error,
}

impl WriteError {
    fn new(source: rusqlite::Error) -> Self {
        Self {
            class: ErrorClass::of(&source),
            entry_index: None,
            source,
        }
    }

    fn at(entry_index: usize, source: rusqlite::Error) -> Self {
        Self {
            entry_index: Some(entry_index),
            ..Self::new(source)
        }
    }

    pub fn class(&self) -> ErrorClass {
        self.class
    }

    /// Position, in `Batch::rows`, of the entry whose insertion failed; `None` when the failure
    /// is not tied to an entry (opening or committing the transaction). Lets the caller drop a
    /// poisoned entry of a permanent failure instead of the whole batch.
    pub fn entry_index(&self) -> Option<usize> {
        self.entry_index
    }
}

/// Test instrumentation of a [`Store`]: counts the commits of its connection and injects a
/// checkpoint failure.
#[cfg(feature = "test-util")]
pub(super) struct TestProbe {
    commits: std::sync::Arc<std::sync::atomic::AtomicU64>,
    fail_next_checkpoint: bool,
}

#[cfg(feature = "test-util")]
impl TestProbe {
    pub(super) fn install(conn: &mut rusqlite::Connection) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        let commits = std::sync::Arc::new(AtomicU64::new(0));
        let counter = std::sync::Arc::clone(&commits);
        let hooked = conn.commit_hook(Some(move || {
            counter.fetch_add(1, Ordering::Relaxed);
            false // never roll back
        }));
        debug_assert!(hooked.is_ok(), "installing the commit hook cannot fail");
        Self {
            commits,
            fail_next_checkpoint: false,
        }
    }
}

/// Number of rows per kind, for tests (exposed by the `test-util` feature).
#[cfg(any(test, feature = "test-util"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampleCounts {
    pub system_rows: u64,
    pub process_rows: u64,
    /// Number of distinct timestamps in the per-process table: one per write.
    pub process_writes: u64,
}

impl Store {
    /// Records one system row.
    pub fn record_system(&mut self, s: &SystemStats) -> Result<()> {
        self.conn.execute(
            INSERT_SYSTEM,
            params![
                s.ts,
                s.cpu_total,
                s.mem_used as i64,
                s.mem_total as i64,
                s.swap_used as i64,
                s.load[0]
            ],
        )?;
        Ok(())
    }

    /// Records per-process rows sharing the timestamp `ts`, in one transaction.
    pub fn record_process_rows(&mut self, ts: f64, rows: &[ProcessRow]) -> Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(INSERT_PROCESS)?;
            for r in rows {
                stmt.execute(params![
                    ts,
                    r.pid,
                    r.name,
                    r.cpu,
                    r.mem as i64,
                    r.read_bps,
                    r.write_bps
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Writes a batch of the collector's buffer in one transaction: every row or none. Command
    /// lines are masked and capped exactly as [`Store::record_events`] does (masking an already
    /// masked line changes nothing). An empty batch opens no transaction.
    ///
    /// After the commit a passive WAL checkpoint runs; it never blocks (an open reader does not
    /// hold the write back) and its failure is only reported in [`WriteReport::checkpoint`].
    /// A failed write is classified ([`WriteError::class`]): a permanent error means a row of
    /// the batch is invalid.
    pub fn write_batch(&mut self, batch: &Batch) -> Result<WriteReport, WriteError> {
        if batch.row_count() == 0 {
            return Ok(WriteReport {
                rows_written: 0,
                checkpoint: CheckpointOutcome::Skipped,
            });
        }
        // The write lock is taken up front: a busy database fails before any work is done.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(WriteError::new)?;
        let mut rows_written = 0;
        {
            let mut system = tx.prepare_cached(INSERT_SYSTEM).map_err(WriteError::new)?;
            let mut process = tx.prepare_cached(INSERT_PROCESS).map_err(WriteError::new)?;
            let mut event = tx.prepare_cached(INSERT_EVENT).map_err(WriteError::new)?;
            let mut anomaly = tx.prepare_cached(INSERT_ANOMALY).map_err(WriteError::new)?;
            for (index, entry) in batch.rows.iter().enumerate() {
                let at = |e| WriteError::at(index, e);
                match entry {
                    PendingRow::System(s) => {
                        system
                            .execute(params![
                                s.ts,
                                s.cpu_total,
                                s.mem_used as i64,
                                s.mem_total as i64,
                                s.swap_used as i64,
                                s.load[0]
                            ])
                            .map_err(at)?;
                        rows_written += 1;
                    }
                    PendingRow::Processes { ts, rows } => {
                        for r in rows {
                            process
                                .execute(params![
                                    ts,
                                    r.pid,
                                    r.name,
                                    r.cpu,
                                    r.mem as i64,
                                    r.read_bps,
                                    r.write_bps
                                ])
                                .map_err(at)?;
                        }
                        rows_written += rows.len();
                    }
                    PendingRow::Event(e) => {
                        event
                            .execute(params![
                                e.ts,
                                e.pid,
                                e.name,
                                e.kind.as_str(),
                                e.lifetime,
                                redact_for_storage(&e.cmd),
                                e.parent
                            ])
                            .map_err(at)?;
                        rows_written += 1;
                    }
                    PendingRow::Anomaly(a) => {
                        anomaly
                            .execute(params![
                                a.since,
                                a.pid,
                                a.name,
                                a.kind.label_key(),
                                a.severity.label_key(),
                                a.message
                            ])
                            .map_err(at)?;
                        rows_written += 1;
                    }
                }
            }
        }
        // A dropped transaction rolls back: an error above leaves nothing of the batch.
        tx.commit().map_err(WriteError::new)?;
        Ok(WriteReport {
            rows_written,
            checkpoint: self.checkpoint_passive(),
        })
    }

    /// `PRAGMA wal_checkpoint(PASSIVE)`: folds back what no reader needs, never waits for one.
    fn checkpoint_passive(&mut self) -> CheckpointOutcome {
        #[cfg(feature = "test-util")]
        if std::mem::take(&mut self.probe.fail_next_checkpoint) {
            return CheckpointOutcome::Failed("injected checkpoint failure".into());
        }
        let result = self
            .conn
            .query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |r| {
                Ok((r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
            });
        match result {
            Ok((wal_frames, checkpointed_frames)) => CheckpointOutcome::Completed {
                wal_frames,
                checkpointed_frames,
            },
            Err(e) => {
                log::warn!("passive WAL checkpoint failed: {e}");
                CheckpointOutcome::Failed(e.to_string())
            }
        }
    }

    /// Commits made on this store's connection since it was opened (the opening's own included).
    #[cfg(feature = "test-util")]
    pub fn commit_count(&self) -> u64 {
        self.probe
            .commits
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Makes the passive checkpoint of the next [`Store::write_batch`] fail, once (a real
    /// `SQLITE_BUSY` cannot be provoked with `PASSIVE`).
    #[cfg(feature = "test-util")]
    pub fn fail_next_checkpoint(&mut self) {
        self.probe.fail_next_checkpoint = true;
    }

    /// Row counts of the sample tables.
    #[cfg(any(test, feature = "test-util"))]
    pub fn sample_counts(&self) -> Result<SampleCounts> {
        let count = |sql: &str| -> Result<u64> {
            Ok(self.conn.query_row(sql, [], |r| r.get::<_, i64>(0))? as u64)
        };
        Ok(SampleCounts {
            system_rows: count("SELECT COUNT(*) FROM system_samples")?,
            process_rows: count("SELECT COUNT(*) FROM process_samples")?,
            process_writes: count("SELECT COUNT(DISTINCT ts) FROM process_samples")?,
        })
    }
}
