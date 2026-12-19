//! What applications reach: network connections, camera, microphone and location. `None` when the
//! machine offers no source, which is not the same as "no access".
//!
//! Windows tells the connections through its tables and the accesses through the records of its
//! privacy settings. Linux has no such record: an access is seen while it lasts, in the open
//! files of the processes, and its end is remembered for a day.

use std::collections::BTreeMap;
#[cfg(any(target_os = "linux", test))]
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

#[cfg(any(windows, target_os = "linux", test))]
use crate::model::AccessKind;
use crate::model::{AppAccess, Pid};

/// Shortest time between two readings of the connections (seconds).
const CONNECTIONS_SECS: f64 = 5.0;

/// Shortest time between two readings of the access records (seconds).
#[cfg(not(target_os = "linux"))]
const ACCESS_SECS: f64 = 10.0;

/// A reading never takes more than this share of one core: a slow one is spaced out...
const MAX_SHARE: f64 = 0.0025;

/// ... up to this pause (seconds): the last value is still shown meanwhile.
const MAX_PAUSE_SECS: f64 = 60.0;

// ---------------------------------------------------------------------------------------------
// Sampler

/// Reads the connection tables and the access records, each at its own slow pace.
#[derive(Default)]
pub struct AccessSampler {
    #[cfg(not(target_os = "linux"))]
    connections: Paced<BTreeMap<Pid, u32>>,
    #[cfg(not(target_os = "linux"))]
    access: Paced<Vec<AppAccess>>,
    #[cfg(not(target_os = "linux"))]
    records: imp::Records,
    /// One walk of the open files gives both measures.
    #[cfg(target_os = "linux")]
    walk: Paced<imp::Walk>,
    #[cfg(target_os = "linux")]
    uses: UseTracker,
}

impl AccessSampler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Connections per process. `now_mono` is the monotonic time of the cycle (seconds).
    pub fn connections(&mut self, now_mono: f64) -> Option<BTreeMap<Pid, u32>> {
        #[cfg(target_os = "linux")]
        {
            self.walk(now_mono)?.connections.clone()
        }
        #[cfg(not(target_os = "linux"))]
        {
            self.connections
                .get(now_mono, CONNECTIONS_SECS, imp::connections)
                .cloned()
        }
    }

    /// Camera, microphone and location use. `now_mono` as for [`Self::connections`].
    pub fn access(&mut self, now_mono: f64) -> Option<Vec<AppAccess>> {
        #[cfg(target_os = "linux")]
        {
            self.walk(now_mono)?.access.clone()
        }
        #[cfg(not(target_os = "linux"))]
        {
            let records = &mut self.records;
            self.access
                .get(now_mono, ACCESS_SECS, || records.read())
                .cloned()
        }
    }

    /// Whether the last [`Self::connections`] missed some processes, which must not pass for
    /// processes without connection. Windows tells all of them.
    pub fn connections_partial(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            self.walk.value.as_ref().is_some_and(|w| w.partial)
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }

    #[cfg(target_os = "linux")]
    fn walk(&mut self, now_mono: f64) -> Option<&imp::Walk> {
        let uses = &mut self.uses;
        self.walk
            .get(now_mono, CONNECTIONS_SECS, || Some(imp::walk(uses)))
    }
}

/// The last value of a measure that is read less often than the sampling cycle.
struct Paced<T> {
    value: Option<T>,
    /// Monotonic time from which the value is read again.
    due: f64,
    /// The first reading was taken.
    opened: bool,
}

impl<T> Default for Paced<T> {
    fn default() -> Self {
        Self {
            value: None,
            due: f64::NEG_INFINITY,
            opened: false,
        }
    }
}

impl<T> Paced<T> {
    /// The value, read again when the last reading is at least `every` seconds old. A reading
    /// that fails replaces the value: an old one would pass for a measure.
    fn get(&mut self, now: f64, every: f64, read: impl FnOnce() -> Option<T>) -> Option<&T> {
        if now >= self.due {
            let start = Instant::now();
            self.value = read();
            // The first one also does what is done once (the files behind the records): its cost
            // says nothing of the next ones.
            let cost = if self.opened {
                start.elapsed()
            } else {
                Duration::ZERO
            };
            self.due = now + pause(every, cost);
            self.opened = true;
        }
        self.value.as_ref()
    }
}

