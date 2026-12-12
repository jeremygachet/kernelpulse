//! Process control that needs system calls: reading and changing the priority of a process, and
//! sending it a signal (stop, suspend, resume...).
//!
//! Signals let a refusal be told from a missing process (`sysinfo` only says whether it
//! worked).

use anyhow::Result;

use crate::model::Pid;

/// Whether `pid` can name one process: 0 means "the calling thread" to `setpriority` and
/// `getpriority`, and a PID above `i32::MAX` is not a PID.
fn names_a_process(pid: Pid) -> bool {
    pid != 0 && pid <= i32::MAX as u32
}

/// Sets the priority of a process, expressed as a Unix `nice` value already clamped to
/// -20..=19. On Windows it is converted to a priority class. Crate-private: callers outside go
/// through `actions::set_priority`, which verifies the target first.
pub(crate) fn set_priority(pid: Pid, nice: i32) -> Result<()> {
    if !names_a_process(pid) {
        anyhow::bail!("no process has the PID {pid}");
    }
    imp::set_priority(pid, nice)
}

/// Reads the priority of a process as a `nice`-style value; `None` if it cannot be read.
pub fn get_priority(pid: Pid) -> Option<i32> {
    if !names_a_process(pid) {
        return None;
    }
    imp::get_priority(pid)
}

/// What can be sent to a process. Not every signal exists on every system: see
/// [`SignalError::Unsupported`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// Request for a stop (SIGTERM). On Windows there is no such request: it stops at once.
    Terminate,
    /// Immediate stop (SIGKILL, `TerminateProcess`).
    Kill,
    /// Interruption (SIGINT). Unix only.
    Interrupt,
    /// Configuration reload (SIGHUP). Unix only.
    Hangup,
    /// Suspension (SIGSTOP). Unix only.
    Stop,
    /// Resumption (SIGCONT). Unix only.
    Continue,
}

/// Why a signal could not be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignalError {
    /// There is no such process (any more), or the PID cannot name one.
    NotFound,
    /// The process belongs to someone else, or the system protects it.
    PermissionDenied,
    /// This system has no such signal.
    Unsupported,
    /// Any other refusal, with the text of the system.
    Other(String),
}

/// Sends `signal` to the process `pid`. Crate-private: callers outside go through the checked
/// variants of `actions`, which verify the target and the protection list first.
///
/// A PID that cannot name a single process (0, or above `i32::MAX`) is reported as
/// [`SignalError::NotFound`] without reaching the system: `kill` reads 0 as "my own process
/// group" and a negative number as a group, or as everybody for -1.
pub(crate) fn send_signal(pid: Pid, signal: Signal) -> Result<(), SignalError> {
    if pid == 0 || pid > i32::MAX as u32 {
        return Err(SignalError::NotFound);
    }
    imp::send_signal(pid, signal)
}

#[cfg(unix)]
mod imp {
    use anyhow::{Result, bail};

    use super::{Signal, SignalError};
    use crate::model::Pid;

    pub fn send_signal(pid: Pid, signal: Signal) -> Result<(), SignalError> {
        let number = match signal {
            Signal::Terminate => libc::SIGTERM,
            Signal::Kill => libc::SIGKILL,
            Signal::Interrupt => libc::SIGINT,
            Signal::Hangup => libc::SIGHUP,
            Signal::Stop => libc::SIGSTOP,
            Signal::Continue => libc::SIGCONT,
        };
        // SAFETY: system call without pointers. `pid` is within 1..=i32::MAX (checked by the
        // caller), so it names one process and never a group.
        let rc = unsafe { libc::kill(pid as libc::pid_t, number) };
        if rc == 0 {
            return Ok(());
        }
        let err = std::io::Error::last_os_error();
        Err(match err.raw_os_error() {
            Some(libc::ESRCH) => SignalError::NotFound,
            Some(libc::EPERM) => SignalError::PermissionDenied,
            _ => SignalError::Other(err.to_string()),
        })
    }

    pub fn set_priority(pid: Pid, nice: i32) -> Result<()> {
        // SAFETY: system call without pointers; errors are read through errno.
        let rc = unsafe { libc::setpriority(libc::PRIO_PROCESS, pid as libc::id_t, nice) };
        if rc != 0 {
            let err = std::io::Error::last_os_error();
            bail!("setpriority: {err} (lowering nice requires administrator rights)");
        }
        Ok(())
    }

    pub fn get_priority(pid: Pid) -> Option<i32> {
        // getpriority can legitimately return -1: errno tells an error from a real value.
        // SAFETY: `errno_location` returns the valid thread-local errno of this thread, and
        // `getpriority` takes no pointer.
        unsafe {
            *errno_location() = 0;
            let v = libc::getpriority(libc::PRIO_PROCESS, pid as libc::id_t);
            if v == -1 && *errno_location() != 0 {
                None
            } else {
                Some(v)
            }
        }
    }

    #[cfg(target_os = "linux")]
    /// Address of the calling thread's `errno`.
    ///
    /// # Safety
    ///
    /// Always sound to call: the libc accessor has no preconditions. It is `unsafe` only because
    /// the caller dereferences the raw pointer, which is valid for the calling thread alone and
    /// must not be sent to another thread.
    unsafe fn errno_location() -> *mut i32 {
        // SAFETY: always returns a valid pointer to the calling thread's errno.
        unsafe { libc::__errno_location() }
    }

