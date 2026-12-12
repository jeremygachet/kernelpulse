//! Owned by T09.
//!
//! Killing a child process together with its descendants (process group / Job Object).
//!
//! The real `claude` CLI runs under Node and spawns children of its own, so killing only the
//! direct child leaves them running and holding the output pipes open. Call [`configure`] on the
//! command before spawning, then [`attach`] right after, and [`TreeGuard::kill`] to stop the
//! whole tree. [`kill_tree`] is the one-shot variant.
//!
//! On Linux, descendants that left the group (`setsid`, `setpgid`) are found through the parent
//! links in `/proc` and killed too, as long as the leader is still alive to link them. A
//! descendant already orphaned (its parent died earlier) can only be reached by a Job Object on
//! Windows.
//!
//! A process group id is only safe to signal while it cannot have been recycled: that holds as
//! long as the leader has not been reaped (a zombie keeps its PID) or the group still has
//! members. Once the caller has reaped the leader and nothing is left, the number may name an
//! unrelated group. Hence [`TreeGuard::try_wait_and_kill`] (kills the leftovers before the
//! reap), [`TreeGuard::mark_reaped`] and the "already reaped" check of [`kill_tree`].

use std::io;
use std::process::{Child, Command, ExitStatus};

/// Prepares `cmd` so that its whole process tree can be killed later.
///
/// Unix: the child leads a new process group. Windows: no console window is created.
pub fn configure(cmd: &mut Command) {
    imp::configure(cmd);
}

/// Handle on the process tree of a spawned child.
///
/// On Windows it owns a Job Object created with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, so dropping
/// the guard also kills the tree. On Unix dropping it kills the process group too, unless the
/// caller declared the leader reaped with [`TreeGuard::mark_reaped`].
pub struct TreeGuard(imp::Inner);

/// Registers a freshly spawned `child` (already configured with [`configure`]). Call it right
/// after `spawn`, before the child had time to start descendants.
pub fn attach(child: &Child) -> TreeGuard {
    TreeGuard(imp::attach(child))
}

impl TreeGuard {
    /// Kills the child and all its descendants. The caller still has to `wait()` on the child.
    ///
    /// Unix: call it before the child is reaped (see [`TreeGuard::mark_reaped`]).
    pub fn kill(&self) {
        imp::kill(&self.0);
    }

    /// Declares that the caller reaped the child (`wait`): on Unix the group id may be recycled
    /// from now on, so neither [`TreeGuard::kill`] nor dropping the guard signals it any more.
    /// No effect on Windows, where the Job Object is the handle on the tree.
    pub fn mark_reaped(&self) {
        imp::mark_reaped(&self.0);
    }

    /// Like `child.try_wait()`, but once the child has exited, what is left of its tree is
    /// killed *before* the child is reaped (so the group id is still safe to signal), and the
    /// guard is marked reaped. Returns `Ok(None)` while the child runs.
    pub fn try_wait_and_kill(&self, child: &mut Child) -> io::Result<Option<ExitStatus>> {
        if !imp::has_exited(child) {
            return child.try_wait();
        }
        self.kill();
        let status = child.try_wait()?;
        if status.is_some() {
            self.mark_reaped();
        }
        Ok(status)
    }
}

