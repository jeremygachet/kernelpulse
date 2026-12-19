//! Reads of the minute and hour roll-ups of the programs, for the local analysis: the rows in
//! slices (a build of the usual ranges resumes where it stopped), and the daily memory maxima of
//! one program (its drift). The raw samples are never read here.

use anyhow::Result;
use rusqlite::params;

use super::store::Store;

/// Seconds in a day, to cut the daily maxima.
const DAY_SECS: i64 = 86_400;

/// Which roll-up a row comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// One row per program and minute.
    Minute,
    /// One row per program and hour (the minutes older than the minute tier keeps).
    Hour,
}

impl Tier {
    fn table(self) -> &'static str {
        match self {
            Tier::Minute => "process_minute",
            Tier::Hour => "process_hour",
        }
    }
}

/// One roll-up row of a program (all its instances added up).
#[derive(Debug, Clone, PartialEq)]
pub struct UsageRow {
    /// Start of the bucket (Unix seconds).
    pub ts: i64,
    pub name: String,
    /// Sampling instants the bucket summarises.
    pub n: u32,
    /// Mean processor use, % of one core.
    pub avg_cpu: f64,
    /// Mean and largest resident memory, bytes.
    pub avg_mem: f64,
    pub max_mem: u64,
    /// Most instances running at the same instant.
    pub instances: u32,
}

/// Largest resident memory of a program over one day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DailyMax {
    /// Days since the Unix epoch (UTC).
    pub day: i64,
    pub mem: u64,
}

impl Store {
    /// At most `limit` rows of `tier` after the row `(ts, name)` in the order of the table (time,
    /// then name), and whose bucket ends by `before_ts` at the latest. Reading by slices, from the
    /// last row of the previous one, never rereads a row and survives rows rolled up between two
    /// slices.
    pub fn usage_rows_after(
        &self,
        tier: Tier,
        after: (i64, &str),
        before_ts: i64,
        limit: usize,
    ) -> Result<Vec<UsageRow>> {
        let table = tier.table();
        let width = match tier {
            Tier::Minute => 60,
            Tier::Hour => 3600,
        };
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT ts, name, n, avg_cpu, avg_mem, max_mem, instances FROM {table}
             WHERE (ts, name) > (?1, ?2) AND ts + {width} <= ?3 ORDER BY ts, name LIMIT ?4"
        ))?;
        let rows = stmt.query_map(params![after.0, after.1, before_ts, limit as i64], |r| {
            Ok(UsageRow {
                ts: r.get(0)?,
                name: r.get(1)?,
                n: r.get::<_, i64>(2)?.clamp(0, i64::from(u32::MAX)) as u32,
                avg_cpu: r.get(3)?,
                avg_mem: r.get(4)?,
                max_mem: r.get::<_, i64>(5)?.max(0) as u64,
                instances: r.get::<_, i64>(6)?.clamp(0, i64::from(u32::MAX)) as u32,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The largest memory of the program `name` on each day since `since` (Unix seconds), oldest
    /// first, from the minute and hour roll-ups. A day with no row is absent.
    pub fn daily_memory_maxima(&self, name: &str, since: f64) -> Result<Vec<DailyMax>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT day, MAX(mem) FROM (
                 SELECT ts / {DAY_SECS} AS day, max_mem AS mem FROM process_minute
                 WHERE name = ?1 AND ts >= ?2
                 UNION ALL
                 SELECT ts / {DAY_SECS}, max_mem FROM process_hour
                 WHERE name = ?1 AND ts >= ?2
             ) GROUP BY day ORDER BY day"
        ))?;
        let rows = stmt.query_map(params![name, since], |r| {
            Ok(DailyMax {
                day: r.get(0)?,
                mem: r.get::<_, i64>(1)?.max(0) as u64,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}
