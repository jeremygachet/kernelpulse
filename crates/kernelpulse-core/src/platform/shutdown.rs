//! Turning "the system asks the collector to stop" into a flag the loop polls.
//!
//! The collector samples in a loop and keeps per-process rows in memory until their window is
//! full: if the process is simply killed, that window is lost. [`install_handler`] makes
//! SIGINT, SIGTERM and SIGHUP (Linux) or the console control events (Windows: Ctrl+C,
//! Ctrl+Break, closing the console, logoff, shutdown) set an `AtomicBool`; the loop then ends and
//! flushes. Call [`mark_complete`] once the flush is done. Why the stop was asked is kept for
//! the log ([`stop_reason`]).
//!
//! On Windows the console handler and the hidden window of [`super::session_end`] both hold the
//! system back until that call, through the shared [`wait_complete`].

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

/// Set by [`mark_complete`]: the orderly shutdown (final flush included) is finished.
static COMPLETE: AtomicBool = AtomicBool::new(false);
/// How often a waiter looks at the completion flag.
const POLL: Duration = Duration::from_millis(25);
/// Why the process was asked to stop (see [`stop_reason`]).
static REASON: StopRecord = StopRecord::new();

/// Who asked the process to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// Ctrl+C or Ctrl+Break.
    Interrupt,
    /// The terminal or the console was closed.
    Closed,
    /// Logoff, restart or shutdown.
    SessionEnd,
    /// A polite request of another program (`kill`, the service manager).
    Request,
}

impl StopReason {
    const ALL: [Self; 4] = [
        Self::Interrupt,
        Self::Closed,
        Self::SessionEnd,
        Self::Request,
    ];

    /// The reason behind a Unix signal (the numbers of SIGHUP and SIGINT are the same on every
    /// Unix); any other handled signal is a request.
    pub const fn of_signal(signal: i32) -> Self {
        match signal {
            1 => Self::Closed,
            2 => Self::Interrupt,
            _ => Self::Request,
        }
    }

    /// The reason behind a Windows console control event; `None` for an event that does not ask
    /// to stop.
    pub const fn of_console_event(event: u32) -> Option<Self> {
        match event {
            // CTRL_C_EVENT, CTRL_BREAK_EVENT
            0 | 1 => Some(Self::Interrupt),
            // CTRL_CLOSE_EVENT
            2 => Some(Self::Closed),
            // CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT
            5 | 6 => Some(Self::SessionEnd),
            _ => None,
        }
    }
}

impl std::fmt::Display for StopReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Interrupt => "Ctrl+C",
            Self::Closed => "the terminal was closed",
            Self::SessionEnd => "the session is ending",
            Self::Request => "stop requested",
        })
    }
}

/// The first reason given for a stop: the system may announce the same stop several times. One
/// atomic, so that a signal handler can write it.
pub struct StopRecord(AtomicU8);

impl StopRecord {
    pub const fn new() -> Self {
        Self(AtomicU8::new(0))
    }

    /// Keeps `reason` unless one is already there.
    pub fn set(&self, reason: StopReason) {
        // 0 is "none": the reasons count from 1.
        let code = reason as u8 + 1;
        let _ = self
            .0
            .compare_exchange(0, code, Ordering::AcqRel, Ordering::Acquire);
    }

    pub fn get(&self) -> Option<StopReason> {
        let index = usize::from(self.0.load(Ordering::Acquire)).checked_sub(1)?;
        StopReason::ALL.get(index).copied()
    }
}

impl Default for StopRecord {
    fn default() -> Self {
        Self::new()
    }
}

/// Keeps why the process is about to stop, for [`stop_reason`]. Call it before raising the flag.
pub fn record_stop(reason: StopReason) {
    REASON.set(reason);
}

/// Why the process was asked to stop; `None` when nothing recorded it.
pub fn stop_reason() -> Option<StopReason> {
    REASON.get()
}

/// Makes the stop requests of the system set `flag`. Call it once, early in `main`; a second
/// call replaces the flag. The flag is kept for the lifetime of the process.
pub fn install_handler(flag: Arc<AtomicBool>) -> io::Result<()> {
    imp::install_handler(flag)
}

/// Tells the handler that the orderly shutdown is finished. On Windows the system ends the
/// process as soon as its control handler (or the session-end window) returns, so the handler
/// waits (a few seconds at most) for this call through [`wait_complete`]; elsewhere nobody
/// waits for it.
pub fn mark_complete() {
    COMPLETE.store(true, Ordering::Release);
}

/// Waits until [`mark_complete`] has been called, `timeout` at most. Returns true when it was.
/// Used by the handlers that must not return before the final flush (Windows: the console
/// control handler and the session-end window, since the system ends the process when they
/// return).
pub fn wait_complete(timeout: Duration) -> bool {
    wait_until_set(&COMPLETE, timeout)
}

/// Waits until `flag` is set, `timeout` at most; true when it was. Polls, so that it can run on
/// a thread the system lends to a handler (no lock is held).
pub fn wait_until_set(flag: &AtomicBool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if flag.load(Ordering::Acquire) {
            return true;
        }
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        std::thread::sleep(POLL.min(deadline - now));
    }
}

#[cfg(unix)]
mod imp {
    use std::io;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

    /// The flag set by the handler: a leaked `Arc<AtomicBool>` (never freed, so the pointer stays
    /// valid for the whole life of the process). Null until [`install_handler`] ran.
    static FLAG: AtomicPtr<AtomicBool> = AtomicPtr::new(std::ptr::null_mut());

    extern "C" fn on_signal(signal: libc::c_int) {
        // Async-signal-safe: one atomic exchange.
        super::record_stop(super::StopReason::of_signal(signal));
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
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
    use std::time::Duration;

    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;

    use super::StopReason;

    /// See the Unix implementation: a leaked `Arc<AtomicBool>`.
    static FLAG: AtomicPtr<AtomicBool> = AtomicPtr::new(std::ptr::null_mut());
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
        let Some(reason) = StopReason::of_console_event(event) else {
            return 0;
        };
        super::record_stop(reason);
        let flag = FLAG.load(Ordering::Acquire);
        if !flag.is_null() {
            // SAFETY: `flag` comes from `Arc::into_raw` and is never released.
            unsafe { (*flag).store(true, Ordering::Release) };
        }
        // Closing, logoff and shutdown end the process when this function returns: hold it back
        // until the loop has flushed.
        if matches!(reason, StopReason::Closed | StopReason::SessionEnd) {
            super::wait_complete(WAIT_FOR_COMPLETION);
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
}
