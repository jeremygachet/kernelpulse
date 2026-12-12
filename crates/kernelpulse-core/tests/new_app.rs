//! Tests of the new-application alert (M4) and of the impersonation check (R2).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, anyhow};
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::config::Os;
use kernelpulse_core::history::known_exe::{ExeProbe, ExeWatcher, Observation};
use kernelpulse_core::history::store::Store;
use kernelpulse_core::identity::{
    AppIdentity, CatalogMatch, Impersonation, Signature, catalog_check,
};
use kernelpulse_core::model::{ProcInfo, ProcState};

const SVCHOST: &str = "svchost.exe";
const TEMP_SVCHOST: &str = "C:\\Users\\bob\\AppData\\Local\\Temp\\svchost.exe";
const REAL_SVCHOST: &str = "C:\\Windows\\System32\\svchost.exe";

/// Probe that counts its calls and answers from a script.
struct ScriptedProbe {
    identify_calls: AtomicUsize,
    hash_calls: AtomicUsize,
    signature: Mutex<Signature>,
    impersonation: Mutex<Option<Impersonation>>,
    hashes: Mutex<HashMap<PathBuf, String>>,
}

impl ScriptedProbe {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            identify_calls: AtomicUsize::new(0),
            hash_calls: AtomicUsize::new(0),
            signature: Mutex::new(Signature::Packaged {
                manager: "dpkg".into(),
            }),
            impersonation: Mutex::new(None),
            hashes: Mutex::new(HashMap::new()),
        })
    }

    fn set_hash(&self, path: &Path, hash: &str) {
        self.hashes
            .lock()
            .unwrap()
            .insert(path.to_path_buf(), hash.to_string());
    }

    fn set_signature(&self, signature: Signature) {
        *self.signature.lock().unwrap() = signature;
    }

    fn hash_calls(&self) -> usize {
        self.hash_calls.load(Ordering::SeqCst)
    }

    fn identify_calls(&self) -> usize {
        self.identify_calls.load(Ordering::SeqCst)
    }
}

impl ExeProbe for ScriptedProbe {
    fn identify(&self, exe: &Path) -> AppIdentity {
        self.identify_calls.fetch_add(1, Ordering::SeqCst);
        AppIdentity {
            display_name: exe.display().to_string(),
            publisher: None,
            signature: self.signature.lock().unwrap().clone(),
            description: None,
            icon_key: None,
            package: None,
            impersonation: self.impersonation.lock().unwrap().clone(),
        }
    }

    fn sha256(&self, exe: &Path) -> Result<String> {
        self.hash_calls.fetch_add(1, Ordering::SeqCst);
        self.hashes
            .lock()
            .unwrap()
            .get(exe)
            .cloned()
            .ok_or_else(|| anyhow!("no scripted hash"))
    }
}

fn proc(pid: u32, name: &str, exe: &str) -> ProcInfo {
    ProcInfo {
        pid,
        ppid: None,
        name: name.to_string(),
        exe: Some(exe.to_string()),
        cmd: Vec::new(),
        user: None,
        state: ProcState::Running,
        cpu: 0.0,
        mem: 0,
        vmem: 0,
        threads: None,
        read_bps: 0.0,
        write_bps: 0.0,
        start_time: u64::from(pid),
        run_time: 0,
        nice: None,
    }
}

struct Fixture {
    dir: tempfile::TempDir,
    store: Store,
    probe: Arc<ScriptedProbe>,
    watcher: ExeWatcher,
}

fn fixture(os: Os) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("history.sqlite3")).unwrap();
    let probe = ScriptedProbe::new();
    let watcher = ExeWatcher::new(probe.clone(), os);
    Fixture {
        dir,
        store,
        probe,
        watcher,
    }
}

impl Fixture {
    fn observe(&mut self, procs: &[ProcInfo], now: f64) -> Vec<Anomaly> {
        self.watcher.observe(&self.store, procs, now).unwrap()
    }

