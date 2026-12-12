//! Process control that needs system calls: reading and changing the priority of a process.
//!
//! Owned by T01 (moved from `actions.rs`); T22b extends it.

use anyhow::Result;

use crate::model::Pid;

/// Sets the priority of a process, expressed as a Unix `nice` value already clamped to
/// -20..=19. On Windows it is converted to a priority class.
pub fn set_priority(pid: Pid, nice: i32) -> Result<()> {
    imp::set_priority(pid, nice)
}

/// Reads the priority of a process as a `nice`-style value; `None` if it cannot be read.
pub fn get_priority(pid: Pid) -> Option<i32> {
    imp::get_priority(pid)
}

#[cfg(unix)]
mod imp {
    use anyhow::{Result, bail};

    use crate::model::Pid;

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
    unsafe fn errno_location() -> *mut i32 {
        // SAFETY: always returns a valid pointer to the calling thread's errno.
        unsafe { libc::__errno_location() }
    }

    #[cfg(not(target_os = "linux"))]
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

    use crate::model::Pid;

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
