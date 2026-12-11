//! Separate write paths for system rows and per-process rows.
//!
//! The collector writes system rows every `persist_every_secs` and per-process rows, aggregated
//! in memory, every `persist_process_secs`: the two cadences differ, whereas
//! [`Store::record_snapshot`] writes both at once (the interface still uses it).
//!
//! Added by T04 as a child module of `store` (it needs the private connection) so that the
//! retention work of T05 on `store.rs` itself does not overlap with it.

use anyhow::Result;
use rusqlite::params;

use super::Store;
use crate::model::{Pid, SystemStats};

/// One per-process row to persist: the aggregate of a process over a write window.
#[derive(Debug, Clone, PartialEq)]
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
            "INSERT INTO system_samples (ts, cpu, mem_used, mem_total, swap_used, load1) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![s.ts, s.cpu_total, s.mem_used as i64, s.mem_total as i64, s.swap_used as i64, s.load[0]],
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
            let mut stmt = tx.prepare_cached(
                "INSERT INTO process_samples (ts, pid, name, cpu, mem, read_bps, write_bps) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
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
