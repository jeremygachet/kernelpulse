//! What is usual for a program: the range of its processor, memory and instance count over the
//! days the history holds, and the comparison of a measure with it.
//!
//! The range is read from the roll-up rows that are persisted, which hold the heaviest programs of
//! each window only (the 30 biggest consumers of processor and the 30 of memory): the minutes of a
//! program are the minutes it was among them, so the range describes it when it is among the
//! heaviest.
//!
//! A build keeps, for each program, three weighted histograms and a few counters, never the
//! rows: its memory follows the number of programs, not the number of rows (a history of the
//! Standard retention has about 400 000 of them). The price is the precision of the medians and
//! of the 95th percentiles of processor and memory: they are read from bins that are 6 % wide,
//! so they are within 3 % of the exact value (and exact for a series that never changes). The
//! maximum memory and the instance counts are exact.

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

/// Each bin of a histogram of processor or memory is this many times wider than the one before:
/// a value is read back from the middle of its bin, so at most `sqrt(GROWTH) - 1`, 2.96 %, off.
const GROWTH: f64 = 1.06;

/// Bins of a histogram: the first one holds what is under the floor of the quantity, the others
/// cover a range of `GROWTH^(BINS - 1)`, a hundred million times the floor. What is beyond the
/// last bin is counted in it.
const BINS: usize = 320;

/// Under this processor use (% of one core) a value is read back as the least value seen.
const CPU_FLOOR: f64 = 0.01;

/// Under this memory (bytes) a value is read back as the least value seen.
const MEM_FLOOR: f64 = 4_096.0;

/// Most instances told apart: a program with more is counted as having this many.
const MAX_INSTANCES: usize = 1_023;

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

/// How many minutes of history fall in each bin of a quantity: bin `first + i` holds the weight
/// `counts[i]`. It grows to the bins it is given, so a program that stays in a narrow range
/// takes a few bytes.
#[derive(Debug, Default)]
struct Histogram {
    first: usize,
    counts: Vec<u32>,
}

impl Histogram {
    fn add(&mut self, bin: usize, weight: u32) {
        if self.counts.is_empty() {
            self.first = bin;
        }
        if bin < self.first {
            let missing = self.first - bin;
            self.counts.splice(0..0, std::iter::repeat_n(0, missing));
            self.first = bin;
        }
        let at = bin - self.first;
        if at >= self.counts.len() {
            self.counts.resize(at + 1, 0);
        }
        self.counts[at] = self.counts[at].saturating_add(weight);
    }

    /// The bin below which the weights add up to the share `q` of `total`: the first one where
    /// they reach it.
    fn quantile_bin(&self, q: f64, total: u32) -> usize {
        let target = ((q * f64::from(total)).ceil() as u64).max(1);
        let mut seen = 0u64;
        for (i, weight) in self.counts.iter().enumerate() {
            seen += u64::from(*weight);
            if seen >= target {
                return self.first + i;
            }
        }
        self.first + self.counts.len().saturating_sub(1)
    }

    fn heap_bytes(&self) -> usize {
        self.counts.capacity() * size_of::<u32>()
    }
}

/// The bin of `value` on the logarithmic scale that starts at `floor`.
fn log_bin(value: f64, floor: f64) -> usize {
    if value.is_nan() || value < floor {
        return 0;
    }
    let bin = (value / floor).ln() / GROWTH.ln();
    (bin as usize + 1).min(BINS - 1)
}

/// The value a bin of that scale is read back as: the middle of it, on the logarithmic scale.
fn log_value(bin: usize, floor: f64) -> f64 {
    if bin == 0 {
        0.0
    } else {
        floor * GROWTH.powf(bin as f64 - 0.5)
    }
}

/// What is known of a program so far: weighted histograms, and the counters the range needs.
#[derive(Debug, Default)]
struct Seen {
    /// Minutes of history the rows stand for.
    minutes: u32,
    cpu: Histogram,
    /// Least and most processor use of a row: a bin is read back within them, which makes a
    /// series that never changes exact.
    cpu_span: (f32, f32),
    mem: Histogram,
    mem_span: (u64, u64),
    instances: Histogram,
    first_ts: i64,
    last_ts: i64,
    mem_max: u64,
}

