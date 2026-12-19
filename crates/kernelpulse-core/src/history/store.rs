//! Persistent history storage (SQLite, WAL mode).
//!
//! The collector is the only writer; the interface opens the database read-only
//! ([`Store::open_read_only`]) and goes through a `MaintenanceRunner` for any purge.
//! Two documented exceptions: the migration at opening writes briefly, and `DirectMaintenance`
//! writes when no collector runs.
//!
//! Secrets at rest: every command line written by this module goes through
//! [`redact_for_storage`](crate::redact::redact_for_storage) here, so no caller can forget it,
//! and the database file is restricted to its owner.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;
use rusqlite::{Connection, ErrorCode, OpenFlags, params, params_from_iter};

use super::buffer::PendingRow;
use super::schema;
use crate::analyzer::Anomaly;
use crate::ipc::{MAX_PENDING_ROWS, MaintenanceReport};
use crate::model::{ProcEvent, Snapshot};
use crate::platform::fs_perms::{is_writable_by_others, restrict_to_owner};
use crate::redact::redact_for_storage;
use crate::retention::RetentionPolicy;

pub use super::purge::DirectMaintenance;

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/// The WAL file is truncated back to this size after a checkpoint, so that it does not keep
/// the size of its biggest burst (bytes).
const JOURNAL_SIZE_LIMIT: i64 = 4 * 1024 * 1024;
/// `PRAGMA auto_vacuum` value of the incremental mode.
const AUTO_VACUUM_INCREMENTAL: i64 = 2;
const META_LAST_MAINTENANCE: &str = "last_maintenance_ts";
/// Free pages (4 MiB) the periodic maintenance keeps for the next inserts, or a tenth of the
/// file when that is more (see [`Store::periodic_maintenance`]).
const FREE_PAGES_KEPT: u32 = 1_024;

/// CPU / memory curve of a program: `?1` start of the period, `?2` bucket width, `?3` name.
const PROGRAM_CURVE_SQL: &str = "WITH u(ts, cpu, mem, w) AS (
         SELECT ts, SUM(cpu), SUM(mem), 1 FROM process_samples
         WHERE ts >= ?1 AND name = ?3 GROUP BY ts
         UNION ALL
         SELECT ts, avg_cpu, avg_mem, n FROM process_minute WHERE ts >= ?1 AND name = ?3
         UNION ALL
         SELECT ts, avg_cpu, avg_mem, n FROM process_hour WHERE ts >= ?1 AND name = ?3
     )
     SELECT CAST((ts - ?1) / ?2 AS INTEGER) AS b, SUM(ts * w) / SUM(w),
            SUM(cpu * w) / SUM(w), SUM(mem * w) / SUM(w)
     FROM u GROUP BY b ORDER BY b";

/// Reports the free disk space (bytes) where a path lives, `None` when unknown.
type FreeSpaceProbe<'a> = dyn Fn(&Path) -> Option<u64> + 'a;

pub struct Store {
    pub(super) conn: Connection,
    /// File of the database; `None` for an in-memory one.
    path: Option<PathBuf>,
    /// Test instrumentation (commit counter, checkpoint failure injection).
    #[cfg(feature = "test-util")]
    probe: persist::TestProbe,
}

/// Aggregated consumption of a program over a period.
#[derive(Debug, Clone)]
pub struct TopConsumer {
    pub name: String,
    /// Mean CPU of the program (all its instances added) over the sampling instants.
    pub avg_cpu: f64,
    pub max_cpu: f64,
    pub avg_mem: f64,
    pub max_mem: i64,
    /// Number of sampling instants.
    pub samples: i64,
    /// Distinct PIDs seen in the raw samples, or the largest number of simultaneous instances
    /// recorded by the roll-ups, whichever is greater.
    pub distinct_pids: i64,
}

#[derive(Debug, Clone)]
pub struct StoredEvent {
    pub ts: f64,
    pub pid: i64,
    pub name: String,
    pub kind: String,
    pub lifetime: f64,
}

#[derive(Debug, Clone)]
pub struct StoredAnomaly {
    pub ts: f64,
    pub pid: i64,
    pub name: String,
    pub kind: String,
    pub severity: String,
    pub message: String,
}

/// Past anomalies of one program and kind, counted (see [`Store::recent_anomalies_grouped`]).
#[derive(Debug, Clone, PartialEq)]
pub struct GroupedAnomaly {
    pub name: String,
    /// Catalog key of the kind, as stored.
    pub kind: String,
    /// Catalog key of the worst severity of the group, as stored.
    pub severity: String,
    /// Number of stored rows (episodes) in the group.
    pub count: u64,
    pub first_ts: f64,
    pub last_ts: f64,
}

pub fn default_db_path() -> PathBuf {
    crate::config::data_dir().join("history.sqlite3")
}

