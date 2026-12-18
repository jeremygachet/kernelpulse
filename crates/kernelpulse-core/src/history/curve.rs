//! Curves of the history over any period, with a bounded number of points.
//!
//! A period is cut into equal slices and every slice gives at most one point: the mean of the
//! measures it holds, each weighted by the number of samples it stands for. The raw samples and
//! the minute and hour roll-ups are always read together: the roll-ups replace the rows they
//! summarise, so the tiers never overlap, and reading only the tier the retention settings
//! promise would lose rows rolled up under other settings.
//!
//! A point also says which instants it was measured over ([`CurvePoint::first`] and
//! [`CurvePoint::last`]), so that a hole in the recording can be told from a wide slice.

use std::collections::{BTreeMap, HashSet};

use anyhow::Result;
use rusqlite::{params_from_iter, types::Value};

use super::buffer::PendingRow;
use super::store::Store;

/// Two values measured at one instant: `(Unix seconds, values)`.
pub type Sample = (f64, [f64; 2]);

/// What a curve shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Measure<'a> {
    /// CPU (%) and memory used (bytes) of the machine.
    System,
    /// Read and write rates of the recorded programs, added up (bytes/s); the second value is
    /// always 0. A program outside the recorded top consumers is not counted, so this is a lower
    /// bound of the whole disk.
    Disk,
    /// CPU (% of one core) and memory (bytes) of a program, its instances added up.
    Program(&'a str),
}

/// One point of a curve: the weighted mean of the measures of one slice of the period.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurvePoint {
    /// Mean instant of the measures.
    pub ts: f64,
    /// First and last instants the measures cover (a roll-up covers its whole minute or hour).
    pub first: f64,
    pub last: f64,
    pub values: [f64; 2],
}

/// Weighted sums of one slice.
struct Slice {
    weight: f64,
    ts: f64,
    values: [f64; 2],
    first: f64,
    last: f64,
}

/// The slices of a period.
struct Slices {
    range: (f64, f64),
    width: f64,
    count: usize,
    filled: BTreeMap<usize, Slice>,
}

impl Slices {
    fn new(range: (f64, f64), count: usize) -> Self {
        let count = count.max(1);
        Self {
            range,
            width: ((range.1 - range.0) / count as f64).max(1.0),
            count,
            filled: BTreeMap::new(),
        }
    }

    fn add(&mut self, index: usize, slice: Slice) {
        match self.filled.get_mut(&index) {
            Some(s) => {
                s.weight += slice.weight;
                s.ts += slice.ts;
                for (sum, v) in s.values.iter_mut().zip(slice.values) {
                    *sum += v;
                }
                s.first = s.first.min(slice.first);
                s.last = s.last.max(slice.last);
            }
            None => {
                self.filled.insert(index, slice);
            }
        }
    }

    fn add_sample(&mut self, (ts, values): Sample) {
        if ts < self.range.0 || ts > self.range.1 {
            return;
        }
        let index = ((ts - self.range.0) / self.width) as usize;
        let slice = Slice {
            weight: 1.0,
            ts,
            values,
            first: ts,
            last: ts,
        };
        self.add(index.min(self.count - 1), slice);
    }

    /// Last instant covered so far.
    fn end(&self) -> Option<f64> {
        self.filled.values().next_back().map(|s| s.last)
    }

    fn into_points(self) -> Vec<CurvePoint> {
        let (from, to) = self.range;
        self.filled
            .into_values()
            .filter(|s| s.weight > 0.0)
            .map(|s| CurvePoint {
                // A roll-up that straddles an end of the period must not be drawn outside it.
                ts: (s.ts / s.weight).clamp(from, to),
                first: s.first.max(from),
                last: s.last.min(to),
                values: s.values.map(|v| v / s.weight),
            })
            .collect()
    }
}

/// The curve of measures already in memory: at most `points` points over `range`.
pub fn curve_of(samples: &[Sample], range: (f64, f64), points: usize) -> Vec<CurvePoint> {
    let mut slices = Slices::new(range, points);
    for &sample in samples {
        slices.add_sample(sample);
    }
    slices.into_points()
}

