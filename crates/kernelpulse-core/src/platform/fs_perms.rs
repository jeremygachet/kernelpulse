//! Owned by T05.
//!
//! Restricting a file or directory to its owner (history database, data folder).

use std::path::Path;

use anyhow::Result;

/// Restricts `path` to its owner: `0700` for a directory, `0600` for a file on Unix; on Windows
/// a protected ACL that grants full control to the owner only (inheritance from the parent is
/// cut, and children created later inherit the owner-only ACL from a directory).
///
/// Idempotent: nothing is written when the permissions are already right.
pub fn restrict_to_owner(path: &Path) -> Result<()> {
    imp::restrict_to_owner(path)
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
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use anyhow::{Result, bail};
    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT,
        SetNamedSecurityInfoW,
    };
    use windows_sys::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl,
        PROTECTED_DACL_SECURITY_INFORMATION,
    };

    /// Protected DACL with a single entry: full control for the owner (`OW`, the "owner
    /// rights" well-known SID), inherited by files and sub-folders (`OICI`).
    const OWNER_ONLY_SDDL: &str = "D:P(A;OICI;FA;;;OW)";

    pub fn restrict_to_owner(path: &Path) -> Result<()> {
        let wide_path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let sddl: Vec<u16> = OWNER_ONLY_SDDL.encode_utf16().chain([0]).collect();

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
}

#[cfg(not(any(unix, windows)))]
mod imp {
    use std::path::Path;

    use anyhow::Result;

    pub fn restrict_to_owner(_path: &Path) -> Result<()> {
        Ok(())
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
}