impl Seen {
    fn new(ts: i64) -> Self {
        Self {
            first_ts: ts,
            last_ts: ts,
            ..Self::default()
        }
    }

    fn add(&mut self, row: &UsageRow, minutes: u32) {
        let cpu = if row.avg_cpu.is_finite() {
            row.avg_cpu as f32
        } else {
            0.0
        };
        let mem = row.avg_mem.max(0.0) as u64;
        if self.minutes == 0 {
            self.cpu_span = (cpu, cpu);
            self.mem_span = (mem, mem);
        }
        self.minutes = self.minutes.saturating_add(minutes);
        self.cpu.add(log_bin(f64::from(cpu), CPU_FLOOR), minutes);
        self.cpu_span = (self.cpu_span.0.min(cpu), self.cpu_span.1.max(cpu));
        self.mem.add(log_bin(mem as f64, MEM_FLOOR), minutes);
        self.mem_span = (self.mem_span.0.min(mem), self.mem_span.1.max(mem));
        let instances = (row.instances as usize).min(MAX_INSTANCES);
        self.instances.add(instances, minutes);
        self.first_ts = self.first_ts.min(row.ts);
        self.last_ts = self.last_ts.max(row.ts);
        self.mem_max = self.mem_max.max(row.max_mem);
    }

    fn heap_bytes(&self) -> usize {
        self.cpu.heap_bytes() + self.mem.heap_bytes() + self.instances.heap_bytes()
    }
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
    /// Programs left to reduce; they hold their histograms until they are.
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

    /// Bytes the build holds on the heap (the programs and their histograms, the finished ranges),
    /// estimated from what it allocated. It follows the number of programs, not the number of
    /// rows read; the chunk of rows being read (500 rows) and the memory of SQLite come on top.
    pub fn heap_bytes(&self) -> usize {
        let seen = |name: &String, seen: &Seen| name.capacity() + seen.heap_bytes();
        self.programs.iter().map(|(n, s)| seen(n, s)).sum::<usize>()
            + self.programs.capacity() * (size_of::<(String, Seen)>() + 1)
            + self.queue.iter().map(|(n, s)| seen(n, s)).sum::<usize>()
            + self.queue.capacity() * size_of::<(String, Seen)>()
            + self.ranges.iter().map(|(n, _)| n.capacity()).sum::<usize>()
            + self.ranges.capacity() * size_of::<(String, UsualRange)>()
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
                    self.queue = std::mem::take(&mut self.programs).into_iter().collect();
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
        match self.programs.get_mut(&row.name) {
            Some(seen) => seen.add(row, minutes),
            None => {
                let mut seen = Seen::new(row.ts);
                seen.add(row, minutes);
                self.programs.insert(row.name.clone(), seen);
            }
        }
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
    let at = |hist: &Histogram, q: f64| hist.quantile_bin(q, seen.minutes);
    let cpu = |q| {
        let value = log_value(at(&seen.cpu, q), CPU_FLOOR) as f32;
        value.clamp(seen.cpu_span.0, seen.cpu_span.1)
    };
    let mem = |q| {
        let value = log_value(at(&seen.mem, q), MEM_FLOOR) as u64;
        value.clamp(seen.mem_span.0, seen.mem_span.1)
    };
    let instances = |q| at(&seen.instances, q) as u32;
    UsualRange {
        minutes: seen.minutes,
        days: ((seen.last_ts - seen.first_ts) / DAY_SECS) as u32 + 1,
        cpu_p50: cpu(0.5),
        cpu_p95: cpu(0.95),
        mem_p50: mem(0.5),
        mem_p95: mem(0.95),
        mem_max: seen.mem_max,
        instances_p50: instances(0.5),
        instances_p95: instances(0.95),
    }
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
