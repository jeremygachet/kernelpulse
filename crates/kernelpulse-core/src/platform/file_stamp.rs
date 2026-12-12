//! Owned by the identity follow-up (T23-02).
//!
//! A fingerprint of a file's content for caching purposes. Size and modification time alone are
//! not enough: the modification time can be set back by hand, so a same-size rewrite goes
//! unnoticed. The fingerprint adds what the file system maintains on its own: the change time
//! (`st_ctime` on Unix, `ChangeTime` on Windows) and the identity of the file (device and inode,
//! volume serial number and file index).

use std::path::Path;
use std::time::SystemTime;

/// What identifies the current content of a file. Two stamps of the same path are equal only if
/// the file was not written, replaced or had its times touched in between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    size: u64,
    modified: Option<SystemTime>,
    /// Change time (nanoseconds on Unix, 100 ns units on Windows); `None` if unavailable.
    changed: Option<i128>,
    /// Device and inode (Unix), volume serial number and file index (Windows).
    file_id: Option<(u64, u64)>,
}

/// The stamp of the file at `path`, `None` when it cannot be examined (missing, no access).
pub fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    let (changed, file_id) = imp::extra(path, &meta);
    Some(FileStamp {
        size: meta.len(),
        modified: meta.modified().ok(),
        changed,
        file_id,
    })
}

#[cfg(unix)]
mod imp {
    use std::fs::Metadata;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    pub fn extra(_path: &Path, meta: &Metadata) -> (Option<i128>, Option<(u64, u64)>) {
        let changed = i128::from(meta.ctime()) * 1_000_000_000 + i128::from(meta.ctime_nsec());
        (Some(changed), Some((meta.dev(), meta.ino())))
    }
}

#[cfg(windows)]
mod imp {
    use std::fs::Metadata;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_BASIC_INFO,
        FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileBasicInfo,
        GetFileInformationByHandle, GetFileInformationByHandleEx, OPEN_EXISTING,
    };

    pub fn extra(path: &Path, _meta: &Metadata) -> (Option<i128>, Option<(u64, u64)>) {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `wide` is a NUL-terminated UTF-16 buffer; the other arguments are plain flags.
        // Only the attributes are requested and every sharing mode is allowed, so the call
        // neither fails on nor blocks a running executable.
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return (None, None);
        }
        // SAFETY: both structures are plain data that the calls fill in; `handle` is valid and
        // closed exactly once below.
        let result = unsafe {
            let mut basic: FILE_BASIC_INFO = std::mem::zeroed();
            let basic_ok = GetFileInformationByHandleEx(
                handle,
                FileBasicInfo,
                (&mut basic as *mut FILE_BASIC_INFO).cast(),
                std::mem::size_of::<FILE_BASIC_INFO>() as u32,
            ) != 0;
            let mut info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
            let info_ok = GetFileInformationByHandle(handle, &mut info) != 0;
            CloseHandle(handle);
            (
                basic_ok.then_some(i128::from(basic.ChangeTime)),
                info_ok.then_some((
                    u64::from(info.dwVolumeSerialNumber),
                    (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
                )),
            )
        };
        result
    }
}

#[cfg(not(any(unix, windows)))]
mod imp {
    use std::fs::Metadata;
    use std::path::Path;

    pub fn extra(_path: &Path, _meta: &Metadata) -> (Option<i128>, Option<(u64, u64)>) {
        (None, None)
    }
}
