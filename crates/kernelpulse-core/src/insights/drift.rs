//! Slow drift of a program's memory over the days.

use crate::analyzer::linear_regression;
use crate::history::usage::DailyMax;

/// Fewest days a trend is made from.
const MIN_TREND_DAYS: usize = 3;
/// Most days it looks back on: older days say little of what the program does now.
const MAX_TREND_DAYS: i64 = 14;
/// Growth (bytes per day) below which the memory is called stable: the noise of a program that
/// allocates and frees all day.
const STABLE_BYTES_PER_DAY: f64 = (1 << 20) as f64;
/// A line that explains less of the days than this is no trend, whatever its slope.
const MIN_TREND_R2: f32 = 0.5;

/// Trend of the memory of a program: the slope of a least-squares line through its daily
/// maxima. Only made from at least three days of history; a program with less has none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trend {
    /// Growth in bytes per day; negative when the memory shrinks.
    pub mem_bytes_per_day: f64,
    /// Days the line was fitted on.
    pub days: u32,
    /// How well a line fits those days, 0 to 1.
    pub r2: f32,
}

impl Trend {
    /// True when the memory does not drift: a slope inside the noise, or days a line does not
    /// follow. Said "stable", never "healthy".
    pub fn is_stable(&self) -> bool {
        self.mem_bytes_per_day.abs() < STABLE_BYTES_PER_DAY || self.r2 < MIN_TREND_R2
    }
}

/// The trend of the memory from the daily maxima of a program (oldest first): the days of the
/// last two weeks it has, three at least, otherwise `None`.
pub fn compute_trend(daily: &[DailyMax]) -> Option<Trend> {
    let newest = daily.last()?.day;
    let used: Vec<&DailyMax> = daily
        .iter()
        .filter(|d| d.day > newest - MAX_TREND_DAYS)
        .collect();
    if used.len() < MIN_TREND_DAYS {
        return None;
    }
    let points: Vec<(f64, f64)> = used.iter().map(|d| (d.day as f64, d.mem as f64)).collect();
    let (slope, r2) = linear_regression(&points)?;
    Some(Trend {
        mem_bytes_per_day: slope,
        days: used.len() as u32,
        r2: r2 as f32,
    })
}
