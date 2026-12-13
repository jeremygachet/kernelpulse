//! Minute and hour roll-ups of the raw samples.
//!
//! Raw samples older than `raw_hours` become one row per minute (`avg_*` and `max_*` columns),
//! minute rows older than `minute_days` become one row per hour. The system and process
//! families have independent durations. Process samples are aggregated by program name: the
//! instances sampled at the same instant are summed, and the largest number of simultaneous
//! instances is kept in `instances`.
//!
//! The work is cut into one-hour (raw) or one-day (minute) slices, each in its own short
//! transaction, so that a long catch-up never holds the write lock for long. A slice inserts
//! its buckets and deletes the rows it consumed in the same transaction: a roll-up can be
//! interrupted at any point and run again, and running it twice changes nothing. Buckets
//! already present are merged with a weighted average, never overwritten.

use anyhow::Result;
use rusqlite::{Connection, Transaction, TransactionBehavior};

use super::store::Store;
use crate::retention::RetentionPolicy;

/// Raw rows are rolled up by slices of this length (seconds).
const RAW_SLICE_SECS: f64 = 3_600.0;
/// Minute rows are rolled up by slices of this length (seconds).
const MINUTE_SLICE_SECS: f64 = 86_400.0;

/// What one roll-up run wrote (buckets inserted or merged, per destination table).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RollupStats {
    pub system_minute_rows: usize,
    pub system_hour_rows: usize,
    pub process_minute_rows: usize,
    pub process_hour_rows: usize,
}

const SYSTEM_RAW_TO_MINUTE: &str = "
INSERT INTO system_minute
    (ts, n, avg_cpu, max_cpu, avg_mem_used, max_mem_used, mem_total,
     avg_swap_used, max_swap_used, avg_load1, max_load1)
SELECT CAST(ts / 60 AS INTEGER) * 60, COUNT(*), AVG(cpu), MAX(cpu), AVG(mem_used), MAX(mem_used),
       MAX(mem_total), AVG(swap_used), MAX(swap_used), AVG(load1), MAX(load1)
FROM system_samples WHERE ts < ?1 GROUP BY 1
ON CONFLICT(ts) DO UPDATE SET
    avg_cpu = (avg_cpu * n + excluded.avg_cpu * excluded.n) / (n + excluded.n),
    max_cpu = MAX(max_cpu, excluded.max_cpu),
    avg_mem_used = (avg_mem_used * n + excluded.avg_mem_used * excluded.n) / (n + excluded.n),
    max_mem_used = MAX(max_mem_used, excluded.max_mem_used),
    mem_total = MAX(mem_total, excluded.mem_total),
    avg_swap_used = (avg_swap_used * n + excluded.avg_swap_used * excluded.n) / (n + excluded.n),
    max_swap_used = MAX(max_swap_used, excluded.max_swap_used),
    avg_load1 = (avg_load1 * n + excluded.avg_load1 * excluded.n) / (n + excluded.n),
    max_load1 = MAX(max_load1, excluded.max_load1),
    n = n + excluded.n";

const SYSTEM_MINUTE_TO_HOUR: &str = "
INSERT INTO system_hour
    (ts, n, avg_cpu, max_cpu, avg_mem_used, max_mem_used, mem_total,
     avg_swap_used, max_swap_used, avg_load1, max_load1)
SELECT CAST(ts / 3600 AS INTEGER) * 3600, SUM(n), SUM(avg_cpu * n) / SUM(n), MAX(max_cpu),
       SUM(avg_mem_used * n) / SUM(n), MAX(max_mem_used), MAX(mem_total),
       SUM(avg_swap_used * n) / SUM(n), MAX(max_swap_used),
       SUM(avg_load1 * n) / SUM(n), MAX(max_load1)
FROM system_minute WHERE ts < ?1 GROUP BY 1
ON CONFLICT(ts) DO UPDATE SET
    avg_cpu = (avg_cpu * n + excluded.avg_cpu * excluded.n) / (n + excluded.n),
    max_cpu = MAX(max_cpu, excluded.max_cpu),
    avg_mem_used = (avg_mem_used * n + excluded.avg_mem_used * excluded.n) / (n + excluded.n),
    max_mem_used = MAX(max_mem_used, excluded.max_mem_used),
    mem_total = MAX(mem_total, excluded.mem_total),
    avg_swap_used = (avg_swap_used * n + excluded.avg_swap_used * excluded.n) / (n + excluded.n),
    max_swap_used = MAX(max_swap_used, excluded.max_swap_used),
    avg_load1 = (avg_load1 * n + excluded.avg_load1 * excluded.n) / (n + excluded.n),
    max_load1 = MAX(max_load1, excluded.max_load1),
    n = n + excluded.n";

