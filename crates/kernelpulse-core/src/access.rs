//! What applications reach: network connections, camera, microphone and location. `None` when the
//! machine offers no source, which is not the same as "no access".

use std::collections::BTreeMap;

use crate::model::{AppAccess, Pid};

/// Reads the connection tables and the access records, each at its own slow pace.
#[derive(Default)]
pub struct AccessSampler {}

impl AccessSampler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Connections per process. `now_mono` is the monotonic time of the cycle (seconds).
    pub fn connections(&mut self, now_mono: f64) -> Option<BTreeMap<Pid, u32>> {
        let _ = now_mono;
        None
    }

    /// Whether the last [`Self::connections`] left out processes it could not read.
    pub fn connections_partial(&self) -> bool {
        false
    }

    /// Camera, microphone and location use. `now_mono` as for [`Self::connections`].
    pub fn access(&mut self, now_mono: f64) -> Option<Vec<AppAccess>> {
        let _ = now_mono;
        None
    }
}

/// The records of the application whose executable is `exe`. Windows paths do not differ by case.
pub fn access_of<'a>(
    records: &'a [AppAccess],
    exe: &'a str,
) -> impl Iterator<Item = &'a AppAccess> + 'a {
    records.iter().filter(move |a| {
        if cfg!(windows) {
            a.app.eq_ignore_ascii_case(exe)
        } else {
            a.app == exe
        }
    })
}
