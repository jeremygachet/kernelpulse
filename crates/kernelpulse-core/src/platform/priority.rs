//! Owned by T04.
//!
//! Lowering the priority of the calling thread / process (CPU and I/O).
//!
//! The collector must never get in the way of the user: it runs at a low CPU priority and with
//! idle I/O. On Linux the `nice` value and the I/O priority belong to a *thread*; threads
//! created later inherit them, so call [`lower_own_priority`] early in `main`, before spawning.

use anyhow::Result;

/// Lowers the priority of the whole collector: CPU and I/O.
///
/// Linux: `nice` 10 (left alone when already 10 or more) and the idle I/O class.
/// Windows: below-normal priority class, then background processing mode (low I/O and memory
/// priority). Both steps are attempted; the first failure is reported.
pub fn lower_own_priority() -> Result<()> {
    imp::lower_own_priority()
}

/// `nice` value of the calling thread (Linux). `None` where the notion does not exist
/// (Windows) or when it cannot be read. Safe wrapper of `getpriority`, mainly for tests.
pub fn current_nice() -> Option<i32> {
    imp::current_nice()
}

/// Lowers the I/O priority of the calling thread only (idle class on Linux, background mode on
/// Windows). For background workers such as the executable hasher of T29.
pub fn lower_thread_io_priority() -> Result<()> {
    imp::lower_thread_io_priority()
}

#[cfg(target_os = "linux")]
mod imp {
    use anyhow::{Result, anyhow};

    /// `nice` value the collector runs at.
    const TARGET_NICE: i32 = 10;
    /// `IOPRIO_WHO_PROCESS`: `who = 0` designates the calling thread.
    const IOPRIO_WHO_PROCESS: libc::c_long = 1;
    /// `IOPRIO_CLASS_IDLE` shifted by `IOPRIO_CLASS_SHIFT` (13), priority data 0.
    const IOPRIO_IDLE: libc::c_long = 3 << 13;

    pub fn lower_own_priority() -> Result<()> {
        let nice = lower_nice();
        let io = lower_thread_io_priority();
        nice.and(io)
    }

    fn lower_nice() -> Result<()> {
        if current_nice().is_some_and(|n| n >= TARGET_NICE) {
            return Ok(());
        }
        // SAFETY: setpriority takes plain integers and has no memory-safety preconditions;
        // `who = 0` is the calling thread.
        let r = unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, TARGET_NICE) };
        if r == 0 {
            Ok(())
        } else {
            Err(anyhow!(
                "setpriority failed: {}",
                std::io::Error::last_os_error()
            ))
        }
    }

    pub fn current_nice() -> Option<i32> {
        // SAFETY: `__errno_location` returns the valid thread-local errno slot; getpriority takes
        // plain integers. -1 is a legitimate nice value, hence the errno reset before the call.
        unsafe {
            *libc::__errno_location() = 0;
            let n = libc::getpriority(libc::PRIO_PROCESS, 0);
            if n == -1 && *libc::__errno_location() != 0 {
                None
            } else {
                Some(n)
            }
        }
    }

    pub fn lower_thread_io_priority() -> Result<()> {
        // SAFETY: ioprio_set takes three plain integers; no pointer is involved.
        let r = unsafe { libc::syscall(libc::SYS_ioprio_set, IOPRIO_WHO_PROCESS, 0, IOPRIO_IDLE) };
        if r == 0 {
            Ok(())
        } else {
            Err(anyhow!(
                "ioprio_set failed: {}",
                std::io::Error::last_os_error()
            ))
        }
    }
}

#[cfg(windows)]
mod imp {
    use anyhow::{Result, anyhow};
    use windows_sys::Win32::System::Threading::{
        BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetCurrentThread,
        PROCESS_MODE_BACKGROUND_BEGIN, SetPriorityClass, SetThreadPriority,
        THREAD_MODE_BACKGROUND_BEGIN,
    };

    /// `ERROR_PROCESS_MODE_ALREADY_BACKGROUND`: the process is already in background mode.
    const ALREADY_BACKGROUND: i32 = 402;
    /// `ERROR_THREAD_MODE_ALREADY_BACKGROUND`: the thread is already in background mode.
    const ERROR_THREAD_MODE_ALREADY_BACKGROUND: i32 = 400;

    pub fn lower_own_priority() -> Result<()> {
        // SAFETY: GetCurrentProcess returns a pseudo-handle that needs no closing; the class
        // flags are plain integers.
        let class = unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) };
        let class = if class == 0 {
            Err(anyhow!(
                "SetPriorityClass(below normal) failed: {}",
                std::io::Error::last_os_error()
            ))
        } else {
            Ok(())
        };
        // SAFETY: same as above.
        let background =
            unsafe { SetPriorityClass(GetCurrentProcess(), PROCESS_MODE_BACKGROUND_BEGIN) };
        let background = if background == 0 {
            let e = std::io::Error::last_os_error();
            if e.raw_os_error() == Some(ALREADY_BACKGROUND) {
                Ok(())
            } else {
                Err(anyhow!("SetPriorityClass(background) failed: {e}"))
            }
        } else {
            Ok(())
        };
        class.and(background)
    }

    pub fn current_nice() -> Option<i32> {
        None
    }

    pub fn lower_thread_io_priority() -> Result<()> {
        // SAFETY: GetCurrentThread returns a pseudo-handle that needs no closing.
        let r = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
        if r != 0 {
            return Ok(());
        }
        let e = std::io::Error::last_os_error();
        if e.raw_os_error() == Some(ERROR_THREAD_MODE_ALREADY_BACKGROUND) {
            Ok(())
        } else {
            Err(anyhow!("SetThreadPriority(background) failed: {e}"))
        }
    }
}

/// Other platforms are not targeted: nothing to lower.
#[cfg(not(any(target_os = "linux", windows)))]
mod imp {
    use anyhow::Result;

    pub fn lower_own_priority() -> Result<()> {
        Ok(())
    }

    pub fn current_nice() -> Option<i32> {
        None
    }

    pub fn lower_thread_io_priority() -> Result<()> {
        Ok(())
    }
}