/// Time to wait after a reading that took `cost`: at least `every` seconds, at most
/// [`MAX_PAUSE_SECS`].
fn pause(every: f64, cost: Duration) -> f64 {
    every.max((cost.as_secs_f64() / MAX_SHARE).min(MAX_PAUSE_SECS))
}

// ---------------------------------------------------------------------------------------------
// Records of an application

/// The accesses of the application that runs `exe` (full path). The whole path must match, case
/// apart on Windows only, never the file name alone. A packaged application is recognized by its
/// folder: `WindowsApps\<Name>_<version>_<arch>__<publisher>`, or one of the Windows folder.
pub fn access_of<'a>(
    records: &'a [AppAccess],
    exe: &str,
) -> impl Iterator<Item = &'a AppAccess> + use<'a> {
    #[cfg(windows)]
    let app = {
        use crate::platform::app_roots::{made_by_system, windows_dir};
        AppKeys::windows(exe, windows_dir(), made_by_system)
    };
    #[cfg(not(windows))]
    let app = AppKeys::exact(exe);
    records.iter().filter(move |r| app.matches(&r.app))
}

/// The names under which the accesses of one executable can be recorded.
struct AppKeys {
    path: String,
    /// The path with `#` in place of `\`: the name of a record whose files were not checked,
    /// which may be about several programs. Better a doubtful access than a hidden one.
    unchecked: Option<String>,
    package: Option<String>,
    ignore_case: bool,
}

impl AppKeys {
    #[cfg_attr(windows, allow(dead_code))]
    fn exact(exe: &str) -> Self {
        Self {
            path: exe.to_string(),
            unchecked: None,
            package: None,
            ignore_case: false,
        }
    }

    /// `windows_dir` and `made_by_system` as in `platform::app_roots`.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn windows(exe: &str, windows_dir: &str, made_by_system: impl Fn(&str) -> bool) -> Self {
        Self {
            path: exe.to_string(),
            unchecked: Some(exe.replace('\\', "#")),
            package: package_family(exe, windows_dir, made_by_system),
            ignore_case: true,
        }
    }

    fn matches(&self, app: &str) -> bool {
        let lower = |s: &str| s.to_lowercase();
        let same = |name: &String| {
            name == app
                || (self.ignore_case
                    && (name.eq_ignore_ascii_case(app)
                        || (!app.is_ascii() && lower(name) == lower(app))))
        };
        let others = self.unchecked.iter().chain(&self.package);
        !app.is_empty() && std::iter::once(&self.path).chain(others).any(same)
    }
}

/// Folder of the packaged applications in `Program Files`, where only Windows can write.
const PROTECTED_APPS: &str = r"Program Files\WindowsApps";

/// Package of the Settings application, which has a folder of its own.
const SETTINGS_PACKAGE: &str = "windows.immersivecontrolpanel_cw5n1h2txyewy";

/// Package family name (`<Name>_<publisher>`) of an executable, read in the folder Windows
/// installed it in; `None` for any other path. Any user may create a `WindowsApps` folder at the
/// root of a drive: it counts on another drive than the system one, when `made_by_system` says
/// that Windows made it.
#[cfg_attr(not(windows), allow(dead_code))]
fn package_family(
    exe: &str,
    windows_dir: &str,
    made_by_system: impl Fn(&str) -> bool,
) -> Option<String> {
    if let Some(rest) = below(exe, windows_dir) {
        let mut parts = rest.split('\\');
        let folder = parts.next()?;
        let name = parts.next()?;
        if folder.eq_ignore_ascii_case("ImmersiveControlPanel") {
            return Some(SETTINGS_PACKAGE.to_string());
        }
        // Here the folder is named after the family; not always, which `sources` tells.
        let is_family = folder.eq_ignore_ascii_case("SystemApps") && name.split('_').count() == 2;
        return (is_family && parts.next().is_some()).then(|| name.to_string());
    }
    let (drive, rest) = exe.split_once('\\')?;
    let (root, rest) = [PROTECTED_APPS, "WindowsApps"]
        .into_iter()
        .find_map(|root| Some((root, below(rest, root)?)))?;
    let (package, _) = rest.split_once('\\')?;
    // Name, version, architecture, resource (mostly empty), publisher.
    let parts: Vec<&str> = package.split('_').collect();
    let [name, _, _, _, publisher] = parts.as_slice() else {
        return None;
    };
    let trusted = if windows_dir
        .get(..2)
        .is_some_and(|d| d.eq_ignore_ascii_case(drive))
    {
        root == PROTECTED_APPS
    } else {
        drive.len() == 2 && drive.ends_with(':') && made_by_system(&format!(r"{drive}\{root}"))
    };
    trusted.then(|| format!("{name}_{publisher}"))
}

