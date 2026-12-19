//! SQLite schema and migrations of the history database.
//!
//! * **v1**: the four raw tables written by the prototype. It never set `PRAGMA user_version`,
//!   so a database that has tables and `user_version == 0` is a v1 database.
//! * **v2**: adds the minute and hour roll-up tiers of the system and process measures and the
//!   `meta` key/value table, and masks the command lines the prototype wrote in clear text.
//! * **v3**: drops the `(name, ts)` index of `process_samples` (W7). Every write of the raw
//!   process samples and every roll-up rewrote a leaf page of it per program, at random places:
//!   most of the pages a write touched. Every query of the raw process tier is bounded by time,
//!   and that tier holds a few hours: the time index serves them all, the per-program curve
//!   included (it filters the name over the period).
//! * **v4**: adds `process_events.parent`, the name of the parent program at the start and at
//!   the stop of a process (lot 3: it groups the alerts of one incident). One `ALTER TABLE ...
//!   ADD COLUMN`, so no row is rewritten; the rows already there get an empty parent.
//!
//! The raw tables keep their v1 columns and the new one has a default, so a v4 database stays
//! readable and writable by queries that name their columns, the prototype's included (only
//! slower for a per-program read).

use anyhow::Result;
use rusqlite::{Connection, TransactionBehavior, params};

use crate::redact::redact_for_storage;

/// Version written to `PRAGMA user_version` once the migration is done.
pub const SCHEMA_VERSION: i64 = 4;

/// Rows rewritten per statement batch when masking existing command lines.
const REDACT_BATCH: usize = 5_000;

/// Raw tables: what the prototype created, plus `process_events.parent` (v4).
const RAW_TABLES: &str = r#"
CREATE TABLE IF NOT EXISTS system_samples (
    ts        REAL NOT NULL,
    cpu       REAL NOT NULL,
    mem_used  INTEGER NOT NULL,
    mem_total INTEGER NOT NULL,
    swap_used INTEGER NOT NULL,
    load1     REAL NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_system_ts ON system_samples(ts);

CREATE TABLE IF NOT EXISTS process_samples (
    ts        REAL NOT NULL,
    pid       INTEGER NOT NULL,
    name      TEXT NOT NULL,
    cpu       REAL NOT NULL,
    mem       INTEGER NOT NULL,
    read_bps  REAL NOT NULL,
    write_bps REAL NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_proc_ts ON process_samples(ts);

CREATE TABLE IF NOT EXISTS process_events (
    ts       REAL NOT NULL,
    pid      INTEGER NOT NULL,
    name     TEXT NOT NULL,
    kind     TEXT NOT NULL,
    lifetime REAL NOT NULL,
    cmd      TEXT NOT NULL,
    parent   TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_events_ts ON process_events(ts);

CREATE TABLE IF NOT EXISTS anomalies (
    ts       REAL NOT NULL,
    pid      INTEGER NOT NULL,
    name     TEXT NOT NULL,
    kind     TEXT NOT NULL,
    severity TEXT NOT NULL,
    message  TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_anomalies_ts ON anomalies(ts);
"#;

/// Roll-up tiers. `ts` is the start of the bucket (epoch seconds, a multiple of 60 or 3600),
/// `n` the number of raw samples (system) or sampling instants (process) it summarises; the
/// averages are weighted by `n` when tiers are merged. For processes the figures are those of
/// the whole program: the instances sampled at the same instant are summed first.
const ROLLUP_TABLES: &str = r#"
CREATE TABLE IF NOT EXISTS system_minute (
    ts            INTEGER PRIMARY KEY,
    n             INTEGER NOT NULL,
    avg_cpu       REAL NOT NULL,
    max_cpu       REAL NOT NULL,
    avg_mem_used  REAL NOT NULL,
    max_mem_used  INTEGER NOT NULL,
    mem_total     INTEGER NOT NULL,
    avg_swap_used REAL NOT NULL,
    max_swap_used INTEGER NOT NULL,
    avg_load1     REAL NOT NULL,
    max_load1     REAL NOT NULL
);
CREATE TABLE IF NOT EXISTS system_hour (
    ts            INTEGER PRIMARY KEY,
    n             INTEGER NOT NULL,
    avg_cpu       REAL NOT NULL,
    max_cpu       REAL NOT NULL,
    avg_mem_used  REAL NOT NULL,
    max_mem_used  INTEGER NOT NULL,
    mem_total     INTEGER NOT NULL,
    avg_swap_used REAL NOT NULL,
    max_swap_used INTEGER NOT NULL,
    avg_load1     REAL NOT NULL,
    max_load1     REAL NOT NULL
);
CREATE TABLE IF NOT EXISTS process_minute (
    ts            INTEGER NOT NULL,
    name          TEXT NOT NULL,
    n             INTEGER NOT NULL,
    avg_cpu       REAL NOT NULL,
    max_cpu       REAL NOT NULL,
    avg_mem       REAL NOT NULL,
    max_mem       INTEGER NOT NULL,
    avg_read_bps  REAL NOT NULL,
    max_read_bps  REAL NOT NULL,
    avg_write_bps REAL NOT NULL,
    max_write_bps REAL NOT NULL,
    instances     INTEGER NOT NULL,
    PRIMARY KEY (ts, name)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS process_hour (
    ts            INTEGER NOT NULL,
    name          TEXT NOT NULL,
    n             INTEGER NOT NULL,
    avg_cpu       REAL NOT NULL,
    max_cpu       REAL NOT NULL,
    avg_mem       REAL NOT NULL,
    max_mem       INTEGER NOT NULL,
    avg_read_bps  REAL NOT NULL,
    max_read_bps  REAL NOT NULL,
    avg_write_bps REAL NOT NULL,
    max_write_bps REAL NOT NULL,
    instances     INTEGER NOT NULL,
    PRIMARY KEY (ts, name)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) WITHOUT ROWID;
"#;

/// Creates every table of the current schema (idempotent). Used by the migration and by the
/// in-memory test database.
pub fn create_tables(conn: &Connection) -> Result<()> {
    conn.execute_batch(RAW_TABLES)?;
    conn.execute_batch(ROLLUP_TABLES)?;
    Ok(())
}

/// `PRAGMA user_version` of the database.
pub fn user_version(conn: &Connection) -> Result<i64> {
    Ok(conn.pragma_query_value(None, "user_version", |r| r.get(0))?)
}

/// `PRAGMA auto_vacuum` of the database (0 none, 1 full, 2 incremental).
pub fn auto_vacuum_mode(conn: &Connection) -> Result<i64> {
    Ok(conn.pragma_query_value(None, "auto_vacuum", |r| r.get(0))?)
}

/// True when the database already contains at least one table (a prototype database, or one
/// that was migrated).
pub fn has_tables(conn: &Connection) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table')",
        [],
        |r| r.get(0),
    )?)
}

/// True when `table` has a column called `column`.
fn has_column(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
        params![table, column],
        |r| r.get(0),
    )?)
}

