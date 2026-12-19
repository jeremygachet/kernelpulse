//! What is usual for a program: the range of its processor, memory and instance count over the
//! days the history holds, and the comparison of a measure with it.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::history::store::Store;
use crate::history::usage::{Tier, UsageRow};

/// Fewest minutes of history a range needs to be trusted. Below it nothing is said about the
/// program ("not enough history"), never "normal".
pub const MIN_RELIABLE_MINUTES: u32 = 240;

/// Rows read from the history at a time: a read of this size takes about a millisecond, which
/// is how far a step can overshoot its budget.
const CHUNK_ROWS: usize = 500;

/// Budget of each step of [`BaselineSet::build`].
const BUILD_STEP: Duration = Duration::from_millis(25);

/// Seconds in a day, to count the days a range stands on.
const DAY_SECS: i64 = 86_400;

/// Minutes an hour row stands for at most.
const MINUTES_PER_HOUR_ROW: u32 = 60;

/// A measure at this many times the usual upper bound (or more) is far above it.
const FAR_ABOVE_RATIO: f32 = 2.0;

/// Smallest usual processor bound (% of one core) a ratio is computed against: a program that
/// is idle most of the time must not turn 0.3 % into a ratio of thirty.
const CPU_RATIO_FLOOR: f32 = 1.0;

/// The usual use of one program (all its instances together): medians and 95th percentiles of
/// what the minute and hour roll-ups recorded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UsualRange {
    /// Minutes of history behind the range.
    pub minutes: u32,
    /// Days of history behind the range.
    pub days: u32,
    /// Processor, % of one core.
    pub cpu_p50: f32,
    pub cpu_p95: f32,
    /// Resident memory, bytes.
    pub mem_p50: u64,
    pub mem_p95: u64,
    pub mem_max: u64,
    /// Instances running at the same time.
    pub instances_p50: u32,
    pub instances_p95: u32,
}

/// The usual range of every program that has one, by program name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BaselineSet {
    ranges: HashMap<String, UsualRange>,
}

impl BaselineSet {
    /// A set from `(program name, range)` pairs; a name given twice keeps the last range.
    pub fn from_ranges(ranges: impl IntoIterator<Item = (String, UsualRange)>) -> Self {
        Self {
            ranges: ranges.into_iter().collect(),
        }
    }

    /// The range of a program, when it has one.
    pub fn get(&self, name: &str) -> Option<&UsualRange> {
        self.ranges.get(name)
    }

    /// True when no program has a range: the history is too short, or the analysis is off.
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    /// The usual ranges of the programs of `store`, built in one go (the interface's worker
    /// thread, tests). The collector uses a [`BaselineBuilder`] and runs it a step at a time.
    pub fn build(store: &Store) -> Result<Self> {
        let mut builder = BaselineBuilder::new();
        while builder.step(store, BUILD_STEP)? == StepOutcome::More {}
        Ok(builder.finish())
    }
}

/// The set the analyzers and the screens read, swapped whole when a new one is built: whoever
/// holds the previous one keeps a consistent set.
#[derive(Debug, Clone, Default)]
pub struct SharedBaseline(Arc<RwLock<Arc<BaselineSet>>>);

impl SharedBaseline {
    /// The current set.
    pub fn get(&self) -> Arc<BaselineSet> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Replaces the set.
    pub fn set(&self, set: Arc<BaselineSet>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = set;
    }
}

/// Whether a build has more to do after a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepOutcome {
    More,
    Done,
}

/// What the rows of one minute (or hour) say of a program.
#[derive(Debug, Clone, Copy)]
struct Sample {
    cpu: f32,
    mem: u64,
    instances: u32,
    /// Minutes of history the row stands for.
    minutes: u32,
}

/// What is known of a program so far.
#[derive(Debug)]
struct Seen {
    samples: Vec<Sample>,
    first_ts: i64,
    last_ts: i64,
    mem_max: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Minutes,
    Hours,
    Reduce,
    Done,
}

