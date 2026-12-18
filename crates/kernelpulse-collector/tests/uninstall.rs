//! `--uninstall [--purge-data]`: what is removed, what is kept, and what is refused. Everything
//! is injected: temporary folders, a stand-in for the autostart entry and for the keyring.

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};

use kernelpulse_collector::autostart::{Autostart, LocationPolicy};
use kernelpulse_collector::cli::{Parsed, parse};
use kernelpulse_collector::lock::InstanceLock;
use kernelpulse_collector::uninstall::{
    Outcome, OwnFolder, Step, Uninstaller, delete_keys_with, own_folders,
};

/// A fake user profile: `base/kernelpulse` is the folder of the application, `base/other` is not.
struct Fixture {
    _root: tempfile::TempDir,
    base: PathBuf,
    entry_dir: PathBuf,
    exe: PathBuf,
    keys_deleted: Cell<u32>,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().expect("tempdir");
        let base = root.path().join("Profil \u{e9}l\u{e8}ve");
        let entry_dir = root.path().join("entries");
        let programs = root.path().join("programs");
        for dir in [&base.join("other"), &entry_dir, &programs] {
            fs::create_dir_all(dir).expect("mkdir");
        }
        fs::write(base.join("other").join("precious.txt"), b"keep").unwrap();
        let exe = programs.join("kernelpulse-collector");
        fs::write(&exe, b"fake binary").unwrap();
        let f = Self {
            _root: root,
            base,
            entry_dir,
            exe,
            keys_deleted: Cell::new(0),
        };
        fs::create_dir_all(f.config()).unwrap();
        fs::create_dir_all(f.data()).unwrap();
        fs::write(f.config().join("settings.json"), b"{}").unwrap();
        fs::write(f.data().join("history.sqlite3"), b"rows").unwrap();
        f.autostart().install().expect("install the autostart");
        f
    }

    fn own(&self) -> PathBuf {
        self.base.join("kernelpulse")
    }

    fn config(&self) -> PathBuf {
        self.own().join("config")
    }

    fn data(&self) -> PathBuf {
        self.own().join("data")
    }

    fn autostart(&self) -> Autostart {
        Autostart::new(self.config(), self.exe.clone(), LocationPolicy::default())
            .with_desktop_dir(self.entry_dir.clone())
    }

    fn entries(&self) -> usize {
        fs::read_dir(&self.entry_dir).unwrap().count()
    }

    fn run(&self, purge_data: bool) -> Vec<Step> {
        self.run_on(Ok(vec![OwnFolder::new(self.base.clone())]), purge_data)
    }

    fn run_on(&self, folders: Result<Vec<OwnFolder>, String>, purge_data: bool) -> Vec<Step> {
        Uninstaller {
            autostart: self.autostart(),
            folders,
            lock_dir: self.data(),
            delete_keys: &|| {
                self.keys_deleted.set(self.keys_deleted.get() + 1);
                Ok(())
            },
        }
        .run(purge_data)
    }
}

fn failures(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .filter(|s| matches!(s.outcome, Outcome::Failed(_)))
        .map(ToString::to_string)
        .collect()
}

/// A folder link that needs no privilege: a junction on Windows, a symbolic link elsewhere.
fn link_folder(link: &Path, target: &Path) {
    #[cfg(windows)]
    {
        let out = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .expect("run mklink");
        assert!(out.status.success(), "{out:?}");
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).expect("symlink");
}

#[test]
fn data_and_keys_are_kept_by_default() {
    let f = Fixture::new();
    let steps = f.run(false);
    assert!(failures(&steps).is_empty(), "{steps:?}");
    assert_eq!(f.entries(), 0, "the autostart entry is gone");
    assert!(
        !f.config().join("autostart.json").exists(),
        "so is its hash"
    );
    assert!(f.config().join("settings.json").exists());
    assert!(f.data().join("history.sqlite3").exists());
    assert_eq!(f.keys_deleted.get(), 0);
    assert!(
        steps.iter().any(|s| s.outcome == Outcome::Kept),
        "the output says that the data stays: {steps:?}"
    );
    // Uninstalling again is not an error.
    assert!(failures(&f.run(false)).is_empty());
}

#[test]
fn purge_removes_history_settings_and_keys_and_nothing_else() {
    let f = Fixture::new();
    let steps = f.run(true);
    assert!(failures(&steps).is_empty(), "{steps:?}");
    assert_eq!(f.entries(), 0);
    assert!(!f.own().exists());
    assert_eq!(f.keys_deleted.get(), 1);
    assert!(f.base.join("other").join("precious.txt").exists());
    // Nothing left to remove is not an error either.
    assert!(failures(&f.run(true)).is_empty());
}

#[test]
fn purge_refuses_an_application_folder_that_is_a_link() {
    let f = Fixture::new();
    fs::remove_dir_all(f.own()).unwrap();
    let target = f.base.join("other");
    link_folder(&f.own(), &target);
    let steps = f.run(true);
    assert_eq!(failures(&steps).len(), 1, "{steps:?}");
    assert!(target.join("precious.txt").exists());
    assert!(f.own().exists(), "the link itself is left alone");
}

#[test]
fn purge_does_not_follow_a_link_inside_the_folder() {
    let f = Fixture::new();
    let target = f.base.join("other");
    link_folder(&f.data().join("archive"), &target);
    let steps = f.run(true);
    assert!(failures(&steps).is_empty(), "{steps:?}");
    assert!(!f.own().exists());
    assert!(target.join("precious.txt").exists());
}

