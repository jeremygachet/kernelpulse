//! Actions on processes through the verified variants only (T22b).
//!
//! The tests start real child processes: `sleep 60` on Linux, `ping -n 60 127.0.0.1` on Windows
//! (`timeout /t 60` fails when its input is redirected). Every sleeper runs under a name unique to
//! the test, so that a group action never touches an unrelated process of the machine.

use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use kernelpulse_core::actions::{
    Action, ActionError, ProcTarget, ProtectedList, Protection, get_priority, protection,
    send_checked, send_group_checked, send_tree_checked, set_priority,
};
use kernelpulse_core::config::Os;
use kernelpulse_core::model::{Pid, ProcInfo, ProcState};
use kernelpulse_core::sampler::Sampler;
use sysinfo::{Pid as SPid, ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System};

/// A child process that sleeps for a minute under a name unique to this test.
struct Sleeper {
    child: Child,
    name: String,
    _dir: tempfile::TempDir,
}

impl Sleeper {
    fn spawn() -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        Self::spawn_named(&format!("kpt{}x{n}", std::process::id()))
    }

    fn spawn_named(name: &str) -> Self {
        let dir = tempfile::tempdir().expect("temporary directory");
        // `sleep` cannot be renamed: on recent systems it is one applet of a multi-call binary
        // that picks what to run from its own name. On Unix the sleeper is therefore this test
        // program itself, started under the unique name and running `sleeper_helper` below.
        #[cfg(unix)]
        let (program, args): (_, &[&str]) = {
            let link = dir.path().join(name);
            std::os::unix::fs::symlink(std::env::current_exe().expect("test program"), &link)
                .expect("symlink to the test program");
            (link, &["--exact", "sleeper_helper", "--test-threads=1"])
        };
        #[cfg(windows)]
        let (program, args): (_, &[&str]) = {
            let copy = dir.path().join(format!("{name}.exe"));
            std::fs::copy(r"C:\Windows\System32\PING.EXE", &copy).expect("copy of ping");
            (copy, &["-n", "60", "127.0.0.1"])
        };
        let child = Command::new(&program)
            .args(args)
            .env("KERNELPULSE_TEST_SLEEPER", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start the sleeper");
        let shown = if cfg!(windows) {
            format!("{name}.exe")
        } else {
            name.to_string()
        };
        wait_until(|| process_name(child.id()).as_deref() == Some(shown.as_str()));
        Self {
            child,
            name: shown,
            _dir: dir,
        }
    }

    fn pid(&self) -> Pid {
        self.child.id()
    }

    fn target(&self) -> ProcTarget {
        target_of(self.pid())
    }
}

impl Drop for Sleeper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Not a test: the body of the sleeper processes started by [`Sleeper`] on Unix. It does nothing
/// in a normal run.
#[test]
fn sleeper_helper() {
    if std::env::var_os("KERNELPULSE_TEST_SLEEPER").is_some() {
        std::thread::sleep(Duration::from_secs(60));
    }
}

/// A parent that starts two children and waits for them.
struct Tree {
    root: Child,
}

impl Tree {
    fn spawn() -> Self {
        #[cfg(unix)]
        let mut command = {
            let mut c = Command::new("sh");
            c.args(["-c", "sleep 60 & sleep 60 & wait"]);
            c
        };
        #[cfg(windows)]
        let mut command = {
            let mut c = Command::new("cmd");
            c.args(["/c", "ping -n 60 127.0.0.1 | ping -n 60 127.0.0.1"]);
            c
        };
        let root = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start the parent");
        let pid = root.id();
        wait_until(|| children_of(&snapshot(), pid).len() == 2);
        Self { root }
    }

    fn pid(&self) -> Pid {
        self.root.id()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let pid = self.root.id();
        for child in children_of(&snapshot(), pid) {
            let _ = send_unchecked_for_cleanup(child);
        }
        let _ = self.root.kill();
        let _ = self.root.wait();
    }
}

fn send_unchecked_for_cleanup(pid: Pid) -> bool {
    let mut sys = System::new().expect("system");
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[SPid::from_u32(pid)]),
        true,
        ProcessRefreshKind::nothing(),
    );
    sys.process(SPid::from_u32(pid)).is_some_and(|p| p.kill())
}

fn snapshot() -> Vec<ProcInfo> {
    Sampler::new().expect("sampler").sample().processes
}