/// Kills `child` and its descendants, then reaps it.
///
/// Unix: the child must have been configured with [`configure`] (its own process group).
/// Windows: the descendants that exist at call time are found through their parent links and
/// terminated with `taskkill /T`; a Job Object created now could not capture them, so callers
/// that need the guarantee (including descendants spawned later) use [`attach`] right after
/// spawning.
///
/// A child that was already reaped is left alone: its PID, hence its group, may have been given to
/// an unrelated program since.
pub fn kill_tree(child: &mut Child) {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return;
    }
    imp::kill_tree(child);
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(unix)]
mod imp {
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command};
    use std::sync::atomic::{AtomicBool, Ordering};

    pub struct Inner {
        pgid: i32,
        /// The caller reaped the leader: the group id may be recycled.
        reaped: AtomicBool,
    }

    pub fn configure(cmd: &mut Command) {
        cmd.process_group(0);
    }

    pub fn attach(child: &Child) -> Inner {
        // The child leads its own group (`process_group(0)`), so the group id is its pid.
        Inner {
            pgid: i32::try_from(child.id()).unwrap_or(0),
            reaped: AtomicBool::new(false),
        }
    }

    pub fn mark_reaped(inner: &Inner) {
        inner.reaped.store(true, Ordering::SeqCst);
    }

    /// Kills the group of a child that the caller has not reaped (checked by `kill_tree`).
    pub fn kill_tree(child: &Child) {
        kill(&attach(child));
    }

    pub fn kill(inner: &Inner) {
        if inner.pgid > 1 && !inner.reaped.load(Ordering::SeqCst) {
            // Descendants that left the group (`setsid`, `setpgid`) are not reached by `killpg`:
            // find them through the parent links first, while the leader still links them to
            // the tree (once it dies they are re-parented to init), and freeze them so they
            // cannot fork new ones before the kill.
            let outside = freeze_descendants(inner.pgid);
            // SAFETY: `killpg` only sends a signal; the group id is the pid of a child we
            // spawned and, as `reaped` is not set, have not reaped yet (a zombie leader keeps
            // its pid reserved), and it is greater than 1 (never our own group).
            unsafe {
                libc::killpg(inner.pgid, libc::SIGKILL);
            }
            for pid in outside {
                signal(pid, libc::SIGKILL);
            }
        }
    }

    /// Sends `sig` to `pid`.
    fn signal(pid: i32, sig: i32) {
        if pid > 1 {
            // SAFETY: `kill` only sends a signal; `pid` was read from the descendants of a
            // process we spawned moments ago and is greater than 1 (never a group or init).
            unsafe {
                libc::kill(pid, sig);
            }
        }
    }

    /// Parent pid of every process, from `/proc/<pid>/stat` (empty where `/proc` is missing).
    fn parent_links() -> Vec<(i32, i32)> {
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return Vec::new();
        };
        entries
            .filter_map(|entry| {
                let pid: i32 = entry.ok()?.file_name().to_str()?.parse().ok()?;
                let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
                // The fields after the closing parenthesis of the command name: state, ppid.
                let ppid = stat.rsplit(") ").next()?.split(' ').nth(1)?.parse().ok()?;
                Some((pid, ppid))
            })
            .collect()
    }

    /// Stops (SIGSTOP) every descendant of `root` and returns them. Repeats until a pass finds
    /// nothing new, so a process that forked meanwhile is caught too.
    fn freeze_descendants(root: i32) -> Vec<i32> {
        let mut frozen: Vec<i32> = Vec::new();
        for _ in 0..8 {
            let links = parent_links();
            let mut found = false;
            for (pid, ppid) in links {
                if (ppid == root || frozen.contains(&ppid)) && !frozen.contains(&pid) {
                    signal(pid, libc::SIGSTOP);
                    frozen.push(pid);
                    found = true;
                }
            }
            if !found {
                break;
            }
        }
        frozen
    }

    /// Whether the child has exited, without reaping it (`waitid` with `WNOWAIT`).
    pub fn has_exited(child: &Child) -> bool {
        // SAFETY: `siginfo_t` is plain data for which all-zero is valid; `waitid` writes into
        // it and reports nothing else. With `WNOHANG` it leaves the structure zeroed while the
        // child still runs, so a non-zero `si_signo` means it has exited. `WNOWAIT` leaves the
        // child waitable, so `Child::try_wait` still reaps it afterwards.
        unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            let rc = libc::waitid(
                libc::P_PID,
                child.id() as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            );
            rc == 0 && info.si_signo != 0
        }
    }

    impl Drop for Inner {
        fn drop(&mut self) {
            kill(self);
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command, Stdio};

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject,
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    pub struct Inner {
        job: HANDLE,
    }

    // SAFETY: a Job Object handle can be used from any thread.
    unsafe impl Send for Inner {}
    unsafe impl Sync for Inner {}

    pub fn configure(cmd: &mut Command) {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    pub fn attach(child: &Child) -> Inner {
        // SAFETY: plain Win32 calls on handles we own; the limit structure is zero-initialised
        // (valid for this plain-data struct) and the process handle outlives the call.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if !job.is_null() {
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    std::ptr::addr_of!(info).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE);
            }
            Inner { job }
        }
    }

    /// Kills the tree below an already running child: `taskkill /T` walks the parent links of
    /// the processes alive right now (a late Job Object could not contain them).
    pub fn kill_tree(child: &Child) {
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &child.id().to_string()])
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    /// Nothing to record: the Job Object, not a PID, names the tree.
    pub fn mark_reaped(_inner: &Inner) {}

    /// Whether the child has exited, without reaping it. Windows has no reaping: the exit
    /// status stays readable, so `try_wait` itself is enough.
    pub fn has_exited(child: &Child) -> bool {
        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        // SAFETY: the process handle is owned by `child` and valid for the call.
        unsafe { WaitForSingleObject(child.as_raw_handle() as HANDLE, 0) == WAIT_OBJECT_0 }
    }

    pub fn kill(inner: &Inner) {
        if !inner.job.is_null() {
            // SAFETY: the handle is a valid Job Object owned by `inner`.
            unsafe {
                TerminateJobObject(inner.job, 1);
            }
        }
    }

    impl Drop for Inner {
        fn drop(&mut self) {
            if !self.job.is_null() {
                // SAFETY: closing our own handle once; KILL_ON_JOB_CLOSE kills any survivor.
                unsafe {
                    CloseHandle(self.job);
                }
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::io::{BufRead, Read};
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    use super::*;

    fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !condition() {
            assert!(Instant::now() < deadline, "timeout waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Whether the process runs (a zombie waiting to be reaped does not).
    fn alive(pid: u32) -> bool {
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            // The state is the field after the closing parenthesis of the command name.
            Ok(stat) => !stat.rsplit(") ").next().unwrap_or("").starts_with('Z'),
            Err(_) => false,
        }
    }

    /// Session id of the process (field 6 of `/proc/<pid>/stat`), if it exists.
    fn session_of(pid: u32) -> Option<u32> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // Fields after the closing parenthesis of the command name: state, ppid, pgrp, session.
        stat.rsplit(") ").next()?.split(' ').nth(3)?.parse().ok()
    }

    fn stop(pid: u32) {
        let _ = Command::new("kill")
            .args(["-KILL", &pid.to_string()])
            .status();
    }

    fn sleeper() -> Child {
        let mut cmd = Command::new("sleep");
        cmd.arg("60").stdin(Stdio::null());
        configure(&mut cmd);
        cmd.spawn().expect("start sleep")
    }

    /// A shell that leaves a `sleep` of its own process group behind and exits: returns the
    /// shell (not reaped yet) and the PID of the `sleep`.
    fn shell_with_leftover() -> (Child, u32) {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 60 >/dev/null 2>&1 & echo $!"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped());
        configure(&mut cmd);
        let mut shell = cmd.spawn().expect("start sh");
        let mut out = String::new();
        shell
            .stdout
            .take()
            .expect("stdout")
            .read_to_string(&mut out)
            .expect("read the PID");
        let leftover = out.trim().parse().expect("PID of the leftover");
        (shell, leftover)
    }

    /// Dropping the guard kills the tree on Unix as it does on Windows (Job Object).
    #[test]
    fn dropping_the_guard_kills_the_group() {
        let mut child = sleeper();
        let guard = attach(&child);
        assert!(alive(child.id()));
        drop(guard);
        wait_until("the child to be killed", || {
            child.try_wait().expect("try_wait").is_some()
        });
    }

    /// A guard whose leader the caller reaped and declared so must not signal the group any
    /// more, neither on `kill` nor on drop.
    #[test]
    fn a_guard_marked_reaped_signals_nothing() {
        let (mut shell, leftover) = shell_with_leftover();
        let guard = attach(&shell);
        shell.wait().expect("reap the shell");
        guard.mark_reaped();
        guard.kill();
        drop(guard);
        std::thread::sleep(Duration::from_millis(200));
        let survived = alive(leftover);
        stop(leftover);
        assert!(
            survived,
            "the group of a reaped leader must not be signalled"
        );
    }

    /// `kill_tree` on a child that was already reaped must not signal its group id: the number
    /// may have been recycled as the group of an unrelated program.
    #[test]
    fn kill_tree_skips_a_child_that_was_already_reaped() {
        let (mut shell, leftover) = shell_with_leftover();
        shell.wait().expect("reap the shell");
        kill_tree(&mut shell);
        std::thread::sleep(Duration::from_millis(200));
        let survived = alive(leftover);
        stop(leftover);
        assert!(
            survived,
            "the group of a reaped child must not be signalled"
        );
    }

    /// A shell that starts a `sleep` in its own session (`setsid`, so outside the shell's process
    /// group) and keeps running: returns the shell and the PID of the `sleep`.
    fn shell_with_session_leader_descendant() -> (Child, u32) {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "setsid sleep 60 >/dev/null 2>&1 & echo $!; wait"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped());
        configure(&mut cmd);
        let mut shell = cmd.spawn().expect("start sh");
        let mut line = String::new();
        std::io::BufReader::new(shell.stdout.as_mut().expect("stdout"))
            .read_line(&mut line)
            .expect("read the PID");
        let descendant: u32 = line.trim().parse().expect("PID of the descendant");
        // The shell prints the PID before the `setsid` program has run: wait until the process
        // really leads its own session.
        wait_until("the descendant to lead its own session", || {
            session_of(descendant) == Some(descendant)
        });
        (shell, descendant)
    }

    /// A descendant that left the process group through `setsid` is killed with the tree.
    #[test]
    fn descendant_in_its_own_session_is_killed() {
        let (mut shell, descendant) = shell_with_session_leader_descendant();
        assert!(alive(descendant));
        kill_tree(&mut shell);
        let gone = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            !alive(descendant)
        });
        stop(descendant);
        assert!(gone, "a descendant in its own session must be killed too");
    }

    /// Same through the guard, the path the AI provider takes.
    #[test]
    fn guard_kill_reaches_a_descendant_in_its_own_session() {
        let (mut shell, descendant) = shell_with_session_leader_descendant();
        let guard = attach(&shell);
        guard.kill();
        shell.wait().expect("reap the shell");
        let gone = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            !alive(descendant)
        });
        stop(descendant);
        assert!(gone, "a descendant in its own session must be killed too");
    }

    /// While the child runs, `kill_tree` still stops the whole group.
    #[test]
    fn kill_tree_stops_a_running_child() {
        let mut child = sleeper();
        kill_tree(&mut child);
        assert!(child.try_wait().expect("try_wait").is_some());
    }
}
