//! Owned by T30.
//!
//! Per-application activity history (timeline): which applications ran around an instant, which
//! one weighed most over a period, and the disk activity curve of the timeline.
//!
//! Like [`Store::top_consumers`], every query reads the raw samples and the minute and hour
//! roll-ups that overlap the period, each weighted by the number of samples it stands for.

use anyhow::Result;
use rusqlite::params;

use super::store::Store;

/// Width of a minute / hour roll-up bucket (s), to find the buckets that overlap a period.
const MINUTE_SECS: f64 = 60.0;
const HOUR_SECS: f64 = 3600.0;

/// What one program (all its instances added up) used over a period.
#[derive(Debug, Clone, PartialEq)]
pub struct AppUsage {
    /// Process name of the program.
    pub name: String,
    /// Mean CPU (% of one core) over the sampling instants of the period.
    pub avg_cpu: f64,
    pub max_cpu: f64,
    /// Mean resident memory (bytes).
    pub avg_mem: f64,
    /// Number of sampling instants the figures are computed from.
    pub samples: i64,
}

impl Store {
    /// Programs sampled in the `window_s` seconds centred on `ts`, biggest CPU consumer first.
    pub fn apps_at(&self, ts: f64, window_s: f64) -> Result<Vec<AppUsage>> {
        let half = window_s.max(0.0) / 2.0;
        self.apps_between(ts - half, ts + half)
    }

    /// The program that used the most CPU over `range` (either order), if any was sampled.
    pub fn top_app_in(&self, range: (f64, f64)) -> Result<Option<AppUsage>> {
        let (from, to) = (range.0.min(range.1), range.0.max(range.1));
        Ok(self.apps_between(from, to)?.into_iter().next())
    }

    /// Disk activity (read + write rate, bytes per second) of the programs the collector
    /// records, downsampled to `buckets` points: `(ts, bytes per second)`. A program outside the
    /// recorded top consumers is not counted, so this is a lower bound of the whole disk.
    pub fn io_curve(&self, since: f64, until: f64, buckets: usize) -> Result<Vec<(f64, f64)>> {
        let width = ((until - since) / buckets.max(1) as f64).max(1.0);
        let mut stmt = self.conn.prepare(
            "WITH u(ts, bps, w) AS (
                 SELECT ts, SUM(read_bps + write_bps), 1 FROM process_samples
                 WHERE ts >= ?1 AND ts <= ?3 GROUP BY ts
                 UNION ALL
                 SELECT ts, SUM(avg_read_bps + avg_write_bps), MAX(n) FROM process_minute
                 WHERE ts >= ?1 AND ts <= ?3 GROUP BY ts
                 UNION ALL
                 SELECT ts, SUM(avg_read_bps + avg_write_bps), MAX(n) FROM process_hour
                 WHERE ts >= ?1 AND ts <= ?3 GROUP BY ts
             )
             SELECT CAST((ts - ?1) / ?2 AS INTEGER) AS b, SUM(ts * w) / SUM(w), SUM(bps * w) / SUM(w)
             FROM u GROUP BY b ORDER BY b",
        )?;
        let rows = stmt.query_map(params![since, width, until], |r| Ok((r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Programs sampled in `[from, to]`, ordered by mean CPU (then by name, so that the order is
    /// stable).
    fn apps_between(&self, from: f64, to: f64) -> Result<Vec<AppUsage>> {
        let mut stmt = self.conn.prepare(
            "WITH raw AS (
                 SELECT ts, name, SUM(cpu) AS cpu, SUM(mem) AS mem FROM process_samples
                 WHERE ts >= ?1 AND ts <= ?2 GROUP BY ts, name
             ), u(name, avg_cpu, max_cpu, avg_mem, w) AS (
                 SELECT name, cpu, cpu, mem, 1 FROM raw
                 UNION ALL
                 SELECT name, avg_cpu, max_cpu, avg_mem, n FROM process_minute
                 WHERE ts + ?3 > ?1 AND ts <= ?2
                 UNION ALL
                 SELECT name, avg_cpu, max_cpu, avg_mem, n FROM process_hour
                 WHERE ts + ?4 > ?1 AND ts <= ?2
             )
             SELECT name, SUM(avg_cpu * w) / SUM(w) AS cpu, MAX(max_cpu),
                    SUM(avg_mem * w) / SUM(w), SUM(w)
             FROM u GROUP BY name ORDER BY cpu DESC, name",
        )?;
        let rows = stmt.query_map(params![from, to, MINUTE_SECS, HOUR_SECS], |r| {
            Ok(AppUsage {
                name: r.get(0)?,
                avg_cpu: r.get(1)?,
                max_cpu: r.get(2)?,
                avg_mem: r.get(3)?,
                samples: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}
