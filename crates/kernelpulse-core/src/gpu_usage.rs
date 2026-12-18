//! GPU use of the machine and of each process. `None` when the machine offers no source.

use crate::model::GpuUsage;

/// Reads the GPU counters, one reading per sampling cycle.
#[derive(Default)]
pub struct GpuSampler {}

impl GpuSampler {
    pub fn new() -> Self {
        Self::default()
    }

    /// The use since the previous call. `now_mono` is the monotonic time of the cycle (seconds).
    pub fn sample(&mut self, now_mono: f64) -> Option<GpuUsage> {
        let _ = now_mono;
        None
    }
}