/// Builds a [`BaselineSet`] a bounded step at a time, so that the collector can do it between two
/// of its cycles. It reads the minute roll-up, then the hour roll-up (never the raw samples),
/// and reduces each program to its range. A build that is dropped before it is done leaves
/// nothing behind: only [`BaselineBuilder::finish`] on a finished one yields a set.
#[derive(Debug)]
pub struct BaselineBuilder {
    phase: Phase,
    /// The last row read of the current roll-up.
    cursor: (i64, String),
    /// Oldest minute row: the hour rows that end after it are not read, their minutes are
    /// already counted (or about to be rolled up into them).
    first_minute_ts: Option<i64>,
    /// Most sampling instants a minute row holds: what a full minute is, to turn the instants of
    /// an hour row into minutes.
    instants_per_minute: u32,
    programs: HashMap<String, Seen>,
    /// Programs left to reduce.
    queue: Vec<(String, Seen)>,
    ranges: Vec<(String, UsualRange)>,
}

impl Default for BaselineBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl BaselineBuilder {
    pub fn new() -> Self {
        Self {
            phase: Phase::Minutes,
            cursor: (i64::MIN, String::new()),
            first_minute_ts: None,
            instants_per_minute: 1,
            programs: HashMap::new(),
            queue: Vec::new(),
            ranges: Vec::new(),
        }
    }

    /// Works for about `budget`, then returns where it stopped: a step overshoots by at most the
    /// read of one chunk of rows, and always makes some progress. Call it again until it says
    /// [`StepOutcome::Done`]. An error (the database is busy or gone) ends the build: start
    /// another one later.
    pub fn step(&mut self, store: &Store, budget: Duration) -> Result<StepOutcome> {
        let start = Instant::now();
        loop {
            match self.phase {
                Phase::Minutes => self.read_chunk(store, Tier::Minute)?,
                Phase::Hours => self.read_chunk(store, Tier::Hour)?,
                Phase::Reduce => self.reduce_one(),
                Phase::Done => return Ok(StepOutcome::Done),
            }
            if self.phase == Phase::Done {
                return Ok(StepOutcome::Done);
            }
            if start.elapsed() >= budget {
                return Ok(StepOutcome::More);
            }
        }
    }

    /// The set of a build that is done. Before that, only the programs reduced so far are in it:
    /// the caller keeps its previous set until a step says [`StepOutcome::Done`].
    pub fn finish(self) -> BaselineSet {
        BaselineSet::from_ranges(self.ranges)
    }

    fn read_chunk(&mut self, store: &Store, tier: Tier) -> Result<()> {
        let before = match tier {
            Tier::Minute => i64::MAX,
            Tier::Hour => self.first_minute_ts.unwrap_or(i64::MAX),
        };
        let rows =
            store.usage_rows_after(tier, (self.cursor.0, &self.cursor.1), before, CHUNK_ROWS)?;
        for row in &rows {
            self.add(tier, row);
        }
        if let Some(last) = rows.last() {
            self.cursor = (last.ts, last.name.clone());
        }
        if rows.len() < CHUNK_ROWS {
            self.cursor = (i64::MIN, String::new());
            self.phase = match tier {
                Tier::Minute => Phase::Hours,
                Tier::Hour => {
                    self.queue = self.programs.drain().collect();
                    Phase::Reduce
                }
            };
        }
        Ok(())
    }

    fn add(&mut self, tier: Tier, row: &UsageRow) {
        let minutes = match tier {
            Tier::Minute => {
                self.first_minute_ts.get_or_insert(row.ts);
                self.instants_per_minute = self.instants_per_minute.max(row.n);
                1
            }
            Tier::Hour => row
                .n
                .div_ceil(self.instants_per_minute)
                .clamp(1, MINUTES_PER_HOUR_ROW),
        };
        let seen = self
            .programs
            .entry(row.name.clone())
            .or_insert_with(|| Seen {
                samples: Vec::new(),
                first_ts: row.ts,
                last_ts: row.ts,
                mem_max: 0,
            });
        seen.samples.push(Sample {
            cpu: if row.avg_cpu.is_finite() {
                row.avg_cpu as f32
            } else {
                0.0
            },
            mem: row.avg_mem.max(0.0) as u64,
            instances: row.instances,
            minutes,
        });
        seen.first_ts = seen.first_ts.min(row.ts);
        seen.last_ts = seen.last_ts.max(row.ts);
        seen.mem_max = seen.mem_max.max(row.max_mem);
    }