/// What follows the folder `folder` in `path`, case apart; `None` when it is not below it.
#[cfg_attr(not(windows), allow(dead_code))]
fn below<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    let (start, rest) = path.split_at_checked(folder.len())?;
    start
        .eq_ignore_ascii_case(folder)
        .then_some(rest)?
        .strip_prefix('\\')
}

// ---------------------------------------------------------------------------------------------
// What this machine can tell

/// Whether a measure has a source here. The texts are reason keys of
/// [`crate::diag::capabilities::REASON_KEYS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Complete,
    /// Measured, with a limitation.
    Limited(&'static str),
    Missing(&'static str),
}

/// Sources of the connections and of each kind of access.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccessSources {
    pub connections: Source,
    pub camera: Source,
    pub microphone: Source,
    pub location: Source,
}

/// Looks at what this machine offers. Reads the system (registry, `/proc`): not on every frame.
pub fn sources() -> AccessSources {
    imp::sources()
}

/// The sources of a Linux machine. The open files of the other users need administrator rights; a
/// video device can be a codec and not a camera (Raspberry Pi), which the system tells only to a
/// program that opens it; behind a sound server (PipeWire, PulseAudio), the microphone is held by that server and not
/// by the application; the location service (GeoClue) can only be asked through D-Bus.
#[cfg(any(target_os = "linux", test))]
fn linux_sources(admin: bool, tables: bool, camera: bool, sound: bool) -> AccessSources {
    AccessSources {
        connections: match (tables, admin) {
            (false, _) => Source::Missing("access_denied"),
            (true, false) => Source::Limited("needs_admin"),
            (true, true) => Source::Complete,
        },
        camera: if camera {
            Source::Limited("through_video_devices")
        } else {
            Source::Missing("no_device_detected")
        },
        microphone: if sound {
            Source::Limited("through_sound_server")
        } else {
            Source::Missing("no_device_detected")
        },
        location: Source::Missing("not_supported_on_os"),
    }
}

// ---------------------------------------------------------------------------------------------
// Windows: the consent records

/// Seconds between 1601 (FILETIME) and 1970 (Unix).
#[cfg(windows)]
const FILETIME_EPOCH_SECS: f64 = 11_644_473_600.0;

/// The clock may have been corrected since the computer started (seconds).
#[cfg(windows)]
const BOOT_TOLERANCE_SECS: f64 = 60.0;

/// Unix seconds of a FILETIME; `None` before 1970 (0 means "never").
#[cfg(windows)]
fn unix_secs(filetime: u64) -> Option<f64> {
    let secs = filetime as f64 / 1e7 - FILETIME_EPOCH_SECS;
    (secs > 0.0).then_some(secs)
}

