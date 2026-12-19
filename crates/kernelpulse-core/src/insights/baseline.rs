//! What is usual for a program: the range of its processor, memory and instance count over the
//! days the history holds, and the comparison of a measure with it.

use std::collections::HashMap;

/// Fewest minutes of history a range needs to be trusted. Below it nothing is said about the
/// program ("not enough history"), never "normal".
pub const MIN_RELIABLE_MINUTES: u32 = 240;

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