/// Free space on the volume that holds `path` (bytes), `None` if it cannot be determined.
fn default_free_space(path: &Path) -> Option<u64> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty());
    let dir = dir.unwrap_or_else(|| Path::new("."));
    let dir = dir.canonicalize().ok()?;
    #[cfg(windows)]
    let dir = PathBuf::from(dir.to_string_lossy().trim_start_matches(r"\\?\"));
    let disks = sysinfo::Disks::new_with_refreshed_list().ok()?;
    disks
        .iter()
        .filter(|d| dir.starts_with(d.mount_point()))
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .map(|d| d.available_space())
}

/// Creates the data folder (`0700` / owner-only ACL) and the database file (`0600` / owner-only
/// ACL, created empty before SQLite touches it so that it is never visible with looser
/// permissions), and tightens what already exists: the file, and the data folder of the
/// application itself (the prototype left it at `0775`).
///
/// A folder the user chose (`KERNELPULSE_DATA_DIR`, a test folder) is not ours to change: if
/// other users can write to it, that is only logged (the collector also reports it to the
/// Diagnostic tab).
fn prepare_location(path: &Path) -> Result<()> {
    prepare_location_in(path, &crate::config::data_dir())
}

/// [`prepare_location`] with the application's own data folder injected (tests).
fn prepare_location_in(path: &Path, own_dir: &Path) -> Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        let mut missing = Vec::new();
        let mut cur = Some(parent);
        while let Some(dir) = cur.filter(|d| !d.exists()) {
            missing.push(dir);
            cur = dir.parent();
        }
        std::fs::create_dir_all(parent)?;
        for dir in missing {
            restrict_logged(dir);
        }
        if same_dir(parent, own_dir) {
            restrict_logged(parent);
        } else if is_writable_by_others(parent) {
            log::warn!(
                "the data folder {} can be written to by other users: they could replace the \
                 history database",
                parent.display()
            );
        }
    }
    if !path.exists() {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        match options.open(path) {
            Ok(_) => {}
            // Another process created it in the meantime.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    restrict_logged(path);
    Ok(())
}

/// Whether two paths name the same folder (symbolic links and `..` resolved when they exist).
fn same_dir(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Restricts a path to its owner. A file system that cannot hold permissions (FAT, some network
/// shares) must not make the history unusable: the failure is logged.
fn restrict_logged(path: &Path) {
    if let Err(e) = restrict_to_owner(path) {
        log::warn!("cannot restrict {} to its owner: {e:#}", path.display());
    }
}

/// Path of a file SQLite keeps next to the database (`-wal`, `-shm`).
pub(super) fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// Runs `op`, retrying while another process holds a lock SQLite does not wait for (changing
/// the journal mode, for one, can fail with `SQLITE_BUSY` without consulting the busy handler).
fn retry_busy<T>(mut op: impl FnMut() -> rusqlite::Result<T>) -> rusqlite::Result<T> {
    let mut attempts = 0;
    loop {
        match op() {
            Err(rusqlite::Error::SqliteFailure(e, _))
                if matches!(e.code, ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
                    && attempts < 100 =>
            {
                attempts += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            other => return other,
        }
    }
}

/// One-off conversion of an existing database to `auto_vacuum = INCREMENTAL`: a full `VACUUM`,
/// blocking, outside any transaction, which writes a copy of the database (plus the WAL) next to
/// it. Done only if the free space is at least twice the size on disk; otherwise postponed to
/// the next opening, with a warning. Never fails the opening.
fn convert_to_incremental_vacuum(
    conn: &Connection,
    path: &Path,
    free_space: &dyn Fn(&Path) -> Option<u64>,
) {
    match schema::auto_vacuum_mode(conn) {
        Ok(AUTO_VACUUM_INCREMENTAL) | Err(_) => return,
        Ok(_) => {}
    }
    let on_disk = |p: &Path| std::fs::metadata(p).map_or(0, |m| m.len());
    let needed = (on_disk(path) + on_disk(&sidecar(path, "-wal"))).saturating_mul(2);
    match free_space(path) {
        Some(free) if free >= needed => {
            let result = conn
                .pragma_update(None, "auto_vacuum", AUTO_VACUUM_INCREMENTAL)
                .and_then(|()| conn.execute_batch("VACUUM;"));
            match result {
                Ok(()) => log::info!("history database converted to incremental auto-vacuum"),
                Err(e) => log::warn!("incremental auto-vacuum conversion failed, postponed: {e}"),
            }
        }
        Some(free) => log::warn!(
            "incremental auto-vacuum conversion postponed: {free} bytes free, {needed} needed"
        ),
        None => {
            log::warn!("incremental auto-vacuum conversion postponed: free disk space unknown")
        }
    }
}

impl Store {
    /// Opens (creating and migrating if needed) the history database for writing.
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with_free_space(path, &default_free_space)
    }

    /// Same as [`Store::open`], with the free-space probe injected (tests).
    ///
    /// An older database (the prototype's v1, `user_version` 0, or a v2) is migrated to the
    /// current schema in one transaction. A v1 one is then converted to
    /// `auto_vacuum = INCREMENTAL`, which needs a one-off `VACUUM` of the whole file: it is
    /// blocking and may need up to twice the size of the database in free disk space, so it runs
    /// only if `free_space(path)` reports at least that much. Otherwise it is postponed (and
    /// logged) to a later opening.
    pub fn open_with_free_space(
        path: &Path,
        free_space: &dyn Fn(&Path) -> Option<u64>,
    ) -> Result<Self> {
        Self::open_impl(path, Some(free_space))
    }

    /// `free_space` is `None` for an opening that must not run the blocking `VACUUM`
    /// (the conversion is then left to the next regular opening).
    fn open_impl(path: &Path, free_space: Option<&FreeSpaceProbe<'_>>) -> Result<Self> {
        prepare_location(path)?;
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        if !schema::has_tables(&conn)? {
            // A new database is created incremental from the start (before WAL and tables).
            retry_busy(|| conn.pragma_update(None, "auto_vacuum", AUTO_VACUUM_INCREMENTAL))?;
        }
        retry_busy(|| conn.pragma_update(None, "journal_mode", "WAL"))?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "journal_size_limit", JOURNAL_SIZE_LIMIT)?;
        schema::migrate(&mut conn)?;
        for suffix in ["-wal", "-shm"] {
            let side = sidecar(path, suffix);
            if side.exists() {
                restrict_logged(&side);
            }
        }
        if let Some(free_space) = free_space {
            convert_to_incremental_vacuum(&conn, path, free_space);
        }
        Ok(Self::new(conn, Some(path.to_path_buf())))
    }

    /// Opens an existing database without write access. Fails if the file does not exist.
    ///
    /// A database older than the current schema is migrated first, through a short write
    /// opening (v2 to v3 drops one index: no row is copied). That
    /// opening never runs the one-off `VACUUM` of the incremental auto-vacuum conversion (a
    /// blocking pass over the whole file, unacceptable on the interface thread): the collector's
    /// own opening does it.
    pub fn open_read_only(path: &Path) -> Result<Self> {
        let open = || Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY);
        let probe = open()?;
        probe.busy_timeout(BUSY_TIMEOUT)?;
        let outdated = schema::user_version(&probe)? < schema::SCHEMA_VERSION;
        drop(probe);
        if outdated {
            drop(Self::open_impl(path, None)?);
        }
        let conn = open()?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        Ok(Self::new(conn, Some(path.to_path_buf())))
    }

    fn new(conn: Connection, path: Option<PathBuf>) -> Self {
        #[cfg(feature = "test-util")]
        let mut conn = conn;
        #[cfg(feature = "test-util")]
        let probe = persist::TestProbe::install(&mut conn);
        Self {
            conn,
            path,
            #[cfg(feature = "test-util")]
            probe,
        }
    }

    /// In-memory database, for tests (also exposed to other crates by the `test-util` feature).
    #[cfg(any(test, feature = "test-util"))]
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        schema::create_tables(&conn)?;
        conn.pragma_update(None, "user_version", schema::SCHEMA_VERSION)?;
        Ok(Self::new(conn, None))
    }

    /// Records a sample: the system + the `top_n` most resource-hungry processes
    /// (union of the top CPU and the top memory).
    pub fn record_snapshot(&mut self, snap: &Snapshot, top_n: usize) -> Result<()> {
        let s = &snap.system;
        let tx = self.conn.transaction()?;
        tx.execute(
            persist::INSERT_SYSTEM,
            params![
                s.ts,
                s.cpu_total,
                s.mem_used as i64,
                s.mem_total as i64,
                s.swap_used as i64,
                s.load[0]
            ],
        )?;

        let mut by_cpu: Vec<_> = snap.processes.iter().collect();
        by_cpu.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
        let mut by_mem: Vec<_> = snap.processes.iter().collect();
        by_mem.sort_by_key(|p| std::cmp::Reverse(p.mem));
        let mut selected = std::collections::HashSet::new();
        {
            let mut stmt = tx.prepare_cached(persist::INSERT_PROCESS)?;
            for p in by_cpu.iter().take(top_n).chain(by_mem.iter().take(top_n)) {
                if !selected.insert(p.pid) {
                    continue;
                }
                stmt.execute(params![
                    s.ts,
                    p.pid,
                    p.name,
                    p.cpu,
                    p.mem as i64,
                    p.read_bps,
                    p.write_bps
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Records process events. Command lines are masked and capped here (R4).
    pub fn record_events(&mut self, events: &[ProcEvent]) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(persist::INSERT_EVENT)?;
            for e in events {
                stmt.execute(params![
                    e.ts,
                    e.pid,
                    e.name,
                    e.kind.as_str(),
                    e.lifetime,
                    redact_for_storage(&e.cmd)
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn record_anomalies(&mut self, anomalies: &[Anomaly]) -> Result<()> {
        if anomalies.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(persist::INSERT_ANOMALY)?;
            for a in anomalies {
                stmt.execute(params![
                    a.since,
                    a.pid,
                    a.name,
                    a.kind.label_key(),
                    a.severity.label_key(),
                    a.message
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Maintenance asked for ("Maintenance now", and `DirectMaintenance` when no collector
    /// runs): roll-ups, purge of what is expired, size ceiling, then a bounded recovery of the
    /// free pages. The time of the run is stored in `meta` (see [`Store::last_maintenance_ts`]).
    pub fn maintenance(&mut self, now: f64, policy: &RetentionPolicy) -> Result<MaintenanceReport> {
        let purged = self.expire(now, policy)?;
        self.reclaim_free_pages(super::purge::VACUUM_PAGES_PER_RUN)?;
        self.record_maintenance(now)?;
        Ok(MaintenanceReport {
            purged_rows: purged,
            size_bytes: self.size_bytes()?,
        })
    }

    /// The collector's hourly maintenance: the same steps, but it writes only what has to be.
    /// The free pages a purge leaves are kept for the next inserts (giving them back to the
    /// file system moves the pages at the end of the file into the holes, hundreds of pages
    /// every run); only a reserve over [`FREE_PAGES_KEPT`] pages or a tenth of the file, or a
    /// file over its size ceiling, is given back. A run that changed nothing does not record
    /// its time either: an idle run writes nothing.
    pub fn periodic_maintenance(
        &mut self,
        now: f64,
        policy: &RetentionPolicy,
    ) -> Result<MaintenanceReport> {
        let before = self.conn.total_changes();
        let purged = self.expire(now, policy)?;
        let (free, pages): (i64, i64) = self.conn.query_row(
            "SELECT freelist_count, page_count FROM pragma_freelist_count(), pragma_page_count()",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let kept = (pages / 10).max(i64::from(FREE_PAGES_KEPT));
        let over_ceiling = self.size_bytes()? > u64::from(policy.max_db_mb) * 1024 * 1024;
        let excess = if over_ceiling { free } else { free - kept };
        let reclaimed = excess > 0;
        if reclaimed {
            let max_pages = excess.min(i64::from(super::purge::VACUUM_PAGES_PER_RUN));
            self.reclaim_free_pages(max_pages as u32)?;
        }
        if reclaimed || self.conn.total_changes() != before {
            self.record_maintenance(now)?;
        }
        Ok(MaintenanceReport {
            purged_rows: purged,
            size_bytes: self.size_bytes()?,
        })
    }

    /// Roll-ups, purge and size ceiling; returns the number of rows deleted.
    fn expire(&mut self, now: f64, policy: &RetentionPolicy) -> Result<u64> {
        self.rollup(now, policy)?;
        let purged = self.purge(now, policy)?;
        let capped = self.enforce_size_cap(u64::from(policy.max_db_mb) * 1024 * 1024)?;
        Ok((purged + capped) as u64)
    }

    fn record_maintenance(&self, now: f64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![META_LAST_MAINTENANCE, now.to_string()],
        )?;
        Ok(())
    }

    /// Time (epoch seconds) of the last complete maintenance run, if any.
    pub fn last_maintenance_ts(&self) -> Result<Option<f64>> {
        let value: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                [META_LAST_MAINTENANCE],
                |r| r.get(0),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(other),
            })?;
        Ok(value.and_then(|v| v.parse().ok()))
    }

    /// Size of the database on disk: pages of the main file plus the WAL file, in bytes.
    pub fn size_bytes(&self) -> Result<u64> {
        let pages: i64 = self.conn.query_row(
            "SELECT page_count * page_size FROM pragma_page_count(), pragma_page_size()",
            [],
            |r| r.get(0),
        )?;
        let wal = self
            .path
            .as_deref()
            .and_then(|p| std::fs::metadata(sidecar(p, "-wal")).ok())
            .map_or(0, |m| m.len());
        Ok(pages.max(0) as u64 + wal)
    }

    /// Biggest consumers of the period, by program. Reads every tier that covers the period
    /// (raw samples, minute and hour roll-ups), each weighted by the number of samples it
    /// stands for.
    pub fn top_consumers(&self, since: f64, limit: usize) -> Result<Vec<TopConsumer>> {
        let mut stmt = self.conn.prepare(
            "WITH raw AS (
                 SELECT ts, name, SUM(cpu) AS cpu, SUM(mem) AS mem, COUNT(*) AS inst
                 FROM process_samples WHERE ts >= ?1 GROUP BY ts, name
             ), u(name, avg_cpu, max_cpu, avg_mem, max_mem, w, inst) AS (
                 SELECT name, cpu, cpu, mem, mem, 1, inst FROM raw
                 UNION ALL
                 SELECT name, avg_cpu, max_cpu, avg_mem, max_mem, n, instances
                 FROM process_minute WHERE ts >= ?1
                 UNION ALL
                 SELECT name, avg_cpu, max_cpu, avg_mem, max_mem, n, instances
                 FROM process_hour WHERE ts >= ?1
             ), pids AS (
                 SELECT name, COUNT(DISTINCT pid) AS n FROM process_samples WHERE ts >= ?1 GROUP BY name
             )
             SELECT u.name, SUM(avg_cpu * w) / SUM(w), MAX(max_cpu), SUM(avg_mem * w) / SUM(w),
                    MAX(max_mem), SUM(w), MAX(MAX(inst), COALESCE(pids.n, 0))
             FROM u LEFT JOIN pids ON pids.name = u.name
             GROUP BY u.name ORDER BY SUM(avg_cpu * w) DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![since, limit as i64], |r| {
            Ok(TopConsumer {
                name: r.get(0)?,
                avg_cpu: r.get(1)?,
                max_cpu: r.get(2)?,
                avg_mem: r.get(3)?,
                max_mem: r.get(4)?,
                samples: r.get(5)?,
                distinct_pids: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// System curve downsampled to `buckets` points: (ts, mean cpu, mean memory). Reads the raw
    /// samples and the minute and hour roll-ups that cover the period (the tiers never overlap),
    /// each weighted by the number of samples it stands for.
    pub fn system_curve(
        &self,
        since: f64,
        until: f64,
        buckets: usize,
    ) -> Result<Vec<(f64, f64, f64)>> {
        let width = ((until - since) / buckets.max(1) as f64).max(1.0);
        let mut stmt = self.conn.prepare(
            "WITH u(ts, cpu, mem, w) AS (
                 SELECT ts, cpu, mem_used, 1 FROM system_samples WHERE ts >= ?1 AND ts <= ?3
                 UNION ALL
                 SELECT ts, avg_cpu, avg_mem_used, n FROM system_minute WHERE ts >= ?1 AND ts <= ?3
                 UNION ALL
                 SELECT ts, avg_cpu, avg_mem_used, n FROM system_hour WHERE ts >= ?1 AND ts <= ?3
             )
             SELECT CAST((ts - ?1) / ?2 AS INTEGER) AS b, SUM(ts * w) / SUM(w),
                    SUM(cpu * w) / SUM(w), SUM(mem * w) / SUM(w)
             FROM u GROUP BY b ORDER BY b",
        )?;
        let rows = stmt.query_map(params![since, width, until], |r| {
            Ok((r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// CPU / memory curve of a program (by name) over the period, from every tier that covers it.
    pub fn program_curve(
        &self,
        name: &str,
        since: f64,
        buckets: usize,
    ) -> Result<Vec<(f64, f64, f64)>> {
        let until = crate::model::now_ts();
        let width = ((until - since) / buckets.max(1) as f64).max(1.0);
        let mut stmt = self.conn.prepare(PROGRAM_CURVE_SQL)?;
        let rows = stmt.query_map(params![since, width, name], |r| {
            Ok((r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// [`Store::system_curve`] extended with the rows still waiting in the collector's write
    /// buffer: they are one more source of the weighted mean (weight 1, like a raw sample),
    /// except those whose timestamp is already in `system_samples` (written between the moment
    /// they were received and this read), which are counted once, from the database. Rows that
    /// are not system rows are ignored. Reads only.
    pub fn system_curve_with_pending(
        &self,
        since: f64,
        until: f64,
        buckets: usize,
        pending: &[PendingRow],
    ) -> Result<Vec<(f64, f64, f64)>> {
        let points = newest(
            pending
                .iter()
                .filter_map(|row| match row {
                    PendingRow::System(s) => {
                        Some((s.ts, f64::from(s.cpu_total), s.mem_used as f64))
                    }
                    _ => None,
                })
                .collect(),
        );
        if points.is_empty() {
            return self.system_curve(since, until, buckets);
        }
        let width = ((until - since) / buckets.max(1) as f64).max(1.0);
        let sql = format!(
            "WITH p(ts, cpu, mem) AS ({}),
             u(ts, cpu, mem, w) AS (
                 SELECT ts, cpu, mem_used, 1 FROM system_samples WHERE ts >= ?1 AND ts <= ?3
                 UNION ALL
                 SELECT ts, avg_cpu, avg_mem_used, n FROM system_minute WHERE ts >= ?1 AND ts <= ?3
                 UNION ALL
                 SELECT ts, avg_cpu, avg_mem_used, n FROM system_hour WHERE ts >= ?1 AND ts <= ?3
                 UNION ALL
                 SELECT ts, cpu, mem, 1 FROM p WHERE ts >= ?1 AND ts <= ?3
                     AND NOT EXISTS (SELECT 1 FROM system_samples s WHERE s.ts = p.ts)
             )
             SELECT CAST((ts - ?1) / ?2 AS INTEGER) AS b, SUM(ts * w) / SUM(w),
                    SUM(cpu * w) / SUM(w), SUM(mem * w) / SUM(w)
             FROM u GROUP BY b ORDER BY b",
            values_clause(points.len(), 4)
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let values = [since, width, until]
            .into_iter()
            .chain(points.iter().flat_map(|&(t, c, m)| [t, c, m]));
        let rows = stmt.query_map(params_from_iter(values), |r| {
            Ok((r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// [`Store::program_curve`] extended with the per-process windows still waiting in the
    /// collector's write buffer (the instances of the program added, as in the database), except
    /// the windows whose timestamp is already in `process_samples`. Reads only.
    pub fn program_curve_with_pending(
        &self,
        name: &str,
        since: f64,
        buckets: usize,
        pending: &[PendingRow],
    ) -> Result<Vec<(f64, f64, f64)>> {
        let points = newest(
            pending
                .iter()
                .filter_map(|row| match row {
                    PendingRow::Processes { ts, rows } => {
                        let mine = rows.iter().filter(|r| r.name == name);
                        let (n, cpu, mem) = mine.fold((0, 0.0, 0.0), |(n, c, m), r| {
                            (n + 1, c + f64::from(r.cpu), m + r.mem as f64)
                        });
                        (n > 0).then_some((*ts, cpu, mem))
                    }
                    _ => None,
                })
                .collect(),
        );
        if points.is_empty() {
            return self.program_curve(name, since, buckets);
        }
        let until = crate::model::now_ts();
        let width = ((until - since) / buckets.max(1) as f64).max(1.0);
        let sql = format!(
            "WITH p(ts, cpu, mem) AS ({}),
             u(ts, cpu, mem, w) AS (
                 SELECT ts, SUM(cpu), SUM(mem), 1 FROM process_samples
                 WHERE ts >= ?1 AND name = ?3 GROUP BY ts
                 UNION ALL
                 SELECT ts, avg_cpu, avg_mem, n FROM process_minute WHERE ts >= ?1 AND name = ?3
                 UNION ALL
                 SELECT ts, avg_cpu, avg_mem, n FROM process_hour WHERE ts >= ?1 AND name = ?3
                 UNION ALL
                 SELECT ts, cpu, mem, 1 FROM p WHERE ts >= ?1
                     AND NOT EXISTS (SELECT 1 FROM process_samples s WHERE s.ts = p.ts)
             )
             SELECT CAST((ts - ?1) / ?2 AS INTEGER) AS b, SUM(ts * w) / SUM(w),
                    SUM(cpu * w) / SUM(w), SUM(mem * w) / SUM(w)
             FROM u GROUP BY b ORDER BY b",
            values_clause(points.len(), 4)
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let mut values: Vec<rusqlite::types::Value> =
            vec![since.into(), width.into(), name.to_string().into()];
        values.extend(
            points
                .iter()
                .flat_map(|&(t, c, m)| [t.into(), c.into(), m.into()]),
        );
        let rows = stmt.query_map(params_from_iter(values), |r| {
            Ok((r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn recent_events(&self, since: f64, limit: usize) -> Result<Vec<StoredEvent>> {
        let mut stmt = self.conn.prepare(
            "SELECT ts, pid, name, kind, lifetime FROM process_events WHERE ts >= ?1 ORDER BY ts DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![since, limit as i64], |r| {
            Ok(StoredEvent {
                ts: r.get(0)?,
                pid: r.get(1)?,
                name: r.get(2)?,
                kind: r.get(3)?,
                lifetime: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The newest starts and stops of one program since `since`, newest first.
    pub fn events_for(&self, name: &str, since: f64, limit: usize) -> Result<Vec<StoredEvent>> {
        let mut stmt = self.conn.prepare(
            "SELECT ts, pid, name, kind, lifetime FROM process_events WHERE name = ?1 AND ts >= ?2 ORDER BY ts DESC LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![name, since, limit as i64], |r| {
            Ok(StoredEvent {
                ts: r.get(0)?,
                pid: r.get(1)?,
                name: r.get(2)?,
                kind: r.get(3)?,
                lifetime: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn recent_anomalies(&self, since: f64, limit: usize) -> Result<Vec<StoredAnomaly>> {
        let mut stmt = self.conn.prepare(
            "SELECT ts, pid, name, kind, severity, message FROM anomalies WHERE ts >= ?1 ORDER BY ts DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![since, limit as i64], |r| {
            Ok(StoredAnomaly {
                ts: r.get(0)?,
                pid: r.get(1)?,
                name: r.get(2)?,
                kind: r.get(3)?,
                severity: r.get(4)?,
                message: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The anomalies of the period, one line per (name, kind), most recently detected first.
    /// The `anomalies` table keeps no executable path, so the grouping is by name: a limit
    /// the history accepts, unlike the live analyzer, whose episodes are keyed by path. The
    /// history is written by batches, so the newest rows can be late by the write delay.
    pub fn recent_anomalies_grouped(
        &self,
        since: f64,
        limit: usize,
    ) -> Result<Vec<GroupedAnomaly>> {
        let mut stmt = self.conn.prepare(
            "SELECT name, kind, COUNT(*), MIN(ts), MAX(ts), MAX(CASE severity \
                 WHEN 'problems.severity.critical' THEN 2 \
                 WHEN 'problems.severity.warning' THEN 1 ELSE 0 END) \
             FROM anomalies WHERE ts >= ?1 GROUP BY name, kind \
             ORDER BY MAX(ts) DESC, name, kind LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![since, limit as i64], |r| {
            let rank: i64 = r.get(5)?;
            Ok(GroupedAnomaly {
                name: r.get(0)?,
                kind: r.get(1)?,
                count: r.get::<_, i64>(2)? as u64,
                first_ts: r.get(3)?,
                last_ts: r.get(4)?,
                severity: match rank {
                    2 => "problems.severity.critical",
                    1 => "problems.severity.warning",
                    _ => "problems.severity.info",
                }
                .to_string(),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Past anomalies of a given program (useful for the AI analysis context).
    pub fn anomalies_for(&self, name: &str, limit: usize) -> Result<Vec<StoredAnomaly>> {
        let mut stmt = self.conn.prepare(
            "SELECT ts, pid, name, kind, severity, message FROM anomalies WHERE name = ?1 ORDER BY ts DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![name, limit as i64], |r| {
            Ok(StoredAnomaly {
                ts: r.get(0)?,
                pid: r.get(1)?,
                name: r.get(2)?,
                kind: r.get(3)?,
                severity: r.get(4)?,
                message: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Number of starts of a program since `since`.
    pub fn start_count(&self, name: &str, since: f64) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM process_events WHERE name = ?1 AND kind = 'start' AND ts >= ?2",
            params![name, since],
            |r| r.get(0),
        )?)
    }
}

/// The newest [`MAX_PENDING_ROWS`] points at most (the most a collector sends at once): the
/// number of bound parameters of a curve query stays far below SQLite's limit.
fn newest(mut points: Vec<(f64, f64, f64)>) -> Vec<(f64, f64, f64)> {
    let excess = points.len().saturating_sub(MAX_PENDING_ROWS);
    points.drain(..excess);
    points
}

/// `VALUES (?first, ?first+1, ?first+2), ...` for `n` rows of three values.
fn values_clause(n: usize, first: usize) -> String {
    let mut sql = String::from("VALUES ");
    for i in 0..n {
        let p = first + 3 * i;
        if i > 0 {
            sql.push_str(", ");
        }
        sql.push_str(&format!("(?{}, ?{}, ?{})", p, p + 1, p + 2));
    }
    sql
}

/// Separate write paths of the collector (added by T04).
pub mod persist;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyzer::AnomalyKind;
    use crate::model::{ProcInfo, ProcState, SystemStats};
    use crate::retention::Tiers;

    fn p(pid: u32, name: &str, cpu: f32, mem: u64) -> ProcInfo {
        ProcInfo {
            pid,
            ppid: None,
            name: name.into(),
            exe: None,
            cmd: vec![],
            user: None,
            state: ProcState::Running,
            cpu,
            mem,
            vmem: 0,
            threads: None,
            read_bps: 0.0,
            write_bps: 0.0,
            start_time: 0,
            run_time: 0,
            nice: None,
        }
    }

    #[test]
    fn events_for_one_program_are_the_newest_of_that_name() {
        let mut store = Store::open_in_memory().unwrap();
        let event = |ts: f64, name: &str| ProcEvent {
            ts,
            pid: 1,
            name: name.into(),
            kind: crate::model::ProcEventKind::Started,
            lifetime: 0.0,
            cmd: String::new(),
        };
        store
            .record_events(&[
                event(1.0, "a"),
                event(2.0, "a"),
                event(3.0, "b"),
                event(4.0, "a"),
                event(5.0, "a"),
            ])
            .unwrap();
        let found = store.events_for("a", 2.0, 2).unwrap();
        let ts: Vec<f64> = found.iter().map(|e| e.ts).collect();
        assert_eq!(ts, [5.0, 4.0]);
        assert_eq!(store.events_for("a", 2.0, 10).unwrap().len(), 3);
    }

    #[test]
    fn records_and_aggregates_top_consumers() {
        let mut store = Store::open_in_memory().unwrap();
        for t in 0..10 {
            let snap = Snapshot {
                extras: Default::default(),
                system: SystemStats {
                    ts: t as f64,
                    cpu_total: 50.0,
                    ..Default::default()
                },
                processes: vec![
                    p(1, "busy", 80.0, 100),
                    p(2, "idle", 0.0, 10),
                    p(3, "fat", 1.0, 1 << 30),
                ],
            };
            store.record_snapshot(&snap, 1).unwrap();
        }
        let top = store.top_consumers(0.0, 10).unwrap();
        assert_eq!(top[0].name, "busy");
        assert!((top[0].avg_cpu - 80.0).abs() < 1e-6);
        // "idle" is in neither the top CPU nor the top memory (top_n = 1).
        assert!(top.iter().all(|t| t.name != "idle"));
        assert!(top.iter().any(|t| t.name == "fat"));

        let curve = store.system_curve(0.0, 10.0, 5).unwrap();
        assert!(!curve.is_empty() && curve.len() <= 6);

        // Every tier of both families keeps one day at most: everything is past it.
        let one_day = Tiers {
            raw_hours: 1,
            minute_days: 1,
            hour_days: 1,
        };
        let policy = RetentionPolicy {
            system: one_day,
            process: one_day,
            ..RetentionPolicy::default()
        };
        assert_eq!(store.purge(100.0 * 86_400.0, &policy).unwrap(), 10 + 20);
    }

    #[test]
    fn maintenance_rolls_up_old_samples_and_reports_size() {
        let mut store = Store::open_in_memory().unwrap();
        let snap = Snapshot {
            extras: Default::default(),
            system: SystemStats {
                ts: 1.0,
                ..Default::default()
            },
            processes: vec![p(1, "busy", 80.0, 100)],
        };
        store.record_snapshot(&snap, 5).unwrap();
        let policy = RetentionPolicy::default();
        let now = 1.0 + (policy.events_days as f64 + 1.0) * 86_400.0;
        let report = store.maintenance(now, &policy).unwrap();
        // Rolled up (raw -> minute -> hour), not lost: the hour tier keeps a year.
        assert_eq!(report.purged_rows, 0);
        assert!(report.size_bytes > 0);
        assert_eq!(report.size_bytes, store.size_bytes().unwrap());
    }

    #[test]
    fn read_only_store_reads_but_does_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.sqlite3");
        {
            let mut store = Store::open(&path).unwrap();
            store
                .record_events(&[crate::model::ProcEvent {
                    ts: 5.0,
                    pid: 1,
                    name: "x".into(),
                    kind: crate::model::ProcEventKind::Started,
                    lifetime: 0.0,
                    cmd: String::new(),
                }])
                .unwrap();
        }
        let mut ro = Store::open_read_only(&path).unwrap();
        assert_eq!(ro.recent_events(0.0, 10).unwrap().len(), 1);
        assert!(ro.purge(1e12, &RetentionPolicy::default()).is_err());
        assert!(Store::open_read_only(&dir.path().join("missing.sqlite3")).is_err());
    }

    #[cfg(unix)]
    fn mode_of(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }

    #[cfg(unix)]
    fn make_dir_with_mode(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(path).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    /// T23-03: the prototype left its data folder at 0775; the folder of the application is
    /// tightened even though it already exists.
    #[cfg(unix)]
    #[test]
    fn existing_data_dir_is_tightened() {
        let root = tempfile::tempdir().unwrap();
        let own = root.path().join("data");
        make_dir_with_mode(&own, 0o775);
        prepare_location_in(&own.join("history.sqlite3"), &own).unwrap();
        assert_eq!(mode_of(&own), 0o700);
        assert_eq!(mode_of(&own.join("history.sqlite3")), 0o600);
    }

    /// T23-03: a folder the user chose (`KERNELPULSE_DATA_DIR`, a test folder) is not ours to
    /// change: it is only reported.
    #[cfg(unix)]
    #[test]
    fn existing_foreign_dir_is_left_alone() {
        let root = tempfile::tempdir().unwrap();
        let own = root.path().join("own");
        let foreign = root.path().join("foreign");
        make_dir_with_mode(&foreign, 0o775);
        prepare_location_in(&foreign.join("history.sqlite3"), &own).unwrap();
        assert_eq!(mode_of(&foreign), 0o775);
        assert_eq!(mode_of(&foreign.join("history.sqlite3")), 0o600);
    }

    fn stored_anomaly(
        name: &str,
        kind: AnomalyKind,
        severity: crate::analyzer::Severity,
        ts: f64,
    ) -> Anomaly {
        Anomaly {
            pid: 100,
            name: name.into(),
            kind,
            severity,
            message: "synthetic".into(),
            since: ts,
        }
    }

    /// Plan of `sql` with three parameters bound, one line per step.
    fn query_plan(store: &Store, sql: &str) -> Vec<String> {
        let mut stmt = store
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        stmt.query_map(params![0.0, 60.0, "firefox"], |r| r.get::<_, String>(3))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    /// W7: the per-program curve reads the raw samples of the period through the time index,
    /// the only index of `process_samples` (schema v3): never a full scan of the table.
    #[test]
    fn per_process_curve_query_uses_an_index() {
        let store = Store::open_in_memory().unwrap();
        let plan = query_plan(&store, PROGRAM_CURVE_SQL);
        let raw: Vec<&String> = plan
            .iter()
            .filter(|l| l.contains("process_samples"))
            .collect();
        assert!(!raw.is_empty(), "{plan:?}");
        for line in raw {
            assert!(
                line.starts_with("SEARCH process_samples USING INDEX idx_proc_ts (ts>?)"),
                "the raw tier must be searched by time, plan: {plan:?}"
            );
        }
    }

    /// N6: the grouped history has one line per (name, kind); the counts add up to the rows.
    #[test]
    fn grouped_query_matches_the_row_counts() {
        use crate::analyzer::Severity;
        let mut store = Store::open_in_memory().unwrap();
        store
            .record_anomalies(&[
                stored_anomaly("alpha", AnomalyKind::MemoryHog, Severity::Info, 1000.0),
                stored_anomaly("alpha", AnomalyKind::MemoryHog, Severity::Critical, 1300.0),
                stored_anomaly("alpha", AnomalyKind::MemoryHog, Severity::Warning, 1200.0),
                stored_anomaly("alpha", AnomalyKind::Zombie, Severity::Info, 1100.0),
                stored_anomaly("beta", AnomalyKind::MemoryHog, Severity::Warning, 1400.0),
                stored_anomaly("old", AnomalyKind::MemoryHog, Severity::Warning, 10.0),
            ])
            .unwrap();
        let rows = store.recent_anomalies(500.0, 100).unwrap();
        let groups = store.recent_anomalies_grouped(500.0, 100).unwrap();
        assert_eq!(groups.len(), 3, "{groups:?}");
        assert_eq!(
            groups.iter().map(|g| g.count as usize).sum::<usize>(),
            rows.len(),
            "every row of the period is in exactly one group"
        );
        // Most recent group first.
        assert_eq!(groups[0].name, "beta");
        let alpha = groups
            .iter()
            .find(|g| g.name == "alpha" && g.kind == AnomalyKind::MemoryHog.label_key())
            .unwrap();
        assert_eq!(alpha.count, 3);
        assert_eq!(alpha.first_ts, 1000.0);
        assert_eq!(alpha.last_ts, 1300.0);
        assert_eq!(
            alpha.severity,
            Severity::Critical.label_key(),
            "the worst one"
        );
        // The limit applies to groups, not to rows.
        let limited = store.recent_anomalies_grouped(500.0, 2).unwrap();
        assert_eq!(limited.len(), 2);
    }
}