impl Measure<'_> {
    /// The rows of every tier over `?1..=?2`, as `(ts, first value, second value, weight, seconds
    /// covered)`. `?5` is the name of the program.
    fn rows_sql(self) -> &'static str {
        match self {
            Measure::System => {
                "SELECT ts, cpu, mem_used, 1, 0 FROM system_samples WHERE ts >= ?1 AND ts <= ?2
                 UNION ALL
                 SELECT ts, avg_cpu, avg_mem_used, n, 60 FROM system_minute
                 WHERE ts > ?1 - 60 AND ts <= ?2
                 UNION ALL
                 SELECT ts, avg_cpu, avg_mem_used, n, 3600 FROM system_hour
                 WHERE ts > ?1 - 3600 AND ts <= ?2"
            }
            Measure::Disk => {
                "SELECT ts, SUM(read_bps + write_bps), 0, 1, 0 FROM process_samples
                 WHERE ts >= ?1 AND ts <= ?2 GROUP BY ts
                 UNION ALL
                 SELECT ts, SUM(avg_read_bps + avg_write_bps), 0, MAX(n), 60 FROM process_minute
                 WHERE ts > ?1 - 60 AND ts <= ?2 GROUP BY ts
                 UNION ALL
                 SELECT ts, SUM(avg_read_bps + avg_write_bps), 0, MAX(n), 3600 FROM process_hour
                 WHERE ts > ?1 - 3600 AND ts <= ?2 GROUP BY ts"
            }
            Measure::Program(_) => {
                "SELECT ts, SUM(cpu), SUM(mem), 1, 0 FROM process_samples
                 WHERE ts >= ?1 AND ts <= ?2 AND name = ?5 GROUP BY ts
                 UNION ALL
                 SELECT ts, avg_cpu, avg_mem, n, 60 FROM process_minute
                 WHERE ts > ?1 - 60 AND ts <= ?2 AND name = ?5
                 UNION ALL
                 SELECT ts, avg_cpu, avg_mem, n, 3600 FROM process_hour
                 WHERE ts > ?1 - 3600 AND ts <= ?2 AND name = ?5"
            }
        }
    }

    /// One line per slice: its index (`?3` is the width of a slice, `?4` the last index), then
    /// the weighted sums and the instants covered.
    fn sql(self) -> String {
        format!(
            "WITH u(ts, a, b, w, covered) AS ({})
             SELECT MIN(MAX(CAST((ts + covered / 2.0 - ?1) / ?3 AS INTEGER), 0), ?4) AS slice,
                    SUM(w), SUM((ts + covered / 2.0) * w), SUM(a * w), SUM(b * w),
                    MIN(ts), MAX(ts + covered)
             FROM u GROUP BY slice",
            self.rows_sql()
        )
    }

    /// Timestamps written from `?1` on.
    fn written_sql(self) -> &'static str {
        match self {
            Measure::System => "SELECT ts FROM system_samples WHERE ts >= ?1",
            Measure::Disk | Measure::Program(_) => {
                "SELECT DISTINCT ts FROM process_samples WHERE ts >= ?1"
            }
        }
    }

    /// The values of this measure in a row that waits to be written, if it has any.
    fn of_pending(self, row: &PendingRow) -> Option<Sample> {
        match (self, row) {
            (Measure::System, PendingRow::System(s)) => {
                Some((s.ts, [f64::from(s.cpu_total), s.mem_used as f64]))
            }
            (Measure::Disk, PendingRow::Processes { ts, rows }) => Some((
                *ts,
                [rows.iter().map(|r| r.read_bps + r.write_bps).sum(), 0.0],
            )),
            (Measure::Program(name), PendingRow::Processes { ts, rows }) => {
                let mine: Vec<_> = rows.iter().filter(|r| r.name == name).collect();
                (!mine.is_empty()).then(|| {
                    let cpu = mine.iter().map(|r| f64::from(r.cpu)).sum();
                    (*ts, [cpu, mine.iter().map(|r| r.mem as f64).sum()])
                })
            }
            _ => None,
        }
    }
}

