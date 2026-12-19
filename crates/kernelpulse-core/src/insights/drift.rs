//! Slow drift of a program's memory over the days.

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