fn children_of(procs: &[ProcInfo], pid: Pid) -> Vec<Pid> {
    procs
        .iter()
        .filter(|p| p.ppid == Some(pid))
        .map(|p| p.pid)
        .collect()
}

fn target_of(pid: Pid) -> ProcTarget {
    let procs = snapshot();
    let p = procs
        .iter()
        .find(|p| p.pid == pid)
        .expect("process in the snapshot");
    ProcTarget {
        pid: p.pid,
        start_time: p.start_time,
        name: p.name.clone(),
    }
}

fn process_name(pid: Pid) -> Option<String> {
    let mut sys = System::new().expect("system");
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[SPid::from_u32(pid)]),
        true,
        ProcessRefreshKind::nothing(),
    );
    sys.process(SPid::from_u32(pid))
        .map(|p| p.name().to_string_lossy().into_owned())
}

/// Whether the process still runs (a zombie waiting to be reaped does not).
fn alive(pid: Pid) -> bool {
    let mut sys = System::new().expect("system");
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[SPid::from_u32(pid)]),
        true,
        ProcessRefreshKind::nothing(),
    );
    sys.process(SPid::from_u32(pid))
        .is_some_and(|p| p.status() != ProcessStatus::Zombie)
}

fn wait_until(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(Instant::now() < deadline, "timeout waiting for a condition");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn wait_gone(pid: Pid) {
    wait_until(|| !alive(pid));
}

fn own() -> u32 {
    std::process::id()
}

fn proc_info(pid: Pid, ppid: Option<Pid>, name: &str, cmd: &[&str]) -> ProcInfo {
    ProcInfo {
        pid,
        ppid,
        name: name.to_string(),
        exe: None,
        cmd: cmd.iter().map(|s| s.to_string()).collect(),
        user: None,
        state: ProcState::Sleeping,
        cpu: 0.0,
        mem: 0,
        vmem: 0,
        threads: None,
        read_bps: 0.0,
        write_bps: 0.0,
        start_time: 1_700_000_000,
        run_time: 0,
        nice: None,
    }
}

fn target_from(p: &ProcInfo) -> ProcTarget {
    ProcTarget {
        pid: p.pid,
        start_time: p.start_time,
        name: p.name.clone(),
    }
}

#[test]
fn terminate_stops_child_process() {
    let sleeper = Sleeper::spawn();
    let result = send_checked(
        &sleeper.target(),
        Action::Terminate,
        &ProtectedList::empty(),
        own(),
        None,
    );
    assert!(result.is_ok(), "{result:?}");
    wait_gone(sleeper.pid());
}

#[test]
fn kill_stops_child_process() {
    let sleeper = Sleeper::spawn();
    let result = send_checked(
        &sleeper.target(),
        Action::Kill,
        &ProtectedList::empty(),
        own(),
        None,
    );
    assert!(result.is_ok(), "{result:?}");
    wait_gone(sleeper.pid());
}

#[test]
fn refuses_when_pid_reused() {
    let sleeper = Sleeper::spawn();
    let mut target = sleeper.target();
    // Another start time: as if the PID had been given to a new process since it was displayed.
    target.start_time += 1_000;
    let result = send_checked(&target, Action::Kill, &ProtectedList::empty(), own(), None);
    assert!(
        matches!(result, Err(ActionError::PidReused)),
        "got {result:?}"
    );
    assert!(alive(sleeper.pid()), "the process must be left intact");
}

/// On Linux the start time is `starttime / CLK_TCK + btime`, and `btime` follows the wall clock:
/// a long-lived sampler and a fresh one disagree by the clock drift or step in between. A few
/// seconds of difference is therefore not a reused PID.
#[cfg(target_os = "linux")]
#[test]
fn tolerates_small_start_time_drift_on_linux() {
    for shift in [-3_i64, -1, 1, 3] {
        let sleeper = Sleeper::spawn();
        let mut target = sleeper.target();
        target.start_time = target.start_time.checked_add_signed(shift).unwrap();
        let result = send_checked(&target, Action::Kill, &ProtectedList::empty(), own(), None);
        assert!(result.is_ok(), "shift {shift}: {result:?}");
        wait_gone(sleeper.pid());
    }
}

/// A shift well beyond the clock drift is still a different process.
#[cfg(target_os = "linux")]
#[test]
fn refuses_a_large_start_time_shift_on_linux() {
    let sleeper = Sleeper::spawn();
    let mut target = sleeper.target();
    target.start_time -= 600;
    let result = send_checked(&target, Action::Kill, &ProtectedList::empty(), own(), None);
    assert!(
        matches!(result, Err(ActionError::PidReused)),
        "got {result:?}"
    );
    assert!(alive(sleeper.pid()), "the process must be left intact");
}

#[test]
fn set_priority_changes_the_priority_of_a_child() {
    let sleeper = Sleeper::spawn();
    set_priority(&sleeper.target(), 5).expect("raise the nice value of the child");
    assert_eq!(get_priority(sleeper.pid()), Some(5));
}

#[test]
fn set_priority_refuses_a_reused_pid() {
    let sleeper = Sleeper::spawn();
    let before = get_priority(sleeper.pid());
    let mut target = sleeper.target();
    target.start_time += 1_000;
    let result = set_priority(&target, 19);
    assert_eq!(result, Err(ActionError::PidReused));
    assert_eq!(get_priority(sleeper.pid()), before, "priority left intact");
}

#[test]
fn set_priority_refuses_a_process_that_is_gone() {
    let mut sleeper = Sleeper::spawn();
    let target = sleeper.target();
    sleeper.child.kill().expect("kill the sleeper");
    sleeper.child.wait().expect("reap the sleeper");
    assert_eq!(set_priority(&target, 5), Err(ActionError::ProcessGone));
}

/// PID 0 means "the calling thread" to `setpriority`: it must never be a valid target.
#[test]
fn set_priority_refuses_pid_zero() {
    let target = ProcTarget {
        pid: 0,
        start_time: 0,
        name: "idle".to_string(),
    };
    assert_eq!(set_priority(&target, 19), Err(ActionError::ProcessGone));
    assert_eq!(get_priority(0), None);
}

#[test]
fn refuses_a_process_that_is_gone() {
    let mut sleeper = Sleeper::spawn();
    let target = sleeper.target();
    sleeper.child.kill().expect("kill the sleeper");
    sleeper.child.wait().expect("reap the sleeper");
    let result = send_checked(
        &target,
        Action::Terminate,
        &ProtectedList::empty(),
        own(),
        None,
    );
    assert!(
        matches!(result, Err(ActionError::ProcessGone)),
        "got {result:?}"
    );
}

#[test]
fn send_tree_kills_descendants_first() {
    let tree = Tree::spawn();
    let procs = snapshot();
    let children = children_of(&procs, tree.pid());
    assert_eq!(children.len(), 2);
    let root = target_from(procs.iter().find(|p| p.pid == tree.pid()).expect("root"));

    let report = send_tree_checked(
        &root,
        Action::Kill,
        &procs,
        &ProtectedList::empty(),
        own(),
        None,
    )
    .expect("tree action");

    assert_eq!(report.sent.len(), 3, "{report:?}");
    assert_eq!(
        report.sent.last(),
        Some(&tree.pid()),
        "the root comes last: {report:?}"
    );
    for child in &children {
        assert!(report.sent.contains(child), "{report:?}");
    }
    assert!(report.failed.is_empty(), "{report:?}");
    for pid in children.iter().copied().chain([tree.pid()]) {
        wait_gone(pid);
    }
}

#[test]
fn send_tree_refuses_a_root_whose_pid_was_reused() {
    let tree = Tree::spawn();
    let procs = snapshot();
    let children = children_of(&procs, tree.pid());
    let mut root = target_from(procs.iter().find(|p| p.pid == tree.pid()).expect("root"));
    root.start_time += 1_000;
    let result = send_tree_checked(
        &root,
        Action::Kill,
        &procs,
        &ProtectedList::empty(),
        own(),
        None,
    );
    assert!(
        matches!(result, Err(ActionError::PidReused)),
        "got {result:?}"
    );
    assert!(alive(tree.pid()));
    for child in children {
        assert!(alive(child), "no descendant may be touched");
    }
}

#[test]
fn send_group_targets_all_instances() {
    let first = Sleeper::spawn();
    let second = Sleeper::spawn_named(first.name.trim_end_matches(".exe"));
    let bystander = Sleeper::spawn();
    let procs = snapshot();

    let report = send_group_checked(
        &first.name,
        Action::Terminate,
        &procs,
        &ProtectedList::empty(),
        own(),
        None,
    )
    .expect("group action");

    assert_eq!(report.sent.len(), 2, "{report:?}");
    wait_gone(first.pid());
    wait_gone(second.pid());
    assert!(alive(bystander.pid()), "another program must be left alone");
}

#[test]
fn protected_process_requires_typed_name() {
    let sleeper = Sleeper::spawn();
    let list = ProtectedList::empty().with_name(&sleeper.name);
    let target = sleeper.target();

    let result = send_checked(&target, Action::Terminate, &list, own(), None);
    assert!(
        matches!(result, Err(ActionError::NeedsTypedName)),
        "got {result:?}"
    );
    assert!(alive(sleeper.pid()), "nothing may be sent without the name");

    let result = send_checked(
        &target,
        Action::Terminate,
        &list,
        own(),
        Some(sleeper.name.as_str()),
    );
    assert!(result.is_ok(), "{result:?}");
    wait_gone(sleeper.pid());
}

#[test]
fn typed_name_mismatch_sends_nothing() {
    let sleeper = Sleeper::spawn();
    let list = ProtectedList::empty().with_name(&sleeper.name);
    let target = sleeper.target();

    let mut one_letter_off = sleeper.name.clone();
    one_letter_off.pop();
    one_letter_off.push('z');
    let upper = sleeper.name.to_uppercase();
    let padded = format!(" {}", sleeper.name);
    let wrong = [one_letter_off, upper, padded, String::new()];
    for typed in &wrong {
        assert_ne!(typed, &sleeper.name);
        let result = send_checked(&target, Action::Kill, &list, own(), Some(typed.as_str()));
        assert!(
            matches!(result, Err(ActionError::NeedsTypedName)),
            "{typed:?}: got {result:?}"
        );
        assert!(alive(sleeper.pid()), "{typed:?} must not stop the process");
    }
}

#[test]
fn group_with_protected_member_needs_typed_name() {
    let first = Sleeper::spawn();
    let second = Sleeper::spawn_named(first.name.trim_end_matches(".exe"));
    let procs = snapshot();
    // Only one of the two instances is protected: that is enough to ask for the name.
    let list = ProtectedList::empty().with_pid(second.pid());

    let result = send_group_checked(&first.name, Action::Kill, &procs, &list, own(), None);
    assert!(
        matches!(result, Err(ActionError::NeedsTypedName)),
        "got {result:?}"
    );
    assert!(alive(first.pid()) && alive(second.pid()));

    let report = send_group_checked(
        &first.name,
        Action::Kill,
        &procs,
        &list,
        own(),
        Some(first.name.as_str()),
    )
    .expect("group action with the name");
    assert_eq!(report.sent.len(), 2, "{report:?}");
    wait_gone(first.pid());
    wait_gone(second.pid());
}

#[test]
fn tree_with_protected_root_needs_typed_name() {
    let tree = Tree::spawn();
    let procs = snapshot();
    let children = children_of(&procs, tree.pid());
    let root_info = procs.iter().find(|p| p.pid == tree.pid()).expect("root");
    let root = target_from(root_info);
    let list = ProtectedList::empty().with_pid(tree.pid());

    let result = send_tree_checked(&root, Action::Kill, &procs, &list, own(), None);
    assert!(
        matches!(result, Err(ActionError::NeedsTypedName)),
        "got {result:?}"
    );
    assert!(alive(tree.pid()));
    for child in &children {
        assert!(alive(*child), "no descendant may be touched");
    }

    // The name to type is the one of the root.
    let report = send_tree_checked(
        &root,
        Action::Kill,
        &procs,
        &list,
        own(),
        Some(root.name.as_str()),
    )
    .expect("tree action with the name");
    assert_eq!(report.sent.len(), 3, "{report:?}");
}

#[test]
fn tree_with_protected_descendant_needs_the_name_of_the_root() {
    let tree = Tree::spawn();
    let procs = snapshot();
    let children = children_of(&procs, tree.pid());
    let root = target_from(procs.iter().find(|p| p.pid == tree.pid()).expect("root"));
    let list = ProtectedList::empty().with_pid(children[0]);

    let result = send_tree_checked(&root, Action::Kill, &procs, &list, own(), None);
    assert!(matches!(result, Err(ActionError::NeedsTypedName)));
    // The name of the protected child is not the name to type: the one of the root is.
    let result = send_tree_checked(
        &root,
        Action::Kill,
        &procs,
        &list,
        own(),
        Some("not-the-root-name"),
    );
    assert!(matches!(result, Err(ActionError::NeedsTypedName)));
    for pid in children.iter().copied().chain([tree.pid()]) {
        assert!(alive(pid));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn default_list_protects_pid1_and_own_ancestors() {
    let procs = snapshot();
    let list = ProtectedList::default_for(Os::Linux);
    let parent = std::os::unix::process::parent_id();

    let init = ProcTarget {
        pid: 1,
        start_time: 0,
        name: "init".into(),
    };
    assert!(matches!(
        protection(&init, &procs, &list, own()),
        Protection::Protected { .. }
    ));

    let parent_target = ProcTarget {
        pid: parent,
        start_time: 0,
        name: "whatever-launched-the-tests".into(),
    };
    assert!(
        matches!(
            protection(&parent_target, &procs, &list, own()),
            Protection::Protected { .. }
        ),
        "the parent of the process is part of the chain to keep"
    );

    // A bystander is not protected.
    let sleeper = Sleeper::spawn();
    assert_eq!(
        protection(&sleeper.target(), &procs, &list, own()),
        Protection::None
    );
}

#[test]
fn default_list_protects_the_ancestor_chain_and_the_process_itself() {
    // Injected snapshot: init -> shell -> terminal-less app -> kernelpulse.
    let procs = vec![
        proc_info(1, None, "systemd", &["/sbin/init"]),
        proc_info(100, Some(1), "bash", &["-bash"]),
        proc_info(200, Some(100), "cargo", &["cargo", "run"]),
        proc_info(300, Some(200), "kernelpulse", &["kernelpulse"]),
        proc_info(400, Some(1), "unrelated", &["unrelated"]),
    ];
    let list = ProtectedList::default_for(Os::Linux);
    let check = |pid: Pid| {
        let p = procs.iter().find(|p| p.pid == pid).expect("pid");
        protection(&target_from(p), &procs, &list, 300)
    };
    for pid in [1, 100, 200, 300] {
        assert!(
            matches!(check(pid), Protection::Protected { .. }),
            "{pid} must be protected"
        );
    }
    assert_eq!(check(400), Protection::None);
    // Without a list, only the process itself stays protected.
    let empty = ProtectedList::empty();
    let p = procs.iter().find(|p| p.pid == 100).expect("shell");
    assert_eq!(
        protection(&target_from(p), &procs, &empty, 300),
        Protection::None
    );
    let me = procs.iter().find(|p| p.pid == 300).expect("self");
    assert!(matches!(
        protection(&target_from(me), &procs, &empty, 300),
        Protection::Protected { .. }
    ));
}

#[test]
fn linux_critical_names_are_protected() {
    let procs = vec![
        proc_info(10, Some(1), "Xorg", &["Xorg"]),
        proc_info(11, Some(1), "gnome-shell", &["gnome-shell"]),
        proc_info(12, Some(1), "gdm-session-wor", &["gdm-session-worker"]),
        proc_info(13, Some(1), "dbus-daemon", &["dbus-daemon"]),
        proc_info(14, Some(1), "systemd", &["/lib/systemd/systemd", "--user"]),
        proc_info(15, Some(1), "kernelpulse-col", &["kernelpulse-collector"]),
        proc_info(16, Some(1), "firefox", &["firefox"]),
        // PID 1 is `systemd` without `--user`: only the `--user` instance matches the user rule.
        proc_info(17, Some(1), "systemd", &["/lib/systemd/systemd"]),
    ];
    let list = ProtectedList::default_for(Os::Linux);
    for p in &procs {
        let expected_protected = !matches!(p.pid, 16 | 17);
        let got = protection(&target_from(p), &procs, &list, 99_999);
        assert_eq!(
            matches!(got, Protection::Protected { .. }),
            expected_protected,
            "{} ({})",
            p.name,
            p.pid
        );
    }
    // Names are case sensitive on Linux.
    let lower = proc_info(18, Some(1), "xorg", &["xorg"]);
    assert_eq!(
        protection(&target_from(&lower), &procs, &list, 99_999),
        Protection::None
    );
}

#[test]
fn windows_critical_names_are_protected() {
    let names = [
        "csrss.exe",
        "wininit.exe",
        "winlogon.exe",
        "lsass.exe",
        "smss.exe",
        "services.exe",
        "explorer.exe",
        "svchost.exe",
        "dwm.exe",
    ];
    let mut procs: Vec<ProcInfo> = names
        .iter()
        .enumerate()
        .map(|(i, n)| proc_info(500 + i as u32, Some(4), n, &[*n]))
        .collect();
    procs.push(proc_info(900, Some(4), "notepad.exe", &["notepad.exe"]));
    let list = ProtectedList::default_for(Os::Windows);
    for p in &procs[..names.len()] {
        assert!(
            matches!(
                protection(&target_from(p), &procs, &list, 99_999),
                Protection::Protected { .. }
            ),
            "{} must be protected",
            p.name
        );
    }
    // Windows names are not case sensitive.
    let shouting = proc_info(901, Some(4), "LSASS.EXE", &["LSASS.EXE"]);
    assert!(matches!(
        protection(&target_from(&shouting), &procs, &list, 99_999),
        Protection::Protected { .. }
    ));
    let notepad = procs.last().expect("notepad");
    assert_eq!(
        protection(&target_from(notepad), &procs, &list, 99_999),
        Protection::None
    );
    // The Linux list does not apply on Windows, and the other way round.
    let linux_list = ProtectedList::default_for(Os::Linux);
    let lsass = &procs[3];
    assert_eq!(
        protection(&target_from(lsass), &procs, &linux_list, 99_999),
        Protection::None
    );
}

#[test]
fn protection_gives_a_translatable_reason() {
    let procs = vec![proc_info(1, None, "systemd", &["init"])];
    let list = ProtectedList::default_for(Os::Linux);
    match protection(&target_from(&procs[0]), &procs, &list, 999) {
        Protection::Protected { reason_key } => {
            assert!(reason_key.starts_with("common."), "{reason_key}");
        }
        Protection::None => panic!("PID 1 must be protected"),
    }
}

#[cfg(unix)]
#[test]
fn permission_denied_is_reported() {
    use kernelpulse_core::platform::user::is_elevated;
    use std::os::unix::fs::MetadataExt;

    if is_elevated() {
        eprintln!("skipped: root may stop PID 1 in a container");
        return;
    }
    let owner = std::fs::metadata("/proc/1").map(|m| m.uid()).ok();
    let me = std::fs::metadata("/proc/self").map(|m| m.uid()).ok();
    if owner.is_none() || owner == me {
        eprintln!("skipped: PID 1 belongs to the user running the tests");
        return;
    }
    let procs = snapshot();
    let init = procs.iter().find(|p| p.pid == 1).expect("PID 1");
    let result = send_checked(
        &target_from(init),
        Action::Terminate,
        &ProtectedList::empty(),
        own(),
        None,
    );
    assert!(
        matches!(result, Err(ActionError::PermissionDenied)),
        "got {result:?}"
    );
}

#[test]
fn errors_carry_a_catalog_key() {
    for error in [
        ActionError::NeedsTypedName,
        ActionError::ProcessGone,
        ActionError::PidReused,
        ActionError::PermissionDenied,
        ActionError::Unsupported,
        ActionError::Failed("boom".into()),
    ] {
        assert!(
            error.message_key().starts_with("common.error."),
            "{error:?}"
        );
        assert!(!error.to_string().is_empty());
    }
}

#[cfg(unix)]
#[test]
fn suspend_then_resume_child_process() {
    let sleeper = Sleeper::spawn();
    let target = sleeper.target();
    let list = ProtectedList::empty();
    let status = |pid: Pid| {
        let mut sys = System::new().expect("system");
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[SPid::from_u32(pid)]),
            true,
            ProcessRefreshKind::nothing(),
        );
        sys.process(SPid::from_u32(pid)).map(|p| p.status())
    };

    send_checked(&target, Action::Suspend, &list, own(), None).expect("suspend");
    wait_until(|| status(sleeper.pid()) == Some(ProcessStatus::Stop));
    send_checked(&target, Action::Resume, &list, own(), None).expect("resume");
    wait_until(|| status(sleeper.pid()).is_some_and(|s| s != ProcessStatus::Stop));
    assert!(alive(sleeper.pid()));
}
