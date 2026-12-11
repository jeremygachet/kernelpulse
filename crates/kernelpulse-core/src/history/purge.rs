//! Owned by T05.
//!
//! Batched purge by tier and size ceiling.
//!
//! Every deletion goes by batches of [`PURGE_BATCH`] rows, each in its own transaction, with a
//! pause in between: the collector keeps writing while a purge runs (WAL mode, busy timeout of
//! five seconds on both sides), and the freed pages are given back to the file progressively
//! by a bounded `incremental_vacuum`.
//!
//! Deferred to lot 2 (J7): running the purge preferably when the PC is idle (it needs the idle
//! detection of T30, Windows only). Lot 1 delivers the small batches and the progressive
//! recovery of space.

use std::time::Duration;

use anyhow::Result;
use rusqlite::Connection;

use super::store::Store;
use crate::ipc::{MaintenanceReport, MaintenanceRunner};
use crate::retention::RetentionPolicy;

/// Rows deleted per statement (and per transaction).
pub const PURGE_BATCH: usize = 5_000;

/// Pages given back to the file by one maintenance run (`incremental_vacuum`).
pub(super) const VACUUM_PAGES_PER_RUN: u32 = 4_096;

/// Pause between two full batches, so that a concurrent writer gets the lock.
const BATCH_PAUSE: Duration = Duration::from_millis(2);

/// A table with a timestamp column, and the expression identifying one of its rows.
struct TimedTable {
    name: &'static str,
    key: &'static str,
}

const SYSTEM_TABLES: [TimedTable; 3] = [
    TimedTable {
        name: "system_samples",
        key: "rowid",
    },
    TimedTable {
        name: "system_minute",
        key: "ts",
    },
    TimedTable {
        name: "system_hour",
        key: "ts",
    },
];
const PROCESS_TABLES: [TimedTable; 3] = [
    TimedTable {
        name: "process_samples",
        key: "rowid",
    },
    TimedTable {
        name: "process_minute",
        key: "ts, name",
    },
    TimedTable {
        name: "process_hour",
        key: "ts, name",
    },
];
const EVENT_TABLES: [TimedTable; 1] = [TimedTable {
    name: "process_events",
    key: "rowid",
}];
const ANOMALY_TABLES: [TimedTable; 1] = [TimedTable {
    name: "anomalies",
    key: "rowid",
}];

fn all_tables() -> impl Iterator<Item = &'static TimedTable> {
    SYSTEM_TABLES
        .iter()
        .chain(&PROCESS_TABLES)
        .chain(&EVENT_TABLES)
        .chain(&ANOMALY_TABLES)
}

/// Deletes the rows of `table` older than `cutoff`, `PURGE_BATCH` at a time.
fn delete_older_than(conn: &Connection, table: &TimedTable, cutoff: f64) -> Result<usize> {
    let TimedTable { name, key } = table;
    let sql = format!(
        "DELETE FROM {name} WHERE ({key}) IN (SELECT {key} FROM {name} WHERE ts < ?1 LIMIT {PURGE_BATCH})"
    );
    let mut total = 0;
    loop {
        let n = conn.execute(&sql, [cutoff])?;
        total += n;
        if n < PURGE_BATCH {
            return Ok(total);
        }
        std::thread::sleep(BATCH_PAUSE);
    }
}

impl Store {
    /// Deletes what is past its retention. System and process measures have their own
    /// durations: nothing of a family is kept beyond the longest of its three tiers, events and
    /// anomalies have their own too. (Rows leave the raw and minute tiers by roll-up, see
    /// [`Store::rollup`], which `maintenance` runs first; this only drops what is expired.)
    /// Returns the number of rows deleted.
    pub fn purge(&mut self, now: f64, p: &RetentionPolicy) -> Result<usize> {
        let horizon = |hours: u32, minute_days: u32, hour_days: u32| {
            let secs = (f64::from(hours) * 3_600.0)
                .max(f64::from(minute_days) * 86_400.0)
                .max(f64::from(hour_days) * 86_400.0);
            now - secs
        };
        let families: [(&[TimedTable], f64); 4] = [
            (
                &SYSTEM_TABLES,
                horizon(p.system.raw_hours, p.system.minute_days, p.system.hour_days),
            ),
            (
                &PROCESS_TABLES,
                horizon(
                    p.process.raw_hours,
                    p.process.minute_days,
                    p.process.hour_days,
                ),
            ),
            (&EVENT_TABLES, now - f64::from(p.events_days) * 86_400.0),
            (
                &ANOMALY_TABLES,
                now - f64::from(p.anomalies_days) * 86_400.0,
            ),
        ];
        let mut deleted = 0;
        for (tables, cutoff) in families {
            for table in tables {
                deleted += delete_older_than(&self.conn, table, cutoff)?;
            }
        }
        Ok(deleted)
    }

