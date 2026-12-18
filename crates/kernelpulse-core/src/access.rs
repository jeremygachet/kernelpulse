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

/// The accesses recorded for the executable `exe`, by its full path: two programs of the same
/// name in two folders are not the same program.
pub fn access_of<'a>(
    records: &'a [AppAccess],
    exe: &str,
) -> impl Iterator<Item = &'a AppAccess> + use<'a> {
    let key = |path: &str| {
        if cfg!(windows) {
            path.to_lowercase()
        } else {
            path.to_string()
        }
    };
    let exe = key(exe);
    records.iter().filter(move |a| key(&a.app) == exe)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AccessKind;

    #[test]
    fn an_access_is_matched_by_the_full_path() {
        let record = |app: &str| AppAccess {
            app: app.into(),
            kind: AccessKind::Camera,
            last_start: None,
            last_stop: None,
            in_use: true,
        };
        let records = [record(r"C:\Apps\Meet.exe"), record(r"C:\Temp\Meet.exe")];
        assert_eq!(access_of(&records, r"C:\Apps\Meet.exe").count(), 1);
        assert_eq!(access_of(&records, "Meet.exe").count(), 0);
        // Windows ignores the case of a path, Linux does not.
        assert_eq!(
            access_of(&records, r"c:\apps\MEET.EXE").count(),
            usize::from(cfg!(windows))
        );
    }
}