/// Merge clause shared by the two process roll-ups.
const PROCESS_MERGE: &str = "
ON CONFLICT(ts, name) DO UPDATE SET
    avg_cpu = (avg_cpu * n + excluded.avg_cpu * excluded.n) / (n + excluded.n),
    max_cpu = MAX(max_cpu, excluded.max_cpu),
    avg_mem = (avg_mem * n + excluded.avg_mem * excluded.n) / (n + excluded.n),
    max_mem = MAX(max_mem, excluded.max_mem),
    avg_read_bps = (avg_read_bps * n + excluded.avg_read_bps * excluded.n) / (n + excluded.n),
    max_read_bps = MAX(max_read_bps, excluded.max_read_bps),
    avg_write_bps = (avg_write_bps * n + excluded.avg_write_bps * excluded.n) / (n + excluded.n),
    max_write_bps = MAX(max_write_bps, excluded.max_write_bps),
    instances = MAX(instances, excluded.instances),
    n = n + excluded.n";

const PROCESS_COLUMNS: &str = "(ts, name, n, avg_cpu, max_cpu, avg_mem, max_mem, avg_read_bps, max_read_bps, avg_write_bps, max_write_bps, instances)";

/// Process raw-to-minute roll-up. The statement has no lower time bound (older rows were
/// already consumed): it must be driven by the time index, which reads only the rows of the
/// slice. Schema v3 has no other index on the table; `INDEXED BY` keeps it so (an index on the
/// name would scan every remaining raw row for each slice, which makes a long catch-up
/// quadratic) and makes the statement fail rather than scan if the time index were missing.
fn process_raw_to_minute_sql() -> String {
    format!(
        "WITH per_instant AS (
             SELECT ts, name, SUM(cpu) AS cpu, SUM(mem) AS mem, SUM(read_bps) AS r,
                    SUM(write_bps) AS w, COUNT(*) AS inst
             FROM process_samples INDEXED BY idx_proc_ts WHERE ts < ?1 GROUP BY ts, name
         )
         INSERT INTO process_minute {PROCESS_COLUMNS}
         SELECT CAST(ts / 60 AS INTEGER) * 60, name, COUNT(*), AVG(cpu), MAX(cpu), AVG(mem),
                MAX(mem), AVG(r), MAX(r), AVG(w), MAX(w), MAX(inst)
         FROM per_instant WHERE true GROUP BY 1, 2
         {PROCESS_MERGE}"
    )
}

/// Runs one roll-up of a source table into its destination, slice by slice.
///
/// `min_sql` finds the oldest row below the cutoff; `apply` aggregates and deletes every row
/// below the end of the slice, and returns the number of buckets written.
fn run_slices(
    conn: &mut Connection,
    min_sql: &str,
    cutoff: f64,
    slice_secs: f64,
    mut apply: impl FnMut(&Transaction, f64) -> Result<usize>,
) -> Result<usize> {
    let mut written = 0;
    loop {
        let oldest: Option<f64> = conn.query_row(min_sql, [cutoff], |r| r.get(0))?;
        let Some(oldest) = oldest else {
            return Ok(written);
        };
        let slice_end = (((oldest / slice_secs).floor() + 1.0) * slice_secs).min(cutoff);
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        written += apply(&tx, slice_end)?;
        tx.commit()?;
    }
}

/// Start of the bucket (a multiple of `unit` seconds) at or before `ts`.
fn floor_to(ts: f64, unit: f64) -> f64 {
    (ts / unit).floor() * unit
}