impl Store {
    /// The curve of `measure` over `range`, at most `points` points, oldest first. Reads only.
    ///
    /// `pending` are the rows still waiting in the collector's write buffer. Those whose
    /// timestamp is already in the database (written between the moment they were received and
    /// this read) are counted once, from the database. `live` are measures the caller took
    /// itself: they only extend the curve after the last stored or waiting one.
    pub fn curve(
        &self,
        measure: Measure<'_>,
        range: (f64, f64),
        points: usize,
        pending: &[PendingRow],
        live: &[Sample],
    ) -> Result<Vec<CurvePoint>> {
        let mut slices = Slices::new(range, points);
        let mut params: Vec<Value> = vec![
            range.0.into(),
            range.1.into(),
            slices.width.into(),
            (slices.count as i64 - 1).into(),
        ];
        if let Measure::Program(name) = measure {
            params.push(name.to_string().into());
        }
        let mut stmt = self.conn.prepare(&measure.sql())?;
        let mut rows = stmt.query(params_from_iter(params))?;
        while let Some(r) = rows.next()? {
            let slice = Slice {
                weight: r.get(1)?,
                ts: r.get(2)?,
                values: [r.get(3)?, r.get(4)?],
                first: r.get(5)?,
                last: r.get(6)?,
            };
            slices.add(r.get::<_, i64>(0)? as usize, slice);
        }

        let waiting: Vec<Sample> = pending
            .iter()
            .filter_map(|row| measure.of_pending(row))
            .filter(|(ts, _)| *ts >= range.0 && *ts <= range.1)
            .collect();
        if let Some(oldest) = waiting.iter().map(|w| w.0).reduce(f64::min) {
            let mut stmt = self.conn.prepare(measure.written_sql())?;
            let written = stmt
                .query_map([oldest], |r| Ok(r.get::<_, f64>(0)?.to_bits()))?
                .collect::<Result<HashSet<u64>, _>>()?;
            for sample in waiting {
                if !written.contains(&sample.0.to_bits()) {
                    slices.add_sample(sample);
                }
            }
        }

        let end = slices.end().unwrap_or(f64::NEG_INFINITY);
        for &sample in live.iter().filter(|s| s.0 > end) {
            slices.add_sample(sample);
        }
        Ok(slices.into_points())
    }

    /// Instant of the oldest system measure kept, if any was recorded.
    pub fn oldest_ts(&self) -> Result<Option<f64>> {
        Ok(self.conn.query_row(
            "SELECT MIN(ts) FROM (SELECT MIN(ts) AS ts FROM system_samples
                 UNION ALL SELECT MIN(ts) FROM system_minute
                 UNION ALL SELECT MIN(ts) FROM system_hour)",
            [],
            |r| r.get(0),
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plan of `sql`, one line per step. It does not depend on the values: the parameters stay
    /// unbound.
    fn query_plan(store: &Store, sql: &str) -> Vec<String> {
        let mut stmt = store
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        let mut rows = stmt.raw_query();
        let mut plan = Vec::new();
        while let Some(r) = rows.next().unwrap() {
            plan.push(r.get(3).unwrap());
        }
        plan
    }

    /// W7: the per-program curve reads the raw samples of the period through the time index,
    /// the only index of `process_samples` (schema v3): never a full scan of the table.
    #[test]
    fn curve_queries_search_the_raw_samples_by_time() {
        let store = Store::open_in_memory().unwrap();
        for (measure, table) in [
            (Measure::System, "system_samples"),
            (Measure::Disk, "process_samples"),
            (Measure::Program("firefox"), "process_samples"),
        ] {
            let plan: Vec<String> = query_plan(&store, &measure.sql())
                .into_iter()
                .filter(|line| line.contains(table))
                .collect();
            assert!(!plan.is_empty(), "{measure:?}");
            for line in &plan {
                assert!(
                    line.starts_with(&format!("SEARCH {table} USING INDEX")),
                    "the raw tier must be searched by time: {plan:?}"
                );
            }
        }
    }

    #[test]
    fn samples_in_memory_give_a_bounded_curve() {
        let samples: Vec<Sample> = (0..10_000).map(|i| (f64::from(i), [1.0, 2.0])).collect();
        let curve = curve_of(&samples, (0.0, 9_999.0), 500);
        assert_eq!(curve.len(), 500);
        assert_eq!(curve[0].first, 0.0);
        assert_eq!(curve[499].last, 9_999.0);
        assert!(curve.iter().all(|p| p.values == [1.0, 2.0]));
        assert!(curve_of(&[], (0.0, 10.0), 500).is_empty());
    }
}
