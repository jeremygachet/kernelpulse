//! Owned by T05.
//!
//! Restricting a file or directory to its owner (history database, data folder).

use std::path::Path;

use anyhow::Result;

/// Restricts `path` to its owner: `0700` for a directory, `0600` for a file on Unix; on Windows
/// a protected ACL that grants full control to the current user only, by SID (inheritance from
/// the parent is cut, and children created later inherit the ACL from a directory).
///
/// Idempotent: nothing is written when the permissions are already right.
pub fn restrict_to_owner(path: &Path) -> Result<()> {
    imp::restrict_to_owner(path)
}

/// Whether other users than the owner can write to the directory `path`, which would let them
/// replace the files inside it (the history database, for one). A directory with the sticky bit
/// (such as `/tmp`) does not count: others cannot replace files they do not own there.
///
/// `false` when the path cannot be read, and always `false` on Windows, where access is an ACL
/// that this check does not read (the Windows case is part of the manual validation, T26).
pub fn is_writable_by_others(path: &Path) -> bool {
    imp::is_writable_by_others(path)
}

/// SDDL of the protected DACL with a single entry: full control for the user `sid`, inherited by
/// files and sub-folders (`OICI`).
///
/// The SID is named explicitly because the "owner rights" entry (`OW`) follows the *owner* of the
/// object, and an object created by an elevated process is owned by the Administrators group:
/// the user, whose token has that group deny-only when not elevated, would be locked out. `OW`
/// is only the fallback when the SID of the user cannot be read.
#[cfg_attr(not(windows), allow(dead_code))]
fn owner_only_sddl(sid: Option<&str>) -> String {
    match sid {
        Some(sid) => format!("D:P(A;OICI;FA;;;{sid})"),
        None => "D:P(A;OICI;FA;;;OW)".to_string(),
    }
}

#[cfg(unix)]
mod imp {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use anyhow::{Context, Result};

    pub fn restrict_to_owner(path: &Path) -> Result<()> {
        let meta = std::fs::metadata(path).with_context(|| format!("stat {}", path.display()))?;
        let wanted = if meta.is_dir() { 0o700 } else { 0o600 };
        if meta.permissions().mode() & 0o7777 != wanted {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(wanted))
                .with_context(|| format!("chmod {:o} {}", wanted, path.display()))?;
        }
        Ok(())
    }

    pub fn is_writable_by_others(path: &Path) -> bool {
        const GROUP_OR_OTHERS_WRITE: u32 = 0o022;
        const STICKY: u32 = 0o1000;
        std::fs::metadata(path).is_ok_and(|m| {
            let mode = m.permissions().mode();
            mode & GROUP_OR_OTHERS_WRITE != 0 && mode & STICKY == 0
        })
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use anyhow::{Result, bail};
    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW,
        ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW,
        SDDL_REVISION_1, SE_FILE_OBJECT, SetNamedSecurityInfoW,
    };
    use windows_sys::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl,
        PROTECTED_DACL_SECURITY_INFORMATION,
    };

    /// The DACL of `wide_path` as SDDL text, or `None` if it cannot be read.
    fn current_dacl_sddl(wide_path: &[u16]) -> Option<String> {
        // SAFETY: `wide_path` is a NUL-terminated UTF-16 buffer. The descriptor and the string
        // allocated by the two calls are copied or ignored, then released with LocalFree on
        // every path after their allocation.
        unsafe {
            let mut sd: *mut c_void = std::ptr::null_mut();
            let status = GetNamedSecurityInfoW(
                wide_path.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut sd,
            );
            if status != ERROR_SUCCESS || sd.is_null() {
                return None;
            }
            let mut text: *mut u16 = std::ptr::null_mut();
            let ok = ConvertSecurityDescriptorToStringSecurityDescriptorW(
                sd,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &mut text,
                std::ptr::null_mut(),
            );
            LocalFree(sd);
            if ok == 0 || text.is_null() {
                return None;
            }
            let mut len = 0;
            while *text.add(len) != 0 {
                len += 1;
            }
            let sddl = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
            LocalFree(text.cast::<c_void>());
            Some(sddl)
        }
    }

    pub fn restrict_to_owner(path: &Path) -> Result<()> {
        let wide_path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let sddl_text =
            super::owner_only_sddl(crate::platform::user::windows_sid_string().as_deref());
        // Already right: nothing to write.
        if current_dacl_sddl(&wide_path).as_deref() == Some(sddl_text.as_str()) {
            return Ok(());
        }
        let sddl: Vec<u16> = sddl_text.encode_utf16().chain([0]).collect();

        // SAFETY: both strings are NUL-terminated UTF-16 buffers that outlive the calls. The
        // security descriptor allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW
        // owns the DACL pointer returned by GetSecurityDescriptorDacl; it is used only before
        // the descriptor is released with LocalFree, which happens on every path after the
        // allocation.
        let status = unsafe {
            let mut sd: *mut c_void = std::ptr::null_mut();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                std::ptr::null_mut(),
            ) == 0
            {
                bail!(
                    "cannot build the owner-only security descriptor: {}",
                    std::io::Error::last_os_error()
                );
            }
            let mut present = 0;
            let mut defaulted = 0;
            let mut dacl: *mut ACL = std::ptr::null_mut();
            let status = if GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted)
                == 0
                || present == 0
                || dacl.is_null()
            {
                u32::MAX
            } else {
                SetNamedSecurityInfoW(
                    wide_path.as_ptr(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    dacl,
                    std::ptr::null(),
                )
            };
            LocalFree(sd);
            status
        };
        if status != ERROR_SUCCESS {
            bail!(
                "cannot restrict {} to its owner (Win32 error {status})",
                path.display()
            );
        }
        Ok(())
    }

    pub fn is_writable_by_others(_path: &Path) -> bool {
        false
    }
}