#[test]
fn purge_refuses_an_unusable_base_folder() {
    let f = Fixture::new();
    for base in [PathBuf::new(), PathBuf::from("relative")] {
        let steps = f.run_on(Ok(vec![OwnFolder::new(base.clone())]), true);
        assert_eq!(failures(&steps).len(), 1, "{base:?}: {steps:?}");
    }
    assert!(f.data().join("history.sqlite3").exists());
}

#[test]
fn purge_refuses_while_a_collector_is_running() {
    let f = Fixture::new();
    let held = InstanceLock::acquire(&f.data()).expect("lock");
    let steps = f.run(true);
    assert!(
        failures(&steps).iter().any(|s| s.contains("running")),
        "{steps:?}"
    );
    assert!(f.data().join("history.sqlite3").exists());
    assert!(f.config().join("settings.json").exists());
    assert_eq!(f.keys_deleted.get(), 0);
    drop(held);
    assert!(failures(&f.run(true)).is_empty());
}

#[test]
fn a_failed_key_removal_is_reported_and_does_not_stop_the_rest() {
    let f = Fixture::new();
    let steps = Uninstaller {
        autostart: f.autostart(),
        folders: Ok(vec![OwnFolder::new(f.base.clone())]),
        lock_dir: f.data(),
        delete_keys: &|| Err("the keyring is locked".to_string()),
    }
    .run(true);
    let failed = failures(&steps);
    assert_eq!(failed.len(), 1, "{steps:?}");
    assert!(failed[0].contains("the keyring is locked"), "{failed:?}");
    assert!(!f.own().exists());
}

/// A folder chosen through the environment belongs to the user: it is never deleted.
#[test]
fn folders_moved_by_the_environment_are_refused() {
    for name in ["KERNELPULSE_DATA_DIR", "KERNELPULSE_CONFIG_DIR"] {
        let refused = own_folders(&|k| (k == name).then(|| "/somewhere".to_string()));
        assert!(refused.is_err_and(|e| e.contains(name)), "{name}");
        assert!(own_folders(&|k| (k == name).then(String::new)).is_ok());
    }
    let f = Fixture::new();
    let steps = f.run_on(Err("moved".to_string()), true);
    assert_eq!(failures(&steps).len(), 1, "{steps:?}");
    assert!(f.data().join("history.sqlite3").exists());
}

/// The folders to delete contain the ones the application really uses (paths only, nothing is
/// opened).
#[test]
fn own_folders_cover_the_real_locations() {
    let folders = own_folders(&|_| None).expect("folders");
    let dirs = kernelpulse_core::config::project_dirs().expect("project dirs");
    for used in [dirs.config_dir(), dirs.data_dir()] {
        assert!(
            folders.iter().any(|f| used.starts_with(f.path())),
            "{} is not covered by {folders:?}",
            used.display()
        );
    }
    for folder in &folders {
        assert_eq!(folder.path().file_name().unwrap(), "kernelpulse");
    }
}

#[test]
fn keys_are_deleted_by_the_interface_next_to_the_collector() {
    let f = Fixture::new();
    let missing = delete_keys_with(&f.base.join("kernelpulse-missing")).unwrap_err();
    assert!(missing.contains("not found"), "{missing}");
    // A program that does not know the option (an older interface) is a reported failure. The
    // collector itself plays that part: it refuses the unknown option and does nothing.
    let old = Path::new(env!("CARGO_BIN_EXE_kernelpulse-collector"));
    let refused = delete_keys_with(old).unwrap_err();
    assert!(refused.contains("--delete-api-keys"), "{refused}");
}

#[test]
fn the_command_line_accepts_purge_only_with_uninstall() {
    let p = |v: &[&str]| parse(&v.iter().map(ToString::to_string).collect::<Vec<_>>());
    let uninstall = |purge_data| Ok(Parsed::Uninstall { purge_data });
    assert_eq!(p(&["--uninstall"]), uninstall(false));
    assert_eq!(p(&["--uninstall", "--purge-data"]), uninstall(true));
    assert_eq!(p(&["--purge-data", "--uninstall"]), uninstall(true));
    assert!(p(&["--purge-data"]).is_err());
    assert!(p(&["--uninstall", "--once"]).is_err());
    assert!(p(&["--uninstall", "--purge-data", "--once"]).is_err());
    assert!(p(&["--uninstall", "--uninstall-autostart"]).is_err());
    assert!(p(&["--uninstall-autostart", "--purge-data"]).is_err());
    assert_eq!(p(&["--uninstall", "--help"]), Ok(Parsed::Help));
}

/// Two copies of KernelPulse share one automatic start and one data folder: removing a copy must
/// not break the one that starts with the session.
#[test]
fn the_automatic_start_and_the_data_of_another_copy_are_kept() {
    let f = Fixture::new();
    let other = f.base.join("other").join("kernelpulse-collector");
    fs::write(&other, b"another copy").unwrap();
    Autostart::new(f.config(), other.clone(), LocationPolicy::default())
        .with_desktop_dir(f.entry_dir.clone())
        .install()
        .expect("register the other copy");

    let steps = f.run(false);
    assert!(failures(&steps).is_empty(), "{steps:?}");
    assert_eq!(steps[0].outcome, Outcome::Kept, "{steps:?}");
    assert!(steps[0].to_string().contains("other"), "{steps:?}");
    assert_eq!(f.entries(), 1);
    assert!(f.config().join("autostart.json").exists());

    let steps = f.run(true);
    assert_eq!(failures(&steps).len(), 1, "{steps:?}");
    assert!(f.data().join("history.sqlite3").exists());
    assert_eq!(f.keys_deleted.get(), 0);

    // A record that names a program that no longer exists is only a leftover.
    fs::remove_file(&other).unwrap();
    assert!(failures(&f.run(true)).is_empty());
    assert_eq!(f.entries(), 0);
    assert!(!f.own().exists());
}
