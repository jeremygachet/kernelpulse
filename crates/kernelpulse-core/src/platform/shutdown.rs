//! Turning "the system asks the collector to stop" into a flag the loop polls.
//!
//! The collector samples in a loop and keeps per-process rows in memory until their window is
//! full: if the process is simply killed, that window is lost. [`install_handler`] makes
//! SIGINT, SIGTERM and SIGHUP (Linux) or the console control events (Windows: Ctrl+C,
//! Ctrl+Break, closing the console, logoff, shutdown) set an `AtomicBool`; the loop then ends and
//! flushes. Call [`mark_complete`] once the flush is done.

use std::io;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Makes the stop requests of the system set `flag`. Call it once, early in `main`; a second
/// call replaces the flag. The flag is kept for the lifetime of the process.
pub fn install_handler(flag: Arc<AtomicBool>) -> io::Result<()> {
    imp::install_handler(flag)
}

/// Tells the handler that the orderly shutdown is finished. On Windows the system ends the
/// process as soon as its control handler returns, so the handler waits (a few seconds at most)
/// for this call; elsewhere it does nothing.
pub fn mark_complete() {
    imp::mark_complete();
}

#[cfg(unix)]
mod imp {
    use std::io;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

    /// The flag set by the handler: a leaked `Arc<AtomicBool>` (never freed, so the pointer stays
    /// valid for the whole life of the process). Null until [`install_handler`] ran.
    static FLAG: AtomicPtr<AtomicBool> = AtomicPtr::new(std::ptr::null_mut());

    extern "C" fn on_signal(_signal: libc::c_int) {
        let flag = FLAG.load(Ordering::Acquire);
        if !flag.is_null() {
            // SAFETY: `flag` comes from `Arc::into_raw` and is never released, so it points to a
            // live `AtomicBool`; an atomic store is async-signal-safe (no lock, no allocation).
            unsafe { (*flag).store(true, Ordering::Release) };
        }
    }

    pub fn install_handler(flag: Arc<AtomicBool>) -> io::Result<()> {
        FLAG.store(Arc::into_raw(flag).cast_mut(), Ordering::Release);
        // SAFETY: `sigaction` is plain old data for which all-zero is a valid initial value; the
        // fields we need are set below. `sigemptyset` writes into the mask we own.
        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        action.sa_sigaction = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART;
        // SAFETY: `action.sa_mask` is a valid, exclusively borrowed `sigset_t`.
        unsafe { libc::sigemptyset(&mut action.sa_mask) };
        for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
            // SAFETY: `action` is fully initialised and `on_signal` has the handler signature;
            // the old action is not wanted (null).
            let r = unsafe { libc::sigaction(signal, &action, std::ptr::null_mut()) };
            if r != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }

    pub fn mark_complete() {}
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
    use std::time::{Duration, Instant};

    use windows_sys::Win32::System::Console::{
        CTRL_BREAK_EVENT, CTRL_C_EVENT, CTRL_CLOSE_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT,
        SetConsoleCtrlHandler,
    };

    /// See the Unix implementation: a leaked `Arc<AtomicBool>`.
    static FLAG: AtomicPtr<AtomicBool> = AtomicPtr::new(std::ptr::null_mut());
    static COMPLETE: AtomicBool = AtomicBool::new(false);
    /// Windows gives a control handler about five seconds before it ends the process anyway.
    const WAIT_FOR_COMPLETION: Duration = Duration::from_secs(4);

    /// Console control handler: records the request and, for close, logoff and shutdown events,
    /// holds the OS back until the main loop has flushed.
    ///
    /// # Safety
    ///
    /// Only meant to be registered through `SetConsoleCtrlHandler`, which calls it on a thread
    /// of its own with a control event code. It reads `FLAG`, which is either null or a pointer
    /// leaked by `install_handler` and never released.
    unsafe extern "system" fn on_event(event: u32) -> i32 {
        let known = matches!(
            event,
            CTRL_C_EVENT
                | CTRL_BREAK_EVENT
                | CTRL_CLOSE_EVENT
                | CTRL_LOGOFF_EVENT
                | CTRL_SHUTDOWN_EVENT
        );
        if !known {
            return 0;
        }
        let flag = FLAG.load(Ordering::Acquire);
        if !flag.is_null() {
            // SAFETY: `flag` comes from `Arc::into_raw` and is never released.
            unsafe { (*flag).store(true, Ordering::Release) };
        }
        // Closing, logoff and shutdown end the process when this function returns: hold it back
        // until the loop has flushed.
        if matches!(
            event,
            CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT
        ) {
            let deadline = Instant::now() + WAIT_FOR_COMPLETION;
            while !COMPLETE.load(Ordering::Acquire) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        1
    }

    pub fn install_handler(flag: Arc<AtomicBool>) -> io::Result<()> {
        FLAG.store(Arc::into_raw(flag).cast_mut(), Ordering::Release);
        // SAFETY: `on_event` has the `HandlerRoutine` signature and lives for the whole process.
        let ok = unsafe { SetConsoleCtrlHandler(Some(on_event), 1) };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub fn mark_complete() {
        COMPLETE.store(true, Ordering::Release);
    }
}

/// Other platforms are not targeted.
#[cfg(not(any(unix, windows)))]
mod imp {
    use std::io;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    pub fn install_handler(_flag: Arc<AtomicBool>) -> io::Result<()> {
        Ok(())
    }

    pub fn mark_complete() {}
}
