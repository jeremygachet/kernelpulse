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
