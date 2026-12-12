//! Owned by T09.
//!
//! Killing a child process together with its descendants (process group / Job Object).
//!
//! The real `claude` CLI runs under Node and spawns children of its own, so killing only the
//! direct child leaves them running and holding the output pipes open. Call [`configure`] on the
//! command before spawning, then [`attach`] right after, and [`TreeGuard::kill`] to stop the
//! whole tree. [`kill_tree`] is the one-shot variant.

use std::process::{Child, Command};

/// Prepares `cmd` so that its whole process tree can be killed later.
///
/// Unix: the child leads a new process group. Windows: no console window is created.
pub fn configure(cmd: &mut Command) {
    imp::configure(cmd);
}

/// Handle on the process tree of a spawned child.
///
/// On Windows it owns a Job Object created with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, so dropping
/// the guard also kills the tree. On Unix dropping it does nothing.
pub struct TreeGuard(imp::Inner);

/// Registers a freshly spawned `child` (already configured with [`configure`]). Call it right
/// after `spawn`, before the child had time to start descendants.
pub fn attach(child: &Child) -> TreeGuard {
    TreeGuard(imp::attach(child))
}

impl TreeGuard {
    /// Kills the child and all its descendants. The caller still has to `wait()` on the child.
    pub fn kill(&self) {
        imp::kill(&self.0);
    }
}

/// Kills `child` and its descendants, then reaps it.
///
/// Unix: the child must have been configured with [`configure`] (its own process group).
/// Windows: the descendants that exist at call time are found through their parent links and
/// terminated with `taskkill /T`; a Job Object created now could not capture them, so callers
/// that need the guarantee (including descendants spawned later) use [`attach`] right after
/// spawning.
pub fn kill_tree(child: &mut Child) {
    imp::kill_tree(child);
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(unix)]
mod imp {
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command};

    pub struct Inner {
        pgid: i32,
    }

    pub fn configure(cmd: &mut Command) {
        cmd.process_group(0);
    }

    pub fn attach(child: &Child) -> Inner {
        // The child leads its own group (`process_group(0)`), so the group id is its pid.
        Inner {
            pgid: i32::try_from(child.id()).unwrap_or(0),
        }
    }

    pub fn kill_tree(child: &Child) {
        kill(&attach(child));
    }

    pub fn kill(inner: &Inner) {
        if inner.pgid > 1 {
            // SAFETY: `killpg` only sends a signal; the group id is the pid of a child we
            // spawned and have not reaped yet, and is greater than 1 (never our own group).
            unsafe {
                libc::killpg(inner.pgid, libc::SIGKILL);
            }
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
    use std::io::Read;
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
        assert!(survived, "the group of a reaped leader must not be signalled");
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
        assert!(survived, "the group of a reaped child must not be signalled");
    }

    /// While the child runs, `kill_tree` still stops the whole group.
    #[test]
    fn kill_tree_stops_a_running_child() {
        let mut child = sleeper();
        kill_tree(&mut child);
        assert!(child.try_wait().expect("try_wait").is_some());
    }
}