    /// Steps the hasher at `now` until the job it started has been collected.
    fn settle(&mut self, now: f64) -> Vec<Anomaly> {
        let mut out = Vec::new();
        for _ in 0..500 {
            out.extend(self.watcher.hash_step(&self.store, now).unwrap());
            if !self.watcher.hashing_in_flight() {
                return out;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the hash worker did not answer");
    }

    /// The first collection.
    fn baseline(&mut self, procs: &[ProcInfo]) -> Vec<Anomaly> {
        self.observe(procs, 1000.0)
    }
}

fn kinds(anomalies: &[Anomaly]) -> Vec<AnomalyKind> {
    anomalies.iter().map(|a| a.kind).collect()
}

#[test]
fn first_run_baseline_raises_no_alert() {
    let mut f = fixture(Os::Linux);
    let procs = [
        proc(1, "alpha", "/opt/alpha/alpha"),
        proc(2, "beta", "/opt/beta/beta"),
    ];
    assert!(f.baseline(&procs).is_empty());
    assert_eq!(
        f.probe.identify_calls(),
        0,
        "no identity work in the baseline"
    );
}

#[test]
fn baseline_does_not_hash_inline() {
    let mut f = fixture(Os::Linux);
    let procs: Vec<ProcInfo> = (1..=50)
        .map(|i| proc(i, "tool", &format!("/opt/tools/tool{i}")))
        .collect();
    f.baseline(&procs);
    assert_eq!(f.probe.hash_calls(), 0);
}

#[test]
fn new_executable_raises_one_alert() {
    let mut f = fixture(Os::Linux);
    f.baseline(&[proc(1, "alpha", "/opt/alpha/alpha")]);
    let fresh = f.observe(
        &[
            proc(1, "alpha", "/opt/alpha/alpha"),
            proc(7, "gamma", "/opt/gamma/gamma"),
        ],
        1010.0,
    );
    assert_eq!(kinds(&fresh), vec![AnomalyKind::NewApplication]);
    assert_eq!(fresh[0].pid, 7);
    assert_eq!(fresh[0].name, "gamma");
    assert_eq!(fresh[0].severity, Severity::Info);
}

#[test]
fn same_executable_second_time_no_alert() {
    let mut f = fixture(Os::Linux);
    f.baseline(&[proc(1, "alpha", "/opt/alpha/alpha")]);
    let gamma = [proc(7, "gamma", "/opt/gamma/gamma")];
    assert_eq!(f.observe(&gamma, 1010.0).len(), 1);
    assert!(f.observe(&gamma, 1020.0).is_empty(), "same process again");
    // Another instance of the same executable (new pid) is not new either.
    assert!(
        f.observe(&[proc(8, "gamma", "/opt/gamma/gamma")], 1030.0)
            .is_empty()
    );
}

#[test]
fn unsigned_new_app_is_warning() {
    let mut f = fixture(Os::Linux);
    f.baseline(&[]);
    f.probe.set_signature(Signature::Unsigned);
    let fresh = f.observe(&[proc(7, "gamma", "/opt/gamma/gamma")], 1010.0);
    assert_eq!(kinds(&fresh), vec![AnomalyKind::NewApplication]);
    assert_eq!(fresh[0].severity, Severity::Warning);
    assert_eq!(
        f.probe.identify_calls(),
        1,
        "identity only for an appearance"
    );
}

#[test]
fn touched_binary_with_same_hash_raises_no_alert() {
    let mut f = fixture(Os::Linux);
    let exe = f.dir.path().join("tool");
    std::fs::write(&exe, b"same bytes").unwrap();
    let exe_text = exe.to_string_lossy().to_string();
    f.probe.set_hash(&exe, "h1");
    f.baseline(&[proc(1, "tool", &exe_text)]);
    assert!(f.settle(2000.0).is_empty());
    assert_eq!(f.probe.hash_calls(), 1);

    // Same content, new modification time.
    let file = std::fs::OpenOptions::new().write(true).open(&exe).unwrap();
    file.set_modified(std::time::SystemTime::now() + Duration::from_secs(3600))
        .unwrap();
    drop(file);
    assert!(f.observe(&[proc(2, "tool", &exe_text)], 3000.0).is_empty());
    assert!(
        f.settle(4000.0).is_empty(),
        "same hash once computed: no alert"
    );
    assert_eq!(f.probe.hash_calls(), 2);
}

#[test]
fn modified_binary_same_path_is_new() {
    let mut f = fixture(Os::Linux);
    let exe = f.dir.path().join("tool");
    std::fs::write(&exe, b"version one").unwrap();
    let exe_text = exe.to_string_lossy().to_string();
    f.probe.set_hash(&exe, "h1");
    f.baseline(&[proc(1, "tool", &exe_text)]);
    assert!(f.settle(2000.0).is_empty());

    std::fs::write(&exe, b"version two, longer").unwrap();
    f.probe.set_hash(&exe, "h2");
    assert!(
        f.observe(&[proc(2, "tool", &exe_text)], 3000.0).is_empty(),
        "no hash yet: nothing to compare"
    );
    let fresh = f.settle(4000.0);
    assert_eq!(kinds(&fresh), vec![AnomalyKind::NewApplication]);
    assert_eq!(fresh[0].name, "tool");
    assert_eq!(fresh[0].pid, 2);
}

#[test]
fn hashing_is_rate_limited() {
    let mut f = fixture(Os::Linux);
    let procs: Vec<ProcInfo> = (1..=3)
        .map(|i| proc(i, "tool", &format!("/opt/tools/tool{i}")))
        .collect();
    for p in &procs {
        f.probe.set_hash(Path::new(p.exe.as_deref().unwrap()), "h");
    }
    f.baseline(&procs);

    f.settle(0.0);
    assert_eq!(f.probe.hash_calls(), 1);
    f.settle(5.0);
    f.settle(9.9);
    assert_eq!(f.probe.hash_calls(), 1, "one file per 10 s window");
    f.settle(10.0);
    assert_eq!(f.probe.hash_calls(), 2);
    f.settle(19.0);
    assert_eq!(f.probe.hash_calls(), 2);
    f.settle(20.0);
    assert_eq!(f.probe.hash_calls(), 3);
    f.settle(30.0);
    assert_eq!(f.probe.hash_calls(), 3, "nothing left to hash");
}

#[test]
fn impersonation_raises_critical_anomaly() {
    let mut f = fixture(Os::Windows);
    f.baseline(&[]);
    let fresh = f.observe(&[proc(9, SVCHOST, TEMP_SVCHOST)], 1010.0);
    assert_eq!(kinds(&fresh), vec![AnomalyKind::Impersonation]);
    assert_eq!(fresh[0].severity, Severity::Critical);
    assert_eq!(fresh[0].name, SVCHOST);
    assert_eq!(fresh[0].pid, 9);
    assert!(
        fresh[0].message.contains(SVCHOST),
        "names what it claims to be"
    );
    assert!(
        fresh[0].message.to_lowercase().contains("antivirus"),
        "proposes a scan, gives no verdict"
    );
}

#[test]
fn impersonation_raised_even_during_baseline() {
    let mut f = fixture(Os::Windows);
    let fresh = f.baseline(&[
        proc(9, SVCHOST, TEMP_SVCHOST),
        proc(1, "x.exe", "C:\\x\\x.exe"),
    ]);
    assert_eq!(
        kinds(&fresh),
        vec![AnomalyKind::Impersonation],
        "no novelty alert for x.exe, but the impersonation is raised"
    );
    assert_eq!(f.probe.identify_calls(), 0);
    assert_eq!(f.probe.hash_calls(), 0);
}

#[test]
fn unexpected_signer_after_baseline_is_impersonation() {
    let mut f = fixture(Os::Windows);
    f.baseline(&[]);
    *f.probe.impersonation.lock().unwrap() = Some(Impersonation {
        claimed: SVCHOST.into(),
    });
    let fresh = f.observe(&[proc(9, SVCHOST, REAL_SVCHOST)], 1010.0);
    assert_eq!(kinds(&fresh), vec![AnomalyKind::Impersonation]);
    assert_eq!(fresh[0].severity, Severity::Critical);
}

#[test]
fn genuine_system_binary_raises_nothing() {
    let signer = Signature::Verified {
        signer: "Microsoft Windows".into(),
    };
    let mut f = fixture(Os::Windows);
    f.probe.set_signature(signer.clone());
    assert!(f.baseline(&[proc(4, SVCHOST, REAL_SVCHOST)]).is_empty());

    // Appearing after the baseline: the identity is checked and finds nothing wrong.
    let mut g = fixture(Os::Windows);
    g.baseline(&[]);
    g.probe.set_signature(signer);
    let fresh = g.observe(&[proc(4, SVCHOST, REAL_SVCHOST)], 1010.0);
    assert!(fresh.iter().all(|a| a.kind != AnomalyKind::Impersonation));
}

#[test]
fn impersonation_check_does_no_io() {
    // Neither file exists: the verdict comes from the names and paths alone.
    match catalog_check(SVCHOST, Path::new(TEMP_SVCHOST), Os::Windows) {
        CatalogMatch::WrongPath { claimed } => assert_eq!(claimed, SVCHOST),
        other => panic!("unexpected {other:?}"),
    }
    assert!(matches!(
        catalog_check(SVCHOST, Path::new(REAL_SVCHOST), Os::Windows),
        CatalogMatch::Genuine(_)
    ));
}

#[test]
fn observe_executable_reports_new_known_changed() {
    let f = fixture(Os::Linux);
    let p = Path::new("/opt/a/a");
    let observe = |size, mtime, now| {
        f.store
            .observe_executable(p, "a", size, mtime, now)
            .unwrap()
    };
    assert_eq!(observe(10, 1.0, 5.0), Observation::New);
    assert_eq!(observe(10, 1.0, 6.0), Observation::Known);
    assert_eq!(observe(11, 1.0, 7.0), Observation::Changed);
    assert_eq!(observe(11, 2.0, 8.0), Observation::Changed);
    assert_eq!(observe(11, 2.0, 9.0), Observation::Known);
}

// ------------------------------------------------- failing writes (CR05)

impl Fixture {
    /// Makes the database refuse some writes, the way a lock held past the busy timeout does.
    fn sabotage(&self, trigger_sql: &str) {
        let conn = rusqlite::Connection::open(self.dir.path().join("history.sqlite3")).unwrap();
        conn.execute_batch(trigger_sql).unwrap();
    }

    fn repair(&self) {
        let conn = rusqlite::Connection::open(self.dir.path().join("history.sqlite3")).unwrap();
        conn.execute_batch("DROP TRIGGER IF EXISTS sabotage")
            .unwrap();
    }
}

const REFUSE_GAMMA_INSERT: &str = "CREATE TRIGGER sabotage BEFORE INSERT ON known_executables
     WHEN NEW.name = 'gamma' BEGIN SELECT RAISE(ABORT, 'database is locked'); END";

#[test]
fn failed_registration_is_retried_and_alerts_later() {
    let mut f = fixture(Os::Linux);
    f.baseline(&[proc(1, "alpha", "/opt/alpha/alpha")]);
    f.sabotage(REFUSE_GAMMA_INSERT);
    let procs = [
        proc(1, "alpha", "/opt/alpha/alpha"),
        proc(6, "beta", "/opt/beta/beta"),
        proc(7, "gamma", "/opt/gamma/gamma"),
    ];
    // One process cannot be registered: the others are still reported.
    let first = f
        .watcher
        .observe(&f.store, &procs, 1010.0)
        .expect("a failed registration must not drop the other processes");
    assert_eq!(kinds(&first), vec![AnomalyKind::NewApplication]);
    assert_eq!(first[0].name, "beta");
    // The store works again: the same running process is looked at again and reported.
    f.repair();
    let second = f.observe(&procs, 1020.0);
    assert_eq!(kinds(&second), vec![AnomalyKind::NewApplication]);
    assert_eq!(second[0].name, "gamma");
}

#[test]
fn failed_publisher_write_does_not_lose_the_alert() {
    let mut f = fixture(Os::Linux);
    f.baseline(&[proc(1, "alpha", "/opt/alpha/alpha")]);
    f.sabotage(
        "CREATE TRIGGER sabotage BEFORE UPDATE OF publisher ON known_executables
         BEGIN SELECT RAISE(ABORT, 'database is locked'); END",
    );
    f.probe.set_signature(Signature::Verified {
        signer: "Acme".into(),
    });
    let out = f
        .watcher
        .observe(&f.store, &[proc(7, "gamma", "/opt/gamma/gamma")], 1010.0)
        .expect("the publisher is display-only: failing to store it is not an error");
    assert_eq!(kinds(&out), vec![AnomalyKind::NewApplication]);
}

#[test]
fn failed_baseline_registration_does_not_end_the_baseline() {
    let mut f = fixture(Os::Linux);
    // Create the table, then refuse gamma during the very first collection.
    f.store
        .observe_executable(Path::new("/opt/x/x"), "x", 1, 1.0, 1.0)
        .unwrap();
    f.sabotage(REFUSE_GAMMA_INSERT);
    let procs = [
        proc(1, "alpha", "/opt/alpha/alpha"),
        proc(7, "gamma", "/opt/gamma/gamma"),
    ];
    let _ = f.watcher.observe(&f.store, &procs, 1000.0);
    f.repair();
    // Still the baseline: the program that was already running is registered without an alert.
    assert!(f.observe(&procs, 1010.0).is_empty());
    assert_eq!(
        kinds(&f.observe(&[proc(9, "delta", "/opt/delta/delta")], 1020.0)),
        vec![AnomalyKind::NewApplication]
    );
}