    fn reduce_one(&mut self) {
        match self.queue.pop() {
            Some((name, seen)) => self.ranges.push((name, range_of(seen))),
            None => self.phase = Phase::Done,
        }
    }
}

/// The range of one program: the medians and 95th percentiles of its rows, each row weighing the
/// minutes it stands for.
fn range_of(seen: Seen) -> UsualRange {
    let minutes: u32 = seen.samples.iter().map(|s| s.minutes).sum();
    let mut cpu: Vec<(f32, u32)> = seen.samples.iter().map(|s| (s.cpu, s.minutes)).collect();
    let mut mem: Vec<(u64, u32)> = seen.samples.iter().map(|s| (s.mem, s.minutes)).collect();
    let mut instances: Vec<(u32, u32)> = seen
        .samples
        .iter()
        .map(|s| (s.instances, s.minutes))
        .collect();
    let [cpu_p50, cpu_p95] = quantiles(&mut cpu);
    let [mem_p50, mem_p95] = quantiles(&mut mem);
    let [instances_p50, instances_p95] = quantiles(&mut instances);
    UsualRange {
        minutes,
        days: ((seen.last_ts - seen.first_ts) / DAY_SECS) as u32 + 1,
        cpu_p50,
        cpu_p95,
        mem_p50,
        mem_p95,
        mem_max: seen.mem_max,
        instances_p50,
        instances_p95,
    }
}

/// The median and the 95th percentile of `(value, weight)` pairs: the first value, in order,
/// below which the weights add up to that share of the total.
fn quantiles<T: Copy + PartialOrd + Default>(values: &mut [(T, u32)]) -> [T; 2] {
    values.sort_unstable_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let total: u64 = values.iter().map(|v| u64::from(v.1)).sum();
    [0.5, 0.95].map(|q| {
        let target = ((q * total as f64).ceil() as u64).max(1);
        let mut seen = 0;
        values
            .iter()
            .find(|v| {
                seen += u64::from(v.1);
                seen >= target
            })
            .map_or_else(T::default, |v| v.0)
    })
}

/// How a measure stands against the usual range of its program. The ratios are the measure
/// over the usual upper bound (the 95th percentile): 1.5 is half as much again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Deviation {
    /// Not enough history to say anything.
    Unknown,
    WithinUsual,
    Above {
        cpu_ratio: f32,
        mem_ratio: f32,
    },
    FarAbove {
        cpu_ratio: f32,
        mem_ratio: f32,
    },
}

impl Deviation {
    /// Catalog key of the sentence that says it.
    pub fn label_key(&self) -> &'static str {
        match self {
            Deviation::Unknown => "insights.unknown",
            Deviation::WithinUsual => "insights.within_usual",
            Deviation::Above { .. } => "insights.above",
            Deviation::FarAbove { .. } => "insights.far_above",
        }
    }
}

/// Compares a measure (processor % of one core, resident memory, instances running) of a
/// program with its usual range.
pub fn compare(r: &UsualRange, cpu: f32, mem: u64, instances: u32) -> Deviation {
    if r.minutes < MIN_RELIABLE_MINUTES {
        return Deviation::Unknown;
    }
    let cpu_ratio = cpu / r.cpu_p95.max(CPU_RATIO_FLOOR);
    let mem_ratio = (mem as f64 / r.mem_p95.max(1) as f64) as f32;
    if cpu_ratio >= FAR_ABOVE_RATIO || mem_ratio >= FAR_ABOVE_RATIO {
        Deviation::FarAbove {
            cpu_ratio,
            mem_ratio,
        }
    } else if cpu > r.cpu_p95 || mem > r.mem_p95 || instances > r.instances_p95 {
        Deviation::Above {
            cpu_ratio,
            mem_ratio,
        }
    } else {
        Deviation::WithinUsual
    }
}
