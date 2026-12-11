//! Owned by T13.
//!
//! PID and executable path of the peer of a local connection.
//!
//! The interface uses them to check that the program behind the collector's socket is the
//! collector (R6). The process id comes from the operating system at connection time
//! (`SO_PEERCRED` on Linux, `GetNamedPipeServerProcessId` on Windows, both through
//! `interprocess`); a process id can in theory be reused once its owner exits, which is why the
//! caller checks the path, then the hash, before sending anything.

use std::path::PathBuf;

use interprocess::local_socket::Stream;
use interprocess::local_socket::traits::StreamCommon as _;

/// Process id of the other end of `conn`: the server for a client stream, the client for a
/// stream returned by `accept`.
// The pid is signed on Unix and already a `u32` on Windows.
#[allow(clippy::useless_conversion)]
pub fn peer_pid(conn: &Stream) -> Option<u32> {
    conn.peer_creds()
        .ok()?
        .pid()
        .and_then(|pid| u32::try_from(pid).ok())
}

/// Path of the executable of process `pid`, as the operating system reports it (not
/// canonicalized). `None` when the process is gone or cannot be inspected.
pub fn exe_path_of(pid: u32) -> Option<PathBuf> {
    imp::exe_path_of(pid)
}

#[cfg(target_os = "linux")]
mod imp {
    use std::path::PathBuf;

    pub fn exe_path_of(pid: u32) -> Option<PathBuf> {
        let path = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
        // A binary replaced while it runs reads "<path> (deleted)": it is no longer the file
        // that was installed, so it must not match.
        Some(path)
    }
}

#[cfg(windows)]
mod imp {
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;

    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };

    pub fn exe_path_of(pid: u32) -> Option<PathBuf> {
        // SAFETY: the handle returned by OpenProcess is checked for null, used only by
        // QueryFullProcessImageNameW with a buffer that is owned here and whose capacity is
        // passed in `len` (updated to the number of UTF-16 units written, terminator excluded),
        // and closed on every path after it was opened.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }
            let mut buf = vec![0u16; 32_768];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
            CloseHandle(handle);
            if ok == 0 {
                return None;
            }
            Some(PathBuf::from(std::ffi::OsString::from_wide(
                &buf[..len as usize],
            )))
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod imp {
    use std::path::PathBuf;

    pub fn exe_path_of(_pid: u32) -> Option<PathBuf> {
        None
    }
}