/// The earliest start of the computer computed so far. It comes from the current time, so a
/// correction of the clock moves it: a later value must not end the uses in progress.
#[cfg(windows)]
fn earliest(known: Option<f64>, computed: Option<f64>) -> Option<f64> {
    match (known, computed) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// Most files looked at for one record: a name full of `#` has a great many readings.
#[cfg(windows)]
const MAX_CHECKS: usize = 500;

/// The paths a record can be about. Windows writes `#` in place of `\` in its name, and a path can
/// contain a `#` too: `exists` tells which of the readings are there. Without any (the program was
/// removed), the one with only `\`. With several, all of them: nobody can tell which one it is, and
/// a file made on purpose must not hide the use of another. When there are too many to look at, the
/// name as it is, which [`AppKeys`] matches with each of them.
#[cfg(windows)]
fn record_paths(name: &str, exists: &dyn Fn(&str) -> bool) -> Vec<String> {
    /// Adds to `found` the paths that lead from the folder `dir` through the rest of the name.
    /// `None` when `checks` runs out.
    fn walk(
        dir: &str,
        rest: &[&str],
        exists: &dyn Fn(&str) -> bool,
        checks: &mut usize,
        found: &mut Vec<String>,
    ) -> Option<()> {
        if rest.is_empty() {
            found.push(dir.to_string());
        }
        for n in 1..=rest.len() {
            let name = rest[..n].join("#");
            if name.is_empty() {
                continue;
            }
            *checks = checks.checked_sub(1)?;
            let path = format!(r"{dir}\{name}");
            if exists(&path) {
                walk(&path, &rest[n..], exists, checks, found)?;
            }
        }
        Some(())
    }
    let parts: Vec<&str> = name.split('#').collect();
    let [drive, rest @ ..] = parts.as_slice() else {
        return Vec::new();
    };
    if rest.is_empty() {
        return vec![name.to_string()];
    }
    let (mut checks, mut found) = (MAX_CHECKS, Vec::new());
    match walk(drive, rest, exists, &mut checks, &mut found) {
        None => vec![name.to_string()],
        Some(()) if found.is_empty() => vec![parts.join("\\")],
        Some(()) => found,
    }
}

/// Turns a Windows record into an access, `app` being a name [`record_paths`] gives. A use
/// without end is in progress, unless it started before the computer did (`boot`, Unix seconds):
/// its end was lost when the computer stopped.
#[cfg(windows)]
fn from_consent(
    kind: AccessKind,
    record: &crate::platform::consent::ConsentRecord,
    app: String,
    boot: Option<f64>,
) -> AppAccess {
    let last_start = unix_secs(record.start);
    let since_boot = match (last_start, boot) {
        (Some(start), Some(boot)) => start >= boot - BOOT_TOLERANCE_SECS,
        _ => true,
    };
    AppAccess {
        app,
        kind,
        last_start,
        last_stop: record.stop.and_then(unix_secs),
        in_use: record.stop == Some(0) && since_boot,
    }
}

/// Adds `access`, or keeps the most telling of the two when the application is already there (it
/// can be in the store of the user and in the one of the machine): in progress, then latest.
#[cfg(windows)]
fn merge(found: &mut Vec<AppAccess>, access: AppAccess) {
    let rank = |a: &AppAccess| (a.in_use, a.last_start);
    match found
        .iter_mut()
        .find(|a| a.kind == access.kind && a.app.eq_ignore_ascii_case(&access.app))
    {
        Some(known) if rank(known) < rank(&access) => *known = access,
        Some(_) => {}
        None => found.push(access),
    }
}

/// What the stores of the user and of the machine allow to say about one capability. Even when
/// both are complete, the folder of some packages does not give their name.
#[cfg(windows)]
fn consent_source(stores: &[crate::platform::consent::Reading]) -> Source {
    let found = stores.iter().any(|s| s.records.is_some());
    let refused = stores.iter().any(|s| s.refused);
    match (found, refused) {
        (true, false) => Source::Limited("some_apps_unmatched"),
        (true, true) => Source::Limited("records_partly_refused"),
        (false, true) => Source::Missing("access_denied"),
        (false, false) => Source::Missing("no_access_records"),
    }
}

#[cfg(windows)]
mod imp {
    use std::collections::HashMap;
    use std::io::ErrorKind;

    use super::*;
    use crate::platform::app_roots::is_fixed_drive;
    use crate::platform::consent::{CONSENT_STORE, Hive, Reading, read};
    pub use crate::platform::net_table::connections;

    const CAPABILITIES: [(AccessKind, &str); 3] = [
        (AccessKind::Camera, "webcam"),
        (AccessKind::Microphone, "microphone"),
        (AccessKind::Location, "location"),
    ];

    fn stores(capability: &str) -> [Reading; 2] {
        [Hive::User, Hive::Machine].map(|hive| read(hive, CONSENT_STORE, capability))
    }

    /// Reads the records, and remembers what would be slow or wrong to work out each time.
    #[derive(Default)]
    pub struct Records {
        boot: Option<f64>,
        /// Paths of each recorded name, with the start of the use they were worked out for.
        paths: HashMap<String, (u64, Vec<String>)>,
    }

    impl Records {
        pub fn read(&mut self) -> Option<Vec<AppAccess>> {
            let boot = sysinfo::System::boot_time().ok().map(|t| t as f64);
            self.boot = earliest(self.boot, boot);
            let mut found = None;
            for (kind, name) in CAPABILITIES {
                for records in stores(name).into_iter().filter_map(|s| s.records) {
                    let found = found.get_or_insert_with(Vec::new);
                    for record in &records {
                        for app in self.paths(&record.app, record.start) {
                            merge(found, from_consent(kind, record, app, self.boot));
                        }
                    }
                }
            }
            found
        }

        /// The files are looked at once per use of the application, and not at all on a network
        /// share or a removable disk. A second disk or an external one counts as fixed: it can be
        /// asleep, and the reading then waits for it.
        fn paths(&mut self, name: &str, start: u64) -> Vec<String> {
            if let Some((checked, paths)) = self.paths.get(name)
                && start <= *checked
            {
                return paths.clone();
            }
            let paths = if is_fixed_drive(name) {
                record_paths(name, &may_exist)
            } else {
                vec![name.to_string()]
            };
            self.paths.insert(name.to_string(), (start, paths.clone()));
            paths
        }
    }

    /// Whether there is something at `path`, or something that may not be looked at.
    fn may_exist(path: &str) -> bool {
        match std::fs::symlink_metadata(path) {
            Ok(_) => true,
            Err(e) => !matches!(
                e.kind(),
                ErrorKind::NotFound | ErrorKind::NotADirectory | ErrorKind::InvalidFilename
            ),
        }
    }

    pub fn sources() -> AccessSources {
        let [camera, microphone, location] =
            CAPABILITIES.map(|(_, name)| consent_source(&stores(name)));
        AccessSources {
            connections: if connections().is_some() {
                Source::Complete
            } else {
                Source::Missing("access_denied")
            },
            camera,
            microphone,
            location,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Linux: the devices that are open now

/// An access seen on Linux is forgotten this long after its end (seconds).
#[cfg(any(target_os = "linux", test))]
const REMEMBER_SECS: f64 = 24.0 * 3600.0;

/// Dates the accesses of a system that only tells which ones are in progress.
#[cfg(any(target_os = "linux", test))]
#[derive(Default)]
struct UseTracker {
    records: Vec<AppAccess>,
    /// An access found by the very first reading started at an unknown time.
    started: bool,
}

#[cfg(any(target_os = "linux", test))]
impl UseTracker {
    /// Records the accesses in progress at `now` (Unix seconds).
    fn observe(&mut self, open: &BTreeSet<(String, AccessKind)>, now: f64) -> &[AppAccess] {
        for r in self.records.iter_mut().filter(|r| r.in_use) {
            if !open
                .iter()
                .any(|(app, kind)| *app == r.app && *kind == r.kind)
            {
                r.in_use = false;
                r.last_stop = Some(now);
            }
        }
        for (app, kind) in open {
            let mut records = self.records.iter_mut();
            match records.find(|r| r.app == *app && r.kind == *kind) {
                Some(r) if r.in_use => {}
                Some(r) => {
                    r.in_use = true;
                    r.last_start = Some(now);
                    r.last_stop = None;
                }
                None => self.records.push(AppAccess {
                    app: app.clone(),
                    kind: *kind,
                    last_start: self.started.then_some(now),
                    last_stop: None,
                    in_use: true,
                }),
            }
        }
        self.started = true;
        self.records
            .retain(|r| r.last_stop.is_none_or(|end| now - end < REMEMBER_SECS));
        &self.records
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use crate::platform::open_files::{
        camera_present, connections_readable, exe_of, recording_pids, scan,
    };

    /// What one walk of the open files gives.
    pub struct Walk {
        pub connections: Option<BTreeMap<Pid, u32>>,
        /// Some processes could not be read.
        pub partial: bool,
        pub access: Option<Vec<AppAccess>>,
    }

    pub fn walk(uses: &mut UseTracker) -> Walk {
        let found = scan();
        let recording = recording_pids();
        let measured = recording.is_some() || !found.captures.is_empty() || camera_present();
        // ALSA says who really records; a device that is only open does not tell that.
        let microphones = recording.unwrap_or(found.captures);
        let mut open = BTreeSet::new();
        for (kind, pids) in [
            (AccessKind::Camera, found.cameras),
            (AccessKind::Microphone, microphones),
        ] {
            open.extend(
                pids.into_iter()
                    .filter_map(|pid| Some((exe_of(pid)?, kind))),
            );
        }
        let access = uses.observe(&open, crate::model::now_ts()).to_vec();
        Walk {
            connections: found.connections,
            partial: found.partial,
            access: measured.then_some(access),
        }
    }

    pub fn sources() -> AccessSources {
        linux_sources(
            crate::platform::user::is_elevated(),
            connections_readable(),
            camera_present(),
            recording_pids().is_some(),
        )
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    use super::*;

    pub fn connections() -> Option<BTreeMap<Pid, u32>> {
        None
    }

    #[derive(Default)]
    pub struct Records;

    impl Records {
        pub fn read(&mut self) -> Option<Vec<AppAccess>> {
            None
        }
    }

    pub fn sources() -> AccessSources {
        let missing = Source::Missing("not_supported_on_os");
        AccessSources {
            connections: missing,
            camera: missing,
            microphone: missing,
            location: missing,
        }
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
    fn a_stalled_reading_does_not_stop_the_measure() {
        for secs in [3, 10, 600] {
            assert_eq!(pause(5.0, Duration::from_secs(secs)), 60.0);
        }
    }

    /// Keys of `exe` on a Windows whose only other trusted folder is `D:\WindowsApps`.
    fn on_windows(exe: &str) -> AppKeys {
        AppKeys::windows(exe, r"C:\Windows", |root| {
            root.eq_ignore_ascii_case(r"D:\WindowsApps")
        })
    }

    #[test]
    fn an_application_matches_by_its_full_path() {
        let windows = on_windows(r"C:\Program Files\Réunion\App.exe");
        // Escaped: the French guard rejects a literal accent in a message.
        assert!(windows.matches("c:\\program files\\R\u{c9}UNION\\app.EXE"));
        assert!(!windows.matches("App.exe"));
        assert!(!windows.matches(r"C:\Temp\App.exe"));
        assert!(!windows.matches(""));

        let linux = AppKeys::exact("/usr/bin/cheese");
        assert!(linux.matches("/usr/bin/cheese"));
        assert!(!linux.matches("/usr/bin/Cheese"));
        assert!(!linux.matches("cheese"));
        // Without a path, nothing matches, not even a record without a name.
        assert!(!AppKeys::exact("").matches(""));
    }

    /// A path is compared as it is, `#` included; a record whose files were not checked matches
    /// every program it may be about.
    #[test]
    fn a_path_with_a_hash_sign_matches_its_own_record() {
        let app = on_windows(r"C:\Tools#A\x.exe");
        assert!(app.matches(r"c:\tools#a\X.exe"));
        assert!(!app.matches(r"C:\Tools\A\x.exe"));
        assert!(app.matches("C:#Tools#A#x.exe"));
        let plain = on_windows(r"C:\Tools\A\x.exe");
        assert!(!plain.matches(r"C:\Tools#A\x.exe"));
        assert!(plain.matches("C:#Tools#A#x.exe"));
        assert!(!plain.matches("C:#Tools#A#y.exe"));
        // On Linux, `#` is a character like any other.
        assert!(!AppKeys::exact("/a/b").matches("#a#b"));
    }

    #[test]
    fn the_cost_of_the_first_reading_is_not_counted() {
        let slow = || {
            std::thread::sleep(Duration::from_millis(40));
            Some(())
        };
        let mut paced = Paced::default();
        paced.get(0.0, 5.0, slow);
        assert_eq!(paced.due, 5.0);
        paced.get(5.0, 5.0, slow);
        assert!(paced.due >= 5.0 + 16.0, "{}", paced.due);
    }

    const CAMERA: &str = "Microsoft.WindowsCamera_8wekyb3d8bbwe";
    const CAMERA_FOLDER: &str = "Microsoft.WindowsCamera_2025.1.2.0_arm64__8wekyb3d8bbwe";

    #[test]
    fn a_packaged_application_matches_by_its_folder() {
        for root in [r"C:\Program Files\WindowsApps", r"d:\windowsapps"] {
            let app = on_windows(&format!(r"{root}\{CAMERA_FOLDER}\bin\Camera.exe"));
            assert_eq!(app.package.as_deref(), Some(CAMERA), "{root}");
            assert!(app.matches(&CAMERA.to_uppercase()));
        }
        for exe in [
            format!(r"C:\Program Files\WindowsApps\{CAMERA_FOLDER}"),
            format!(r"C:\Program Files\WindowsApps\{CAMERA}\Camera.exe"),
            format!(r"C:\Program Files\Other\{CAMERA_FOLDER}\Camera.exe"),
        ] {
            assert_eq!(on_windows(&exe).package, None, "{exe}");
        }
        let exact = AppKeys::exact(&format!(r"D:\WindowsApps\{CAMERA_FOLDER}\Camera.exe"));
        assert!(!exact.matches(CAMERA));
    }

    /// Any user may create these folders, and put a program of their own in them.
    #[test]
    fn a_look_alike_folder_gives_no_package() {
        for root in [
            r"C:\WindowsApps",
            r"C:\Temp\WindowsApps",
            r"E:\WindowsApps",
            r"E:\Program Files\WindowsApps",
            r"\\server\share\WindowsApps",
        ] {
            let exe = format!(r"{root}\{CAMERA_FOLDER}\Camera.exe");
            assert_eq!(on_windows(&exe).package, None, "{exe}");
        }
    }

    #[test]
    fn the_packages_of_the_windows_folder_match_too() {
        let settings = on_windows(r"C:\WINDOWS\ImmersiveControlPanel\SystemSettings.exe");
        assert!(settings.matches("windows.immersivecontrolpanel_cw5n1h2txyewy"));
        let search = on_windows(r"c:\windows\SystemApps\Microsoft.Search_cw5n1h2txyewy\S.exe");
        assert!(search.matches("Microsoft.Search_cw5n1h2txyewy"));
        for exe in [
            r"C:\Windows\SystemApps\Microsoft.Search_cw5n1h2txyewy",
            r"C:\Windows\SystemApps\NoPublisher\S.exe",
            r"C:\Windows\Temp\Microsoft.Search_cw5n1h2txyewy\S.exe",
            r"C:\Windows2\SystemApps\Microsoft.Search_cw5n1h2txyewy\S.exe",
            r"D:\Windows\SystemApps\Microsoft.Search_cw5n1h2txyewy\S.exe",
        ] {
            assert_eq!(on_windows(exe).package, None, "{exe}");
        }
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
        assert_eq!(s.camera, Source::Limited("through_video_devices"));
        assert_eq!(s.microphone, Source::Limited("through_sound_server"));
        assert_eq!(s.location, Source::Missing("not_supported_on_os"));

        let s = linux_sources(true, false, false, false);
        assert_eq!(s.connections, Source::Missing("access_denied"));
        assert_eq!(s.camera, Source::Missing("no_device_detected"));
        assert_eq!(s.microphone, Source::Missing("no_device_detected"));
        let root = linux_sources(true, true, true, true);
        assert_eq!(root.connections, Source::Complete);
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
        use crate::platform::consent::{ConsentRecord, Reading};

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
            from_consent(AccessKind::Microphone, &record, r"C:\a\b.exe".into(), boot)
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

        /// The clock was late by an hour when the computer started, then corrected: the start
        /// of the computer, worked out again, would come after the start of the use.
        #[test]
        fn a_clock_correction_does_not_end_a_use_in_progress() {
            let boot = earliest(None, Some(T - 60.0));
            let corrected = earliest(boot, Some(T + 3600.0));
            assert_eq!(corrected, Some(T - 60.0));
            assert!(access(Some(0), corrected).in_use);
            assert_eq!(earliest(corrected, None), corrected);
        }

        const TOOL: &str = "C:#Tools#A#x.exe";

        /// The paths of `name` on a disk that holds `files` and their folders.
        fn paths_on(files: &[&str], name: &str) -> Vec<String> {
            record_paths(name, &|path| {
                files
                    .iter()
                    .any(|f| *f == path || f.starts_with(&format!(r"{path}\")))
            })
        }

        #[test]
        fn a_record_gives_the_path_that_exists() {
            for path in [
                r"C:\Tools\A\x.exe",
                r"C:\Tools#A\x.exe",
                r"C:\Tools\A#x.exe",
                r"C:\Tools#A#x.exe",
            ] {
                assert_eq!(paths_on(&[path], TOOL), [path]);
            }
            let sharp = r"C:\dev\C#\app.exe";
            assert_eq!(paths_on(&[sharp], "C:#dev#C##app.exe"), [sharp]);
            assert_eq!(paths_on(&[], CAMERA), [CAMERA]);
        }

        #[test]
        fn a_record_of_a_removed_program_gives_the_usual_path() {
            assert_eq!(paths_on(&[], TOOL), [r"C:\Tools\A\x.exe"]);
            // A folder that does not lead to the file does not count.
            let other = [r"C:\Tools#A\other.exe"];
            assert_eq!(paths_on(&other, TOOL), [r"C:\Tools\A\x.exe"]);
        }

        /// An empty file next to a program must not hide what this program does.
        #[test]
        fn a_file_made_on_purpose_does_not_hide_a_use() {
            let program = r"C:\Users\me\evil\x.exe";
            let decoy = r"C:\Users\me\evil#x.exe";
            let record = ConsentRecord {
                app: "C:#Users#me#evil#x.exe".into(),
                start: filetime(T),
                stop: Some(0),
            };
            let found: Vec<AppAccess> = paths_on(&[decoy, program], &record.app)
                .into_iter()
                .map(|app| from_consent(AccessKind::Camera, &record, app, None))
                .collect();
            assert_eq!(found.len(), 2);
            for exe in [program, decoy] {
                let mut seen = access_of(&found, exe);
                assert!(seen.next().is_some_and(|a| a.in_use), "{exe}");
                assert!(seen.next().is_none(), "{exe}");
            }
        }

        /// Every reading exists: the files looked at are bounded, and no program is left out.
        #[test]
        fn a_name_full_of_hash_signs_is_bounded_and_hides_nothing() {
            let name = format!("C:#{}x.exe", "a#".repeat(100));
            let checks = std::cell::Cell::new(0);
            let paths = record_paths(&name, &|_| {
                checks.set(checks.get() + 1);
                true
            });
            assert_eq!(checks.get(), MAX_CHECKS);
            assert_eq!(paths, [name.as_str()]);
            let plain = on_windows(&name.replace('#', "\\"));
            assert!(plain.matches(&paths[0]));
        }

        #[test]
        fn an_application_of_both_stores_is_listed_once() {
            let mut found = Vec::new();
            let old = AppAccess {
                last_start: Some(5.0),
                ..record("App")
            };
            let recent = AppAccess {
                last_start: Some(9.0),
                ..record("app")
            };
            let in_use = AppAccess {
                last_start: Some(7.0),
                in_use: true,
                ..record("APP")
            };
            merge(&mut found, old.clone());
            merge(&mut found, recent.clone());
            assert_eq!(found, std::slice::from_ref(&recent));
            merge(&mut found, old);
            assert_eq!(found, std::slice::from_ref(&recent));
            merge(&mut found, in_use.clone());
            merge(&mut found, recent);
            assert_eq!(found, [in_use]);
            let microphone = AppAccess {
                kind: AccessKind::Microphone,
                ..record("app")
            };
            merge(&mut found, microphone);
            assert_eq!(found.len(), 2);
        }

        #[test]
        fn a_refused_store_is_told() {
            let store = |found: bool, refused| Reading {
                records: found.then(Vec::new),
                refused,
            };
            let source = |user, machine| consent_source(&[user, machine]);
            let complete = source(store(true, false), store(false, false));
            assert_eq!(complete, Source::Limited("some_apps_unmatched"));
            let partly = Source::Limited("records_partly_refused");
            assert_eq!(source(store(true, false), store(false, true)), partly);
            assert_eq!(source(store(true, true), store(true, false)), partly);
            assert_eq!(
                source(store(false, true), store(false, false)),
                Source::Missing("access_denied")
            );
            assert_eq!(
                source(store(false, false), store(false, false)),
                Source::Missing("no_access_records")
            );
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
            let start = Instant::now();
            let mut reader = imp::Records::default();
            let records = reader.read().expect("records");
            let names = records.iter().filter(|a| a.app.contains('#')).count();
            println!(
                "first access reading: {:?}, {names} with a `#`",
                start.elapsed()
            );
            let reader = std::cell::RefCell::new(reader);
            time("access (records)", &|| {
                reader.borrow_mut().read().expect("records").len()
            });
            let in_use = records.iter().filter(|a| a.in_use).count();
            println!("in use now: {in_use}; sources: {:?}", sources());
        }
    }
}
