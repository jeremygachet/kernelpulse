//! Owned by T04 (review fix CR21).
//!
//! Giving a windowless Windows program the console of the terminal that started it.
//!
//! The collector is built for the GUI subsystem so that autostart never flashes a console
//! window; the price is that `println!` and `eprintln!` go nowhere, even when it is started
//! from `cmd` or PowerShell with `--install-autostart`. [`attach_parent_console`] connects the
//! standard output and error that are missing to the parent's console. It does nothing
//! elsewhere, and nothing for a stream that is already redirected (to a file or a pipe).

/// Connects the missing standard output and error to the console of the parent process, if it
/// has one. Call it first thing in `main` when the program has command-line arguments. Best
/// effort: failures are ignored (there is nowhere to report them).
pub fn attach_parent_console() {
    imp::attach_parent_console();
}

#[cfg(windows)]
mod imp {
    use std::fs::OpenOptions;
    use std::os::windows::io::IntoRawHandle;

    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
        SetStdHandle,
    };

    fn missing(handle: HANDLE) -> bool {
        handle.is_null() || handle == INVALID_HANDLE_VALUE
    }

    pub fn attach_parent_console() {
        let streams = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE];
        // SAFETY: GetStdHandle takes a plain constant and returns a handle value (possibly
        // null or invalid), it does not dereference anything.
        let needs: Vec<_> = streams
            .into_iter()
            .filter(|&s| missing(unsafe { GetStdHandle(s) }))
            .collect();
        if needs.is_empty() {
            return;
        }
        // SAFETY: AttachConsole takes a plain process id (or the parent constant).
        if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } == 0 {
            // No parent console (started from Explorer, or by the autostart): stay silent.
            return;
        }
        let Ok(console) = OpenOptions::new().write(true).open("CONOUT$") else {
            return;
        };
        // Leaked on purpose: the handle must stay open for as long as the process runs.
        let console = console.into_raw_handle();
        for stream in needs {
            // SAFETY: `console` is a valid, open console handle that is never closed.
            unsafe { SetStdHandle(stream, console as HANDLE) };
        }
    }
}

/// Elsewhere the program is a console program already.
#[cfg(not(windows))]
mod imp {
    pub fn attach_parent_console() {}
}
