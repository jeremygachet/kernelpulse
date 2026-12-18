//! Starting a program that outlives the one that starts it: the interface starts the collector
//! this way, and the collector goes on when the window is closed.

use std::io;
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// Starts `exe` without argument, without a shell, without console nor standard streams, and
/// detached: closing the caller, its terminal or its job does not stop it. The working folder is
/// the one of `exe`. The path must be absolute, so that nothing is ever looked up in `PATH`.
///
/// On Unix the caller has to `wait` for the child, or it stays a zombie once it has ended.
pub fn spawn_detached(exe: &Path) -> io::Result<Child> {
    let Some(folder) = exe.parent().filter(|_| exe.is_absolute()) else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the path of the program must be absolute",
        ));
    };
    with_breakaway_fallback(|breakaway| {
        let mut command = Command::new(exe);
        command
            .current_dir(folder)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        imp::detach(&mut command, breakaway);
        command.spawn()
    })
}

/// Calls `attempt` with the order to leave the job of the caller, then without it when the
/// system refuses: a Windows job (a terminal, a launcher) may forbid its processes to leave it.
/// The program started the second way ends with that job.
pub fn with_breakaway_fallback<T>(mut attempt: impl FnMut(bool) -> io::Result<T>) -> io::Result<T> {
    match attempt(true) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => attempt(false),
        result => result,
    }
}

#[cfg(windows)]
mod imp {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    use windows_sys::Win32::System::Threading::{
        CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS,
    };

    pub fn detach(command: &mut Command, breakaway: bool) {
        let mut flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
        if breakaway {
            flags |= CREATE_BREAKAWAY_FROM_JOB;
        }
        command.creation_flags(flags);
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
