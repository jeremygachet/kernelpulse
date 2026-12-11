//! Persistent history storage (SQLite, WAL mode).
//!
//! The collector is the only writer; the interface opens the database read-only
//! ([`Store::open_read_only`]) and goes through a `MaintenanceRunner` for any purge.
//! Two documented exceptions: the migration at opening writes briefly, and `DirectMaintenance`
//! writes when no collector runs.

use std::path::{Path, PathBuf};

use anyhow::Result;
use rusqlite::{Connection, OpenFlags, params};

use crate::analyzer::Anomaly;
use crate::ipc::MaintenanceReport;
use crate::model::{ProcEvent, Snapshot};
use crate::retention::RetentionPolicy;

const SCHEMA: &str = r#"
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
CREATE INDEX IF NOT EXISTS idx_proc_name ON process_samples(name, ts);

CREATE TABLE IF NOT EXISTS process_events (
    ts       REAL NOT NULL,
    pid      INTEGER NOT NULL,
    name     TEXT NOT NULL,
    kind     TEXT NOT NULL,
    lifetime REAL NOT NULL,
    cmd      TEXT NOT NULL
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

pub struct Store {
    conn: Connection,
}

/// Aggregated consumption of a program over a period.
#[derive(Debug, Clone)]
pub struct TopConsumer {
    pub name: String,
    pub avg_cpu: f64,
    pub max_cpu: f64,
    pub avg_mem: f64,
    pub max_mem: i64,
    pub samples: i64,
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

pub fn default_db_path() -> PathBuf {
    crate::config::data_dir().join("history.sqlite3")
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self { conn })
    }

    /// Opens an existing database without write access. Fails if the file does not exist.
    pub fn open_read_only(path: &Path) -> Result<Self> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(Self { conn })
    }

    /// In-memory database, for tests (also exposed to other crates by the `test-util` feature).
    #[cfg(any(test, feature = "test-util"))]
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self { conn })
    }

    /// Records a sample: the system + the `top_n` most resource-hungry processes
    /// (union of the top CPU and the top memory).
    pub fn record_snapshot(&mut self, snap: &Snapshot, top_n: usize) -> Result<()> {
        let s = &snap.system;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO system_samples (ts, cpu, mem_used, mem_total, swap_used, load1) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![s.ts, s.cpu_total, s.mem_used as i64, s.mem_total as i64, s.swap_used as i64, s.load[0]],
        )?;

        let mut by_cpu: Vec<_> = snap.processes.iter().collect();
        by_cpu.sort_by(|a, b| b.cpu.total_cmp(&a.cpu));
        let mut by_mem: Vec<_> = snap.processes.iter().collect();
        by_mem.sort_by_key(|p| std::cmp::Reverse(p.mem));
        let mut selected = std::collections::HashSet::new();
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO process_samples (ts, pid, name, cpu, mem, read_bps, write_bps) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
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

    pub fn record_events(&mut self, events: &[ProcEvent]) -> Result<()> {
        if events.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO process_events (ts, pid, name, kind, lifetime, cmd) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for e in events {
                stmt.execute(params![
                    e.ts,
                    e.pid,
                    e.name,
                    e.kind.as_str(),
                    e.lifetime,
                    e.cmd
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
            let mut stmt = tx.prepare_cached(
                "INSERT INTO anomalies (ts, pid, name, kind, severity, message) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for a in anomalies {
                stmt.execute(params![
                    a.since,
                    a.pid,
                    a.name,
                    a.kind.label(),
                    a.severity.label(),
                    a.message
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Deletes data older than `retention_days`.
    pub fn purge(&mut self, now: f64, retention_days: u32) -> Result<usize> {
        let cutoff = now - retention_days as f64 * 86_400.0;
        let mut n = 0;
        for table in [
            "system_samples",
            "process_samples",
            "process_events",
            "anomalies",
        ] {
            n += self.conn.execute(
                &format!("DELETE FROM {table} WHERE ts < ?1"),
                params![cutoff],
            )?;
        }
        Ok(n)
    }

    /// Periodic maintenance of the database, called by the collector every 10 minutes.
    ///
    /// For now it applies the former purge: everything older than `events_days` goes. T05 plugs
    /// the roll-ups, the purge by tier and the size ceiling in here.
    pub fn maintenance(&mut self, now: f64, policy: &RetentionPolicy) -> Result<MaintenanceReport> {
        let purged = self.purge(now, policy.events_days)?;
        Ok(MaintenanceReport {
            purged_rows: purged as u64,
            size_bytes: self.size_bytes()?,
        })
    }

    /// Size of the database (pages in use, excluding the WAL file), in bytes.
    pub fn size_bytes(&self) -> Result<u64> {
        let bytes: i64 = self.conn.query_row(
            "SELECT page_count * page_size FROM pragma_page_count(), pragma_page_size()",
            [],
            |r| r.get(0),
        )?;
        Ok(bytes.max(0) as u64)
    }

    pub fn top_consumers(&self, since: f64, limit: usize) -> Result<Vec<TopConsumer>> {
        let mut stmt = self.conn.prepare(
            "SELECT name, AVG(cpu), MAX(cpu), AVG(mem), MAX(mem), COUNT(*), COUNT(DISTINCT pid)
             FROM process_samples WHERE ts >= ?1
             GROUP BY name ORDER BY SUM(cpu) DESC LIMIT ?2",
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

    /// System curve downsampled to `buckets` points: (ts, mean cpu, mean memory).
    pub fn system_curve(
        &self,
        since: f64,
        until: f64,
        buckets: usize,
    ) -> Result<Vec<(f64, f64, f64)>> {
        let width = ((until - since) / buckets.max(1) as f64).max(1.0);
        let mut stmt = self.conn.prepare(
            "SELECT CAST((ts - ?1) / ?2 AS INTEGER) AS b, AVG(ts), AVG(cpu), AVG(mem_used)
             FROM system_samples WHERE ts >= ?1 AND ts <= ?3 GROUP BY b ORDER BY b",
        )?;
        let rows = stmt.query_map(params![since, width, until], |r| {
            Ok((r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// CPU / memory curve of a program (by name) over the period.
    pub fn program_curve(
        &self,
        name: &str,
        since: f64,
        buckets: usize,
    ) -> Result<Vec<(f64, f64, f64)>> {
        let until = crate::model::now_ts();
        let width = ((until - since) / buckets.max(1) as f64).max(1.0);
        let mut stmt = self.conn.prepare(
            "SELECT CAST((ts - ?1) / ?2 AS INTEGER) AS b, AVG(ts), SUM(cpu) / COUNT(DISTINCT ts), SUM(mem) / COUNT(DISTINCT ts)
             FROM process_samples WHERE ts >= ?1 AND name = ?3 GROUP BY b ORDER BY b",
        )?;
        let rows = stmt.query_map(params![since, width, name], |r| {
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

#[cfg(test)]
mod tests {
    use super::*;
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
    fn records_and_aggregates_top_consumers() {
        let mut store = Store::open_in_memory().unwrap();
        for t in 0..10 {
            let snap = Snapshot {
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
}