    #[cfg(not(target_os = "linux"))]
    /// Address of the calling thread's `errno`.
    ///
    /// # Safety
    ///
    /// Always sound to call: the libc accessor has no preconditions. It is `unsafe` only because
    /// the caller dereferences the raw pointer, which is valid for the calling thread alone and
    /// must not be sent to another thread.
    unsafe fn errno_location() -> *mut i32 {
        // SAFETY: always returns a valid pointer to the calling thread's errno.
        unsafe { libc::__error() }
    }
}

#[cfg(windows)]
mod imp {
    use anyhow::{Result, bail};
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetPriorityClass,
        HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, OpenProcess,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, SetPriorityClass,
    };

    use super::{Signal, SignalError};
    use crate::model::Pid;

    pub fn send_signal(pid: Pid, signal: Signal) -> Result<(), SignalError> {
        use windows_sys::Win32::Foundation::{
            ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, STILL_ACTIVE,
        };
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, PROCESS_TERMINATE, TerminateProcess,
        };

        // Windows has no request to stop, no suspension signal and no reload: only the immediate
        // stop exists.
        if !matches!(signal, Signal::Terminate | Signal::Kill) {
            return Err(SignalError::Unsupported);
        }
        let from_last_error = || {
            let err = std::io::Error::last_os_error();
            match err.raw_os_error().map(|c| c as u32) {
                Some(ERROR_ACCESS_DENIED) => SignalError::PermissionDenied,
                Some(ERROR_INVALID_PARAMETER) => SignalError::NotFound,
                _ => SignalError::Other(err.to_string()),
            }
        };
        // SAFETY: the handle is opened, used and closed within this block; it is not used after
        // CloseHandle.
        unsafe {
            // The query right lets us tell a process that already exited from a refusal.
            let h = OpenProcess(
                PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            );
            if h.is_null() {
                return Err(from_last_error());
            }
            let ok = TerminateProcess(h, 1);
            let error = (ok == 0).then(|| {
                let error = from_last_error();
                // `TerminateProcess` on a process that exited but whose handles are still open
                // fails with ACCESS_DENIED: it reached the goal, it is not a refusal.
                let mut code = 0u32;
                let exited = GetExitCodeProcess(h, &mut code) != 0 && code != STILL_ACTIVE as u32;
                if error == SignalError::PermissionDenied && exited {
                    SignalError::NotFound
                } else {
                    error
                }
            });
            CloseHandle(h);
            error.map_or(Ok(()), Err)
        }
    }

    pub fn set_priority(pid: Pid, nice: i32) -> Result<()> {
        let class = match nice {
            i32::MIN..=-15 => HIGH_PRIORITY_CLASS,
            -14..=-1 => ABOVE_NORMAL_PRIORITY_CLASS,
            0 => NORMAL_PRIORITY_CLASS,
            1..=14 => BELOW_NORMAL_PRIORITY_CLASS,
            _ => IDLE_PRIORITY_CLASS,
        };
        // SAFETY: the handle is opened, used and closed within this block; it is not used after
        // CloseHandle.
        unsafe {
            let h = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
            if h.is_null() {
                bail!("OpenProcess: {}", std::io::Error::last_os_error());
            }
            let ok = SetPriorityClass(h, class);
            CloseHandle(h);
            if ok == 0 {
                bail!("SetPriorityClass: {}", std::io::Error::last_os_error());
            }
        }
        Ok(())
    }

    pub fn get_priority(pid: Pid) -> Option<i32> {
        // SAFETY: the handle is opened, used and closed within this block; it is not used after
        // CloseHandle.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let class = GetPriorityClass(h);
            CloseHandle(h);
            match class {
                HIGH_PRIORITY_CLASS => Some(-15),
                ABOVE_NORMAL_PRIORITY_CLASS => Some(-5),
                NORMAL_PRIORITY_CLASS => Some(0),
                BELOW_NORMAL_PRIORITY_CLASS => Some(5),
                IDLE_PRIORITY_CLASS => Some(19),
                _ => None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PID 0 means "the calling thread" to `setpriority` and `getpriority`: it is no process.
    #[test]
    fn priority_of_pid_zero_is_refused() {
        assert!(set_priority(0, 19).is_err());
        assert_eq!(get_priority(0), None);
    }

    #[test]
    fn own_priority_is_readable() {
        assert!(get_priority(std::process::id()).is_some());
    }

    /// `kill(0)` signals the whole process group and a PID above `i32::MAX` becomes a negative
    /// number, which `kill` reads as a group (or, for -1, as everybody): those must never reach
    /// the system call.
    #[test]
    fn pids_that_would_signal_a_group_are_refused() {
        for pid in [0, u32::MAX, i32::MAX as u32 + 1] {
            assert_eq!(
                send_signal(pid, Signal::Kill),
                Err(SignalError::NotFound),
                "pid {pid}"
            );
        }
    }

    #[test]
    fn signalling_a_missing_process_reports_not_found() {
        // Above the highest PID any supported system hands out.
        assert_eq!(
            send_signal(i32::MAX as u32, Signal::Terminate),
            Err(SignalError::NotFound)
        );
    }
}