    /// Size of the data actually in use, excluding free pages and the WAL (bytes).
    fn used_bytes(&self) -> Result<u64> {
        let bytes: i64 = self.conn.query_row(
            "SELECT (page_count - freelist_count) * page_size
             FROM pragma_page_count(), pragma_freelist_count(), pragma_page_size()",
            [],
            |r| r.get(0),
        )?;
        Ok(bytes.max(0) as u64)
    }

    /// Oldest and newest timestamp over every table, `None` when the database holds no data.
    fn time_bounds(&self) -> Result<Option<(f64, f64)>> {
        let union = all_tables()
            .map(|t| format!("SELECT MIN(ts) AS lo, MAX(ts) AS hi FROM {}", t.name))
            .collect::<Vec<_>>()
            .join(" UNION ALL ");
        let (lo, hi): (Option<f64>, Option<f64>) = self.conn.query_row(
            &format!("SELECT MIN(lo), MAX(hi) FROM ({union})"),
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(lo.zip(hi))
    }

    /// Keeps the database under `max_bytes` by deleting the oldest data first, over every table
    /// (the most recent instant is never deleted). Returns the number of rows deleted.
    ///
    /// The freed pages are given back to the file and the WAL is truncated, so that
    /// [`Store::size_bytes`] really goes down. If the file has not been converted to
    /// incremental auto-vacuum yet (migration deferred for lack of disk space), the pages are
    /// kept for reuse and the file stops growing instead.
    pub fn enforce_size_cap(&mut self, max_bytes: u64) -> Result<usize> {
        let mut deleted = 0;
        let mut step: Option<f64> = None;
        loop {
            let used = self.used_bytes()?;
            if used <= max_bytes {
                break;
            }
            let Some((oldest, newest)) = self.time_bounds()? else {
                break;
            };
            if oldest >= newest {
                break;
            }
            // First guess: the share of the time span that matches the share of excess bytes,
            // then double while it is not enough.
            let step_secs = step.map_or_else(
                || {
                    let excess = (used - max_bytes) as f64 / used as f64;
                    ((newest - oldest) * excess * 1.1).max(3_600.0)
                },
                |s| s * 2.0,
            );
            step = Some(step_secs);
            let cutoff = (oldest + step_secs).min(newest);
            for table in all_tables() {
                deleted += delete_older_than(&self.conn, table, cutoff)?;
            }
        }
        if deleted > 0 {
            self.free_pages("PRAGMA incremental_vacuum")?;
            self.truncate_wal()?;
        }
        Ok(deleted)
    }

    /// Gives back at most `max_pages` free pages to the file system.
    pub(super) fn reclaim_free_pages(&mut self, max_pages: u32) -> Result<()> {
        self.free_pages(&format!("PRAGMA incremental_vacuum({max_pages})"))
    }

    /// Runs an `incremental_vacuum` pragma to completion: SQLite frees one page per row stepped.
    fn free_pages(&self, pragma: &str) -> Result<()> {
        let mut stmt = self.conn.prepare(pragma)?;
        let mut rows = stmt.query([])?;
        while rows.next()?.is_some() {}
        Ok(())
    }

    /// Folds the WAL into the database file and truncates it.
    fn truncate_wal(&self) -> Result<()> {
        // Best effort: a reader that holds the WAL open only delays the truncation.
        if let Err(e) = self
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        {
            log::debug!("WAL truncation postponed: {e}");
        }
        Ok(())
    }
}

/// Maintenance run by the interface itself when no collector is running (no concurrent writer).
/// It opens the database for writing each time: nothing is kept open between runs.
pub struct DirectMaintenance {
    pub db_path: std::path::PathBuf,
    pub policy: RetentionPolicy,
}

impl MaintenanceRunner for DirectMaintenance {
    fn run_now(&self) -> Result<MaintenanceReport> {
        let mut store = Store::open(&self.db_path)?;
        store.maintenance(crate::model::now_ts(), &self.policy)
    }

    /// Nothing to tell: the policy is read again by whoever builds the next runner.
    fn reload_settings(&self) -> Result<()> {
        Ok(())
    }
}
