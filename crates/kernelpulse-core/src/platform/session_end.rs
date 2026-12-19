//! The end of the Windows session (logoff, restart, shutdown) for a windowless process.
//!
//! The collector has no console, so it gets no console control event when the session ends:
//! Windows sends `WM_QUERYENDSESSION` then `WM_ENDSESSION` to the top-level windows instead.
//! [`watch`] creates a hidden top-level window on a thread of its own (a message-only window,
//! `HWND_MESSAGE`, would not receive these broadcasts). When the session really ends, it raises
//! the same stop flag as [`super::shutdown`], then holds the system back until the final flush
//! is done ([`super::shutdown::wait_complete`]), [`SESSION_END_WAIT`] at most: Windows ends the
//! process as soon as the handler returns.
//!
//! Elsewhere [`watch`] does nothing: SIGTERM and SIGHUP already cover the end of the session.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Longest time the end of the session is held back for the final flush. Windows gives a
/// handler about five seconds before it ends the process anyway (same bound as the console
/// handler of [`super::shutdown`]).
pub const SESSION_END_WAIT: Duration = Duration::from_secs(4);

/// What the window does when the session ends: ask the collector loop to stop (`stop`), then
/// wait for the end of its flush with `wait`, given [`SESSION_END_WAIT`]. Returns what `wait`
/// returned: true when the flush finished in time.
pub fn on_session_end(stop: &AtomicBool, wait: impl FnOnce(Duration) -> bool) -> bool {
    stop.store(true, Ordering::Release);
    wait(SESSION_END_WAIT)
}

/// Watches for the end of the session and sets `stop` when it comes (Windows; does nothing
/// elsewhere). Call it once, after [`super::shutdown::install_handler`]; a second call is
/// ignored. Fails when the window cannot be created.
pub fn watch(stop: Arc<AtomicBool>) -> io::Result<()> {
    imp::watch(stop)
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, OnceLock, mpsc};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassW,
        WM_ENDSESSION, WM_QUERYENDSESSION, WNDCLASSW, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
    };

    use crate::platform::shutdown::{StopReason, record_stop, wait_complete};

    /// The stop flag shared with the collector loop, set once by [`watch`].
    static STOP: OnceLock<Arc<AtomicBool>> = OnceLock::new();

    /// Window procedure of the hidden window; runs on the window's own thread.
    extern "system" fn window_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            // Never veto the end of the session.
            WM_QUERYENDSESSION => 1,
            WM_ENDSESSION => {
                // `wparam` is false when the end of the session was cancelled.
                if wparam != 0
                    && let Some(stop) = STOP.get()
                {
                    record_stop(StopReason::SessionEnd);
                    if !super::on_session_end(stop, wait_complete) {
                        log::warn!("the session ended before the history was written");
                    }
                }
                0
            }
            // SAFETY: the arguments are the ones Windows passed to this window procedure,
            // handed back unchanged for the default handling.
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    pub fn watch(stop: Arc<AtomicBool>) -> io::Result<()> {
        if STOP.set(stop).is_err() {
            return Ok(());
        }
        let (ready_tx, ready_rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("session-end".into())
            .spawn(move || window_thread(&ready_tx))?;
        ready_rx
            .recv()
            .unwrap_or_else(|_| Err(io::Error::other("the session-end thread ended")))
    }

    /// Creates the hidden window, reports the outcome on `ready`, then pumps its messages for
    /// the rest of the process. A window belongs to the thread that created it: both happen here.
    fn window_thread(ready: &mpsc::Sender<io::Result<()>>) {
        let class_name: Vec<u16> = "KernelPulseSessionEnd\0".encode_utf16().collect();
        // SAFETY: `class_name` is a NUL-terminated UTF-16 string that outlives the window (this
        // function never returns while the window exists); `window_proc` has the WNDPROC
        // signature and lives for the whole process; every other pointer is null, which these
        // calls accept (no icon, cursor, brush, menu, parent or creation data). The window has
        // no WS_VISIBLE style: it is never shown. `msg` is a valid, exclusively borrowed MSG
        // for `GetMessageW` to fill, then read by `DispatchMessageW`.
        unsafe {
            let instance = GetModuleHandleW(std::ptr::null());
            let class = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(window_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: instance,
                hIcon: std::ptr::null_mut(),
                hCursor: std::ptr::null_mut(),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class_name.as_ptr(),
            };
            let hwnd = if RegisterClassW(&class) == 0 {
                std::ptr::null_mut()
            } else {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    class_name.as_ptr(),
                    class_name.as_ptr(),
                    WS_OVERLAPPED,
                    0,
                    0,
                    0,
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    instance,
                    std::ptr::null(),
                )
            };
            if hwnd.is_null() {
                let _ = ready.send(Err(io::Error::last_os_error()));
                return;
            }
            let _ = ready.send(Ok(()));
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                DispatchMessageW(&msg);
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::io;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    pub fn watch(_stop: Arc<AtomicBool>) -> io::Result<()> {
        Ok(())
    }
}