/// Brings the database to [`SCHEMA_VERSION`]; returns whether this call performed the migration.
///
/// Runs inside `BEGIN IMMEDIATE` and re-reads `user_version` once the write lock is held, so
/// that two processes opening the same old database migrate it once: the second one waits on
/// the lock (see the busy timeout of the connection), then finds the current version and does
/// nothing. Everything is atomic: a failure leaves the database as it was. No row is copied:
/// v2 to v3 only drops an index, v3 to v4 only adds a column.
pub fn migrate(conn: &mut Connection) -> Result<bool> {
    if user_version(conn)? >= SCHEMA_VERSION {
        return Ok(false);
    }
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let from = user_version(&tx)?;
    if from >= SCHEMA_VERSION {
        return Ok(false);
    }
    let existed = has_tables(&tx)?;
    create_tables(&tx)?;
    let masked = if from < 2 {
        redact_existing_command_lines(&tx)?
    } else {
        0
    };
    tx.execute_batch("DROP INDEX IF EXISTS idx_proc_name;")?;
    // `create_tables` already made the column of a new database; an older table lacks it.
    if !has_column(&tx, "process_events", "parent")? {
        tx.execute_batch("ALTER TABLE process_events ADD COLUMN parent TEXT NOT NULL DEFAULT '';")?;
    }
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    tx.commit()?;
    if masked > 0 {
        log::info!("schema v2: masked secrets in {masked} stored command lines");
    }
    if existed {
        log::info!("history schema migrated to v{SCHEMA_VERSION}");
    }
    Ok(true)
}

/// Masks the command lines written in clear text by the prototype, by batches of
/// [`REDACT_BATCH`] rows. Returns the number of rows rewritten.
fn redact_existing_command_lines(conn: &Connection) -> Result<usize> {
    let mut rewritten = 0;
    let mut last_rowid = i64::MIN;
    loop {
        let batch: Vec<(i64, String)> = {
            let mut stmt = conn.prepare_cached(
                "SELECT rowid, cmd FROM process_events WHERE rowid > ?1 AND cmd <> '' ORDER BY rowid LIMIT ?2",
            )?;
            stmt.query_map(params![last_rowid, REDACT_BATCH as i64], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<Result<_, _>>()?
        };
        let Some(&(last, _)) = batch.last() else {
            return Ok(rewritten);
        };
        let mut update =
            conn.prepare_cached("UPDATE process_events SET cmd = ?1 WHERE rowid = ?2")?;
        for (rowid, cmd) in &batch {
            let masked = redact_for_storage(cmd);
            if masked != *cmd {
                update.execute(params![masked, rowid])?;
                rewritten += 1;
            }
        }
        last_rowid = last;
    }
}