impl Store {
    /// Rolls the history up: raw samples older than `raw_hours` become minute rows, minute rows
    /// older than `minute_days` become hour rows (system and process durations apply
    /// independently). Idempotent; never invents a row for a period without samples.
    ///
    /// Deviation from the plan, which writes `rollup(&mut self, now)`: the durations live in
    /// the policy, so it is passed in.
    pub fn rollup(&mut self, now: f64, policy: &RetentionPolicy) -> Result<RollupStats> {
        let mut stats = RollupStats::default();
        let conn = &mut self.conn;

        let cut = |secs: f64, unit: f64| floor_to(now - secs, unit);
        let sys_raw_cut = cut(f64::from(policy.system.raw_hours) * 3_600.0, 60.0);
        let sys_min_cut = cut(f64::from(policy.system.minute_days) * 86_400.0, 3_600.0);
        let proc_raw_cut = cut(f64::from(policy.process.raw_hours) * 3_600.0, 60.0);
        let proc_min_cut = cut(f64::from(policy.process.minute_days) * 86_400.0, 3_600.0);

        stats.system_minute_rows = run_slices(
            conn,
            "SELECT MIN(ts) FROM system_samples WHERE ts < ?1",
            sys_raw_cut,
            RAW_SLICE_SECS,
            |tx, end| {
                let n = tx.execute(SYSTEM_RAW_TO_MINUTE, [end])?;
                tx.execute("DELETE FROM system_samples WHERE ts < ?1", [end])?;
                Ok(n)
            },
        )?;
        stats.system_hour_rows = run_slices(
            conn,
            "SELECT MIN(ts) FROM system_minute WHERE ts < ?1",
            sys_min_cut,
            MINUTE_SLICE_SECS,
            |tx, end| {
                let n = tx.execute(SYSTEM_MINUTE_TO_HOUR, [end])?;
                tx.execute("DELETE FROM system_minute WHERE ts < ?1", [end])?;
                Ok(n)
            },
        )?;

        let process_raw_to_minute = process_raw_to_minute_sql();
        let process_minute_to_hour = format!(
            "INSERT INTO process_hour {PROCESS_COLUMNS}
             SELECT CAST(ts / 3600 AS INTEGER) * 3600, name, SUM(n), SUM(avg_cpu * n) / SUM(n),
                    MAX(max_cpu), SUM(avg_mem * n) / SUM(n), MAX(max_mem),
                    SUM(avg_read_bps * n) / SUM(n), MAX(max_read_bps),
                    SUM(avg_write_bps * n) / SUM(n), MAX(max_write_bps), MAX(instances)
             FROM process_minute WHERE ts < ?1 GROUP BY 1, 2
             {PROCESS_MERGE}"
        );
        stats.process_minute_rows = run_slices(
            conn,
            "SELECT MIN(ts) FROM process_samples WHERE ts < ?1",
            proc_raw_cut,
            RAW_SLICE_SECS,
            |tx, end| {
                let n = tx.execute(&process_raw_to_minute, [end])?;
                tx.execute("DELETE FROM process_samples WHERE ts < ?1", [end])?;
                Ok(n)
            },
        )?;
        stats.process_hour_rows = run_slices(
            conn,
            "SELECT MIN(ts) FROM process_minute WHERE ts < ?1",
            proc_min_cut,
            MINUTE_SLICE_SECS,
            |tx, end| {
                let n = tx.execute(&process_minute_to_hour, [end])?;
                tx.execute("DELETE FROM process_minute WHERE ts < ?1", [end])?;
                Ok(n)
            },
        )?;
        Ok(stats)
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;
    use crate::history::schema;

    fn plan(conn: &Connection, sql: &str) -> String {
        let mut stmt = conn
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .expect("plan");
        stmt.query_map([0.0], |r| r.get::<_, String>(3))
            .expect("rows")
            .map(|r| r.expect("detail"))
            .collect::<Vec<_>>()
            .join(" | ")
    }

    /// Every statement that reads or deletes raw process rows by time must be driven by the
    /// time index, never by an index on the name (a full scan of the remaining table per slice).
    #[test]
    fn process_raw_statements_use_the_time_index() {
        let conn = Connection::open_in_memory().expect("memory db");
        schema::create_tables(&conn).expect("schema");
        for sql in [
            process_raw_to_minute_sql(),
            "SELECT MIN(ts) FROM process_samples WHERE ts < ?1".to_owned(),
            "DELETE FROM process_samples WHERE ts < ?1".to_owned(),
        ] {
            let detail = plan(&conn, &sql);
            assert!(
                detail.contains("USING INDEX idx_proc_ts")
                    || detail.contains("USING COVERING INDEX idx_proc_ts"),
                "statement must use idx_proc_ts, plan was: {detail}"
            );
            assert!(
                !detail.contains("idx_proc_name"),
                "statement must not scan idx_proc_name, plan was: {detail}"
            );
        }
    }
}