#[cfg(not(any(unix, windows)))]
mod imp {
    use std::path::Path;

    use anyhow::Result;

    pub fn restrict_to_owner(_path: &Path) -> Result<()> {
        Ok(())
    }

    pub fn is_writable_by_others(_path: &Path) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SID: &str = "S-1-5-21-1-2-3-1001";

    /// An object created by an elevated process is owned by the Administrators group: the
    /// "owner rights" entry then names that group, not the user. The DACL names the user.
    #[test]
    fn the_windows_acl_names_the_user_not_the_owner_rights() {
        let sddl = owner_only_sddl(Some(SID));
        assert!(sddl.contains(SID), "{sddl}");
        assert!(!sddl.contains(";OW)"), "{sddl}");
        // Protected (no inheritance from the parent), full control, inherited by children.
        assert_eq!(sddl, format!("D:P(A;OICI;FA;;;{SID})"));
    }

    #[test]
    fn the_owner_rights_entry_is_only_a_fallback_when_the_sid_is_unknown() {
        assert_eq!(owner_only_sddl(None), "D:P(A;OICI;FA;;;OW)");
    }

    #[test]
    fn restricting_twice_leaves_a_file_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("history.db");
        std::fs::write(&file, b"x").unwrap();
        restrict_to_owner(&file).unwrap();
        restrict_to_owner(&file).unwrap();
        restrict_to_owner(dir.path()).unwrap();
        restrict_to_owner(dir.path()).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o7777;
            assert_eq!(mode(&file), 0o600);
            assert_eq!(mode(dir.path()), 0o700);
        }
    }

    /// T23-03: a folder other users can write to lets them replace the files inside.
    #[cfg(unix)]
    #[test]
    fn writable_by_group_or_others_is_detected() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let set = |mode| {
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(mode)).unwrap()
        };
        set(0o700);
        assert!(!is_writable_by_others(dir.path()));
        set(0o755);
        assert!(
            !is_writable_by_others(dir.path()),
            "readable is not writable"
        );
        set(0o770);
        assert!(is_writable_by_others(dir.path()));
        set(0o757);
        assert!(is_writable_by_others(dir.path()));
        // The sticky bit (`/tmp`) stops others from replacing files they do not own.
        set(0o1777);
        assert!(!is_writable_by_others(dir.path()));
        assert!(!is_writable_by_others(&dir.path().join("missing")));
    }
}
