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

    /// Camera, microphone and location use. `now_mono` as for [`Self::connections`].
    pub fn access(&mut self, now_mono: f64) -> Option<Vec<AppAccess>> {
        let _ = now_mono;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(app: &str) -> AppAccess {
        AppAccess {
            app: app.into(),
            kind: AccessKind::Camera,
            last_start: Some(1.0),
            last_stop: Some(2.0),
            in_use: false,
        }
    }

    #[test]
    fn a_paced_value_is_read_again_only_when_due() {
        let mut paced = Paced::default();
        assert_eq!(paced.get(100.0, 5.0, || Some(1)), Some(&1));
        assert_eq!(paced.get(104.9, 5.0, || panic!("too early")), Some(&1));
        assert_eq!(paced.get(106.0, 5.0, || Some(2)), Some(&2));
        // A failed reading is not hidden by the previous value, and is not retried at once.
        assert_eq!(paced.get(112.0, 5.0, || None), None);
        assert_eq!(paced.get(113.0, 5.0, || Some(3)), None);
        assert_eq!(paced.get(118.0, 5.0, || Some(3)), Some(&3));
    }

    #[test]
    fn a_slow_reading_is_spaced_out() {
        assert_eq!(pause(5.0, Duration::from_millis(1)), 5.0);
        assert!((pause(5.0, Duration::from_millis(50)) - 20.0).abs() < 1e-9);
    }

    #[test]
    fn an_application_matches_by_its_full_path() {
        let windows = AppKeys::new(r"C:\Program Files\Réunion\App.exe", true);
        assert!(windows.matches(r"c:\program files\RÉUNION\app.EXE"));
        assert!(!windows.matches("App.exe"));
        assert!(!windows.matches(r"C:\Temp\App.exe"));
        assert!(!windows.matches(""));

        let linux = AppKeys::new("/usr/bin/cheese", false);
        assert!(linux.matches("/usr/bin/cheese"));
        assert!(!linux.matches("/usr/bin/Cheese"));
        assert!(!linux.matches("cheese"));
        // Without a path, nothing matches, not even a record without a name.
        assert!(!AppKeys::new("", false).matches(""));
    }

    #[test]
    fn a_hash_sign_in_a_path_still_matches_its_record() {
        let app = AppKeys::new(r"C:\dev\C#\app.exe", true);
        assert!(app.matches(&record_path("C:#dev#C##app.exe")));
    }

    #[test]
    fn a_packaged_application_matches_by_its_folder() {
        let family = "Microsoft.WindowsCamera_8wekyb3d8bbwe";
        let folder = "Microsoft.WindowsCamera_2025.1.2.0_arm64__8wekyb3d8bbwe";
        for root in [r"C:\Program Files\WindowsApps", r"d:\windowsapps"] {
            let exe = format!(r"{root}\{folder}\bin\Camera.exe");
            assert_eq!(package_family(&exe).as_deref(), Some(family), "{exe}");
            assert!(AppKeys::new(&exe, true).matches(&family.to_uppercase()));
        }
        for exe in [
            // Anyone can create such a folder elsewhere.
            format!(r"C:\Temp\WindowsApps\{folder}\Camera.exe"),
            format!(r"C:\Program Files\WindowsApps\{folder}"),
            format!(r"C:\Program Files\WindowsApps\{family}\Camera.exe"),
            format!(r"C:\Program Files\Other\{folder}\Camera.exe"),
        ] {
            assert_eq!(package_family(&exe), None, "{exe}");
        }
        let windows_path = format!(r"C:\WindowsApps\{folder}\Camera.exe");
        assert!(!AppKeys::new(&windows_path, false).matches(family));
    }

    #[test]
    fn access_of_returns_every_record_of_the_application() {
        let exe = if cfg!(windows) { r"C:\a\b.exe" } else { "/a/b" };
        let mut records = vec![record(exe), record("other"), record(exe)];
        records[2].kind = AccessKind::Microphone;
        let kinds: Vec<_> = access_of(&records, exe).map(|r| r.kind).collect();
        assert_eq!(kinds, [AccessKind::Camera, AccessKind::Microphone]);
        assert_eq!(access_of(&records, "b").count(), 0);
    }

    #[test]
    fn linux_sources_say_what_is_missing() {
        let s = linux_sources(false, true, true, true);
        assert_eq!(s.connections, Source::Limited("needs_admin"));
        assert_eq!(s.camera, Source::Limited("needs_admin"));
        assert_eq!(s.microphone, Source::Limited("through_sound_server"));
        assert_eq!(s.location, Source::Missing("not_supported_on_os"));

        let s = linux_sources(true, false, false, false);
        assert_eq!(s.connections, Source::Missing("access_denied"));
        assert_eq!(s.camera, Source::Missing("no_device_detected"));
        assert_eq!(s.microphone, Source::Missing("no_device_detected"));
        assert_eq!(
            linux_sources(true, true, true, true).camera,
            Source::Complete
        );
    }

    #[test]
    fn an_access_seen_while_it_lasts_gets_its_dates() {
        let camera = BTreeSet::from([("/usr/bin/cheese".to_string(), AccessKind::Camera)]);
        let none = BTreeSet::new();
        let state = |r: &[AppAccess]| {
            r.iter()
                .map(|r| (r.last_start, r.last_stop, r.in_use))
                .collect::<Vec<_>>()
        };
        let mut uses = UseTracker::default();
        // Already in progress when KernelPulse started: the start is unknown.
        assert_eq!(state(uses.observe(&camera, 10.0)), [(None, None, true)]);
        assert_eq!(state(uses.observe(&camera, 15.0)), [(None, None, true)]);
        let ended = [(None, Some(20.0), false)];
        assert_eq!(state(uses.observe(&none, 20.0)), ended);
        assert_eq!(state(uses.observe(&none, 25.0)), ended);
        let again = [(Some(30.0), None, true)];
        assert_eq!(state(uses.observe(&camera, 30.0)), again);
        assert_eq!(uses.observe(&none, 40.0).len(), 1);
        assert!(uses.observe(&none, 40.0 + REMEMBER_SECS).is_empty());
    }

    #[cfg(windows)]
    mod windows {
        use super::*;
        use crate::platform::consent::ConsentRecord;

        /// 2026-01-01 00:00:00 UTC.
        const T: f64 = 1_767_225_600.0;

        fn filetime(unix: f64) -> u64 {
            ((unix + FILETIME_EPOCH_SECS) * 1e7) as u64
        }

        fn access(stop: Option<u64>, boot: Option<f64>) -> AppAccess {
            let record = ConsentRecord {
                app: "C:#a#b.exe".into(),
                start: filetime(T),
                stop,
            };
            from_consent(AccessKind::Microphone, &record, boot)
        }

        #[test]
        fn a_consent_record_gives_path_and_dates() {
            assert_eq!(unix_secs(116_444_736_000_000_000 + 10_000_000), Some(1.0));
            let a = access(Some(filetime(T + 60.0)), None);
            assert_eq!(a.app, r"C:\a\b.exe");
            assert_eq!(a.kind, AccessKind::Microphone);
            assert!((a.last_start.expect("start") - T).abs() < 0.01);
            assert!((a.last_stop.expect("stop") - T - 60.0).abs() < 0.01);
            assert!(!a.in_use);
        }

        #[test]
        fn a_use_without_end_is_in_progress_since_this_boot_only() {
            let a = access(Some(0), Some(T - 3600.0));
            assert!(a.in_use);
            assert_eq!(a.last_stop, None);
            // The computer was switched off during the use: its end is unknown.
            let a = access(Some(0), Some(T + 3600.0));
            assert!(!a.in_use);
            assert_eq!(a.last_stop, None);
            assert!(!access(None, None).in_use);
        }

        /// Reads the real records and tables of this machine, read only, and prints only how
        /// many there are and how long it takes:
        /// `cargo test --release -p kernelpulse-core --lib access_cost -- --ignored --nocapture`.
        #[test]
        #[ignore = "reads the records of this machine; run it by hand to measure the cost"]
        fn access_cost() {
            const ROUNDS: u32 = 200;
            let time = |name: &str, read: &dyn Fn() -> usize| {
                let count = read();
                let start = Instant::now();
                for _ in 0..ROUNDS {
                    std::hint::black_box(read());
                }
                let mean = start.elapsed() / ROUNDS;
                println!("{name}: {count} entries, {mean:?} on average");
            };
            time("connections (processes)", &|| {
                imp::connections().expect("tables").len()
            });
            time("access (records)", &|| {
                imp::access().expect("records").len()
            });
            let records = imp::access().expect("records");
            let in_use = records.iter().filter(|a| a.in_use).count();
            println!("in use now: {in_use}; sources: {:?}", sources());
        }
    }
}
