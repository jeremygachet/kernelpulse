//! Starting a program that outlives the one that starts it: the interface starts the collector
//! this way, and the collector goes on when the window is closed.

use std::io;
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// A program started by [`spawn_detached`].
#[derive(Debug)]
pub struct Detached {
    pub child: Child,
    /// It could not leave the Windows job of the caller, and ends with it: it may stop together
    /// with the program that started the caller.
    pub may_stop_with_parent: bool,
}

/// Starts `exe` without argument, without a shell, without console nor standard streams, and
/// detached: closing the caller, its terminal or its job does not stop it. The working folder is
/// the one of `exe`. The path must be absolute, so that nothing is ever looked up in `PATH`.
/// The child holds none of the caller's own standard streams either: whoever reads them sees
/// their end when the caller ends.
///
/// On Unix the caller has to `wait` for the child, or it stays a zombie once it has ended.
pub fn spawn_detached(exe: &Path) -> io::Result<Detached> {
    let Some(folder) = exe.parent().filter(|_| exe.is_absolute()) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the path of the program must be absolute",
        ));
    };
    let start = |breakaway| {
        let mut command = Command::new(exe);
        command
            .current_dir(folder)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        imp::detach(&mut command, breakaway);
        command.spawn()
    };
    let (child, may_stop_with_parent) = if cfg!(windows) {
        with_breakaway_fallback(start)?
    } else {
        // There is no job to leave: a refusal is final.
        (start(false)?, false)
    };
    Ok(Detached {
        child,
        may_stop_with_parent,
    })
}

/// Calls `attempt` with the order to leave the job of the caller, then without it when the
/// system refuses: a Windows job (a terminal, a launcher) may forbid its processes to leave it.
/// The program started the second way ends with that job: the log says so, and the value returned
/// next to the one of `attempt` is true.
pub fn with_breakaway_fallback<T>(
    mut attempt: impl FnMut(bool) -> io::Result<T>,
) -> io::Result<(T, bool)> {
    match attempt(true) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            let started = attempt(false)?;
            log::warn!(
                "the collector could not leave the job of the interface: it may stop together \
                 with the program that started the interface"
            );
            Ok((started, true))
        }
        result => result.map(|started| (started, false)),
    }
}

#[cfg(windows)]
mod imp {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    use windows_sys::Win32::Foundation::{
        HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation,
    };
    use windows_sys::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS,
    };

    pub fn detach(command: &mut Command, breakaway: bool) {
        let mut flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
        if breakaway {
            flags |= CREATE_BREAKAWAY_FROM_JOB;
        }
        command.creation_flags(flags);
        keep_own_streams();
    }

    /// A started program inherits every inheritable handle of this process, not only the three
    /// streams chosen for it. The streams this process got from its own starter are inheritable:
    /// a pipe among them would stay open for as long as the started program runs. The standard
    /// library duplicates the streams it passes on, so the other programs are not affected.
    fn keep_own_streams() {
        for stream in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: GetStdHandle takes a plain constant and returns a handle value (possibly
            // null or invalid), it does not dereference anything.
            let handle = unsafe { GetStdHandle(stream) };
            if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                continue;
            }
            // SAFETY: `handle` is a standard handle of this process; only its inheritance flag
            // is cleared. A failure (a stream already closed) leaves nothing to inherit.
            unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
        }
    }
}

#[cfg(unix)]
mod imp {
    use std::io;
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    /// A new session: no controlling terminal, so no SIGHUP when one is closed.
    pub fn detach(command: &mut Command, _breakaway: bool) {
        // SAFETY: the closure runs in the child between `fork` and `exec`; it only calls
        // `setsid`, which is async-signal-safe, and builds an error without allocating.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(())
                }
            });
        }
    }
}

/// Other platforms are not targeted.
#[cfg(not(any(unix, windows)))]
mod imp {
    pub fn detach(_command: &mut std::process::Command, _breakaway: bool) {}
}
