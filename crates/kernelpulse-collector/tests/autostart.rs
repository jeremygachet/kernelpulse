//! T11: safe autostart installation and hash verification.

use std::fs;
use std::path::{Path, PathBuf};

use kernelpulse_collector::autostart::{
    Autostart, AutostartError, LocationPolicy, Verification, run_value, startup_warnings,
};
use kernelpulse_core::config::AutostartRecord;
use sha2::{Digest, Sha256};

/// Sandbox: a fake binary in a "safe" folder, a config dir, a desktop-entry dir, and a
/// "temp" folder that the injected policy declares dangerous.
struct Fixture {
    _root: tempfile::TempDir,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    safe: PathBuf,
    bad: PathBuf,
    config: PathBuf,
    desktop: PathBuf,
    exe: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().expect("tempdir");
        let base = root.path().canonicalize().expect("canonicalize");
        let safe = base.join("safe");
        let bad = base.join("tmpzone");
        let config = base.join("config");
        let desktop = base.join("autostart");
        for d in [&safe, &bad, &config, &desktop] {
            fs::create_dir_all(d).expect("mkdir");
        }
        let exe = safe.join("kernelpulse-collector");
        fs::write(&exe, b"fake binary v1").expect("write exe");
        Self {
            _root: root,
            safe,
            bad,
            config,
            desktop,
            exe,
        }
    }

    fn policy(&self) -> LocationPolicy {
        LocationPolicy {
            temp_dirs: vec![self.bad.clone()],
            download_dirs: vec![],
        }
    }

    fn autostart_for(&self, exe: &Path) -> Autostart {
        Autostart::new(self.config.clone(), exe.to_path_buf(), self.policy())
            .with_desktop_dir(self.desktop.clone())
    }

    fn autostart(&self) -> Autostart {
        self.autostart_for(&self.exe)
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    fn desktop_file(&self) -> PathBuf {
        self.desktop.join("kernelpulse-collector.desktop")
    }

    fn written_files(&self) -> usize {
        fs::read_dir(&self.config).unwrap().count() + fs::read_dir(&self.desktop).unwrap().count()
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn exec_line(path: &Path) -> String {
    fs::read_to_string(path)
        .expect("read desktop file")
        .lines()
        .find(|l| l.starts_with("Exec="))
        .expect("Exec line")
        .to_string()
}

#[cfg(target_os = "linux")]
#[test]
fn install_creates_desktop_entry() {
    let f = Fixture::new();
    f.autostart().install().expect("install");
    assert!(f.desktop_file().exists());
    let line = exec_line(&f.desktop_file());
    assert_eq!(line, format!("Exec=\"{}\"", f.exe.display()));
}

#[cfg(target_os = "linux")]
#[test]
fn uninstall_removes_entry() {
    let f = Fixture::new();
    let a = f.autostart();
    a.install().expect("install");
    assert!(AutostartRecord::path(&f.config).exists());
    a.uninstall().expect("uninstall");
    assert!(!f.desktop_file().exists());
    assert!(!AutostartRecord::path(&f.config).exists());
    // Uninstalling again is not an error.
    a.uninstall().expect("second uninstall");
}

/// The entry goes to the injected folder on every system: on Windows these tests must never reach
/// the real `Run` key, which belongs to the collector installed on the machine.
#[test]
fn the_entry_goes_to_the_injected_folder() {
    let f = Fixture::new();
    let entries = || fs::read_dir(&f.desktop).unwrap().count();
    f.autostart().install().expect("install");
    assert_eq!(entries(), 1);
    f.autostart().uninstall().expect("uninstall");
    assert_eq!(entries(), 0);
}

#[test]
fn status_reports_state() {
    let f = Fixture::new();
    let a = f.autostart();
    assert!(!a.is_installed());
    assert_eq!(a.verify(), Verification::NotInstalled);
    a.install().expect("install");
    assert!(a.is_installed());
    assert_eq!(a.verify(), Verification::Ok);
    a.uninstall().expect("uninstall");
    assert!(!a.is_installed());
}

#[cfg(target_os = "linux")]
#[test]
fn install_is_idempotent() {
    let f = Fixture::new();
    let a = f.autostart();
    a.install().expect("first");
    let first = fs::read_to_string(f.desktop_file()).unwrap();
    let record = fs::read_to_string(AutostartRecord::path(&f.config)).unwrap();
    a.install().expect("second");
    assert_eq!(first, fs::read_to_string(f.desktop_file()).unwrap());
    assert_eq!(
        record,
        fs::read_to_string(AutostartRecord::path(&f.config)).unwrap()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn install_works_with_non_ascii_path() {
    let f = Fixture::new();
    let dir = f.safe.join("élodie");
    fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("kernelpulse-collector");
    fs::write(&exe, b"fake").unwrap();
    f.autostart_for(&exe).install().expect("install");
    let line = exec_line(&f.desktop_file());
    assert!(line.contains("élodie"), "{line}");
    assert_eq!(line, format!("Exec=\"{}\"", exe.display()));
}

#[test]
fn refuses_autostart_from_temp_dir() {
    let f = Fixture::new();
    let exe = f.bad.join("kernelpulse-collector");
    fs::write(&exe, b"fake").unwrap();
    let err = f.autostart_for(&exe).install().expect_err("must refuse");
    assert!(
        matches!(err, AutostartError::UnsafeLocation { .. }),
        "{err:?}"
    );
    assert_eq!(f.written_files(), 0, "nothing may be written");
}

#[cfg(unix)]
#[test]
fn refuses_autostart_through_symlink_into_temp_dir() {
    let f = Fixture::new();
    let real = f.bad.join("kernelpulse-collector");
    fs::write(&real, b"fake").unwrap();
    let link = f.safe.join("link-to-collector");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let err = f.autostart_for(&link).install().expect_err("must refuse");
    assert!(
        matches!(err, AutostartError::UnsafeLocation { .. }),
        "{err:?}"
    );
    assert_eq!(f.written_files(), 0);
}

#[cfg(unix)]
#[test]
fn refuses_world_writable_dir() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    let dir = f.safe.join("shared");
    fs::create_dir_all(&dir).unwrap();
    let exe = dir.join("kernelpulse-collector");
    fs::write(&exe, b"fake").unwrap();

    fs::set_permissions(&dir, fs::Permissions::from_mode(0o777)).unwrap();
    let err = f.autostart_for(&exe).install().expect_err("must refuse");
    assert!(
        matches!(err, AutostartError::UnsafeLocation { .. }),
        "{err:?}"
    );
    assert_eq!(f.written_files(), 0);

    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    f.autostart_for(&exe).install().expect("755 accepted");
}

#[test]
fn run_value_path_is_quoted() {
    let exe = Path::new(r"C:\Program Files\KernelPulse é\kernelpulse-collector.exe");
    let v = run_value(exe);
    assert_eq!(
        v,
        r#""C:\Program Files\KernelPulse é\kernelpulse-collector.exe""#
    );
    let inner = &v[1..v.len() - 1];
    assert!(!inner.contains('"'));
    // A quote inside the path must be escaped, never left bare.
    let odd = run_value(Path::new(r#"/weird "name"/x"#));
    let inner = &odd[1..odd.len() - 1];
    assert!(!inner.replace("\\\"", "").contains('"'), "{odd}");
}

#[test]
fn install_records_sha256() {
    let f = Fixture::new();
    f.autostart().install().expect("install");
    let json = fs::read_to_string(AutostartRecord::path(&f.config)).unwrap();
    let record: AutostartRecord = serde_json::from_str(&json).unwrap();
    let expected: String = Sha256::digest(b"fake binary v1")
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(record.sha256, expected);
    assert_eq!(record.exe, f.exe);
}

#[test]
fn hash_change_is_reported() {
    let f = Fixture::new();
    let a = f.autostart();
    a.install().expect("install");
    assert!(startup_warnings(&a.verify()).is_empty());
    fs::write(&f.exe, b"tampered").unwrap();
    let v = a.verify();
    assert!(matches!(v, Verification::HashChanged { .. }), "{v:?}");
    assert_eq!(
        startup_warnings(&v),
        vec!["autostart_hash_changed".to_string()]
    );
    a.install().expect("reinstall after legitimate update");
    assert_eq!(a.verify(), Verification::Ok);
    assert!(startup_warnings(&a.verify()).is_empty());
}

#[test]
fn missing_exe_is_reported() {
    let f = Fixture::new();
    let a = f.autostart();
    a.install().expect("install");
    fs::remove_file(&f.exe).unwrap();
    let v = a.verify();
    assert_eq!(v, Verification::ExeMissing);
    assert_eq!(
        startup_warnings(&v),
        vec!["autostart_exe_missing".to_string()]
    );
}

/// CR23: an entry without a valid record means that tamper detection is off: say so.
#[cfg(target_os = "linux")]
#[test]
fn entry_without_record_is_reported() {
    let f = Fixture::new();
    let a = f.autostart();
    a.install().expect("install");

    fs::remove_file(AutostartRecord::path(&f.config)).unwrap();
    let v = a.verify();
    assert_eq!(v, Verification::RecordMissing, "record deleted");
    assert_eq!(
        startup_warnings(&v),
        vec!["autostart_record_missing".to_string()]
    );

    fs::write(AutostartRecord::path(&f.config), b"{ not json").unwrap();
    assert_eq!(a.verify(), Verification::RecordMissing, "record corrupted");

    a.install().expect("reinstall repairs the record");
    assert_eq!(a.verify(), Verification::Ok);
}

/// CR23: the record is written before the entry, so a failure never leaves an entry that
/// nothing verifies.
#[cfg(target_os = "linux")]
#[test]
fn failed_record_write_leaves_no_entry() {
    let f = Fixture::new();
    // The configuration directory cannot be created under an ordinary file.
    let blocker = f.config.join("plain-file");
    fs::write(&blocker, b"x").unwrap();
    let a = Autostart::new(blocker.join("config"), f.exe.clone(), f.policy())
        .with_desktop_dir(f.desktop.clone());
    assert!(a.install().is_err(), "the record cannot be written");
    assert!(
        !f.desktop_file().exists(),
        "no entry may exist without its record"
    );
    assert!(!a.is_installed());
}

/// After an update the new hash is recorded, and nothing else: an entry that the user switched
/// off or removed must not come back.
#[test]
fn refresh_records_the_new_hash_and_leaves_the_entry_alone() {
    let f = Fixture::new();
    let a = f.autostart();
    a.install().expect("install");
    let entry = fs::read_dir(&f.desktop)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::write(&entry, b"switched off by the user").unwrap();
    fs::write(&f.exe, b"fake binary v2").unwrap();
    assert!(matches!(a.verify(), Verification::HashChanged { .. }));
    assert!(a.refresh().expect("refresh"));
    assert_eq!(a.verify(), Verification::Ok);
    assert_eq!(fs::read(&entry).unwrap(), b"switched off by the user");

    fs::remove_file(&entry).unwrap();
    assert!(a.refresh().expect("refresh without an entry"));
    assert!(!entry.exists());
}

#[test]
fn refresh_does_nothing_for_a_program_that_is_not_registered() {
    let f = Fixture::new();
    assert!(!f.autostart().refresh().expect("nothing registered"));
    assert_eq!(f.written_files(), 0);

    let other = f.safe.join("other-collector");
    fs::write(&other, b"another copy").unwrap();
    f.autostart_for(&other).install().expect("install");
    let record = fs::read(AutostartRecord::path(&f.config)).unwrap();
    assert!(!f.autostart().refresh().expect("another copy registered"));
    assert_eq!(fs::read(AutostartRecord::path(&f.config)).unwrap(), record);
}

/// An update that cannot be finished puts the old program back: its recorded hash must be there.
#[test]
fn failed_entry_write_keeps_the_previous_record() {
    let f = Fixture::new();
    let blocker = f.config.join("plain-file");
    fs::write(&blocker, b"x").unwrap();
    let broken = f.autostart().with_desktop_dir(blocker.join("entries"));
    assert!(broken.install().is_err());
    assert!(!AutostartRecord::path(&f.config).exists());

    f.autostart().install().expect("install");
    let record = fs::read(AutostartRecord::path(&f.config)).unwrap();
    fs::write(&f.exe, b"fake binary v2").unwrap();
    assert!(broken.install().is_err());
    assert_eq!(fs::read(AutostartRecord::path(&f.config)).unwrap(), record);
}
