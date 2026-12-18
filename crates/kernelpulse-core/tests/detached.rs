//! A detached program is really on its own: it outlives the one that started it, keeps none of
//! its pipes and, on Linux, has a session of its own.
//!
//! This file must keep a single test. The test program plays three parts: the launcher (the test
//! itself), the "interface" that the launcher starts with pipes, and the "collector" that the
//! interface starts detached. A detached program gets no argument, so the last one is this
//! program run without any, which then runs every test of the file.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use kernelpulse_core::platform::detached::spawn_detached;

/// Folder where the parts leave their marks; only the two started programs have it.
const FOLDER: &str = "KERNELPULSE_TEST_DETACHED";
/// Nothing here takes that long: it bounds a test that fails.
const LIMIT: Duration = Duration::from_secs(20);

fn wait_for(file: &Path) -> bool {
    let begin = Instant::now();
    while !file.exists() {
        if begin.elapsed() > LIMIT {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// Session of a process: the fourth field after the name, which may itself hold spaces.
#[cfg(target_os = "linux")]
fn session_of(pid: &str) -> String {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).expect("the process runs");
    let (_, fields) = stat.rsplit_once(')').expect("a name in parentheses");
    fields.split_whitespace().nth(3).expect("a session").into()
}

#[test]
fn a_detached_program_outlives_its_starter_and_holds_none_of_its_pipes() {
    let myself = std::env::current_exe().unwrap();
    if let Some(folder) = std::env::var_os(FOLDER).map(PathBuf::from) {
        if std::env::args().len() > 1 {
            // The interface: starts the collector, then ends without waiting for it.
            #[allow(clippy::zombie_processes)]
            spawn_detached(&myself).expect("the detached program starts");
        } else {
            // The collector: runs until the launcher has looked at it.
            std::fs::write(folder.join("pid.tmp"), std::process::id().to_string()).unwrap();
            std::fs::rename(folder.join("pid.tmp"), folder.join("pid")).unwrap();
            wait_for(&folder.join("release"));
            std::fs::write(folder.join("ended"), b"").unwrap();
        }
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let mark = |name: &str| dir.path().join(name);
    // `output` returns once every holder of the two pipes has closed them.
    let interface = Command::new(&myself)
        .args(["--exact", "--nocapture"])
        .arg("a_detached_program_outlives_its_starter_and_holds_none_of_its_pipes")
        .env(FOLDER, dir.path())
        .stdin(Stdio::piped())
        .output()
        .unwrap();
    let held = mark("ended").exists();
    let started = wait_for(&mark("pid"));
    #[cfg(target_os = "linux")]
    if started {
        let pid = std::fs::read_to_string(mark("pid")).unwrap();
        assert_eq!(session_of(&pid), pid, "it leads its own session");
        assert_ne!(session_of(&pid), session_of("self"));
    }
    std::fs::write(mark("release"), b"").unwrap();

    assert!(interface.status.success(), "{interface:?}");
    assert!(started, "the detached program ran");
    assert!(
        !held,
        "the pipes stayed open until the detached program ended"
    );
    assert!(wait_for(&mark("ended")), "it went on without its starter");
}
