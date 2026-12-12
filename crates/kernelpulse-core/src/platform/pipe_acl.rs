//! Owned by T13.
//!
//! Owner-only access control of the named pipe (Windows).
//!
//! The pipe of the collector must be reachable by the current user and nobody else: the default
//! access control list of a pipe also lets other accounts read it. The descriptor built here has
//! a single entry, full control for the owner, and is protected from inheritance. It is the
//! same descriptor as `fs_perms::restrict_to_owner` gives to the history database.

/// SDDL of a protected DACL with one entry: generic-all for the owner (`OW`, the "owner rights"
/// well-known SID).
#[cfg(windows)]
const OWNER_ONLY_SDDL: &str = "D:P(A;;GA;;;OW)";

/// Security descriptor to give to the listener of the pipe.
#[cfg(windows)]
pub fn owner_only_descriptor()
-> std::io::Result<interprocess::os::windows::security_descriptor::SecurityDescriptor> {
    use std::ffi::c_void;
    use std::io;

    use interprocess::os::windows::security_descriptor::{
        AsSecurityDescriptorExt, BorrowedSecurityDescriptor, SecurityDescriptor,
    };
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };

    let sddl: Vec<u16> = OWNER_ONLY_SDDL.encode_utf16().chain([0]).collect();
    // SAFETY: the SDDL is a NUL-terminated UTF-16 buffer that outlives the call. The
    // self-relative descriptor allocated by the API is copied into an owned descriptor
    // (`to_owned_sd`) before it is released with LocalFree, on every path after the allocation.
    unsafe {
        let mut raw: *mut c_void = std::ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut raw,
            std::ptr::null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let owned: io::Result<SecurityDescriptor> =
            BorrowedSecurityDescriptor::from_ptr(raw.cast_const()).to_owned_sd();
        LocalFree(raw);
        owned
    }
}

/// Cancels every pending read and write on the named pipe whose handle value is `handle`,
/// whichever thread started them. Named pipes have no I/O timeouts: the transport cancels the
/// operation that outlived its deadline, which then fails.
///
/// The handle is a plain number here, so a stale one cannot cause memory unsafety, only a
/// useless (or misdirected) cancellation: the watchdog that calls this is stopped before the pipe
/// is closed.
#[cfg(windows)]
pub fn cancel_pending_io(handle: usize) {
    use windows_sys::Win32::System::IO::CancelIoEx;

    // SAFETY: CancelIoEx takes the handle by value and, with a null OVERLAPPED, asks for every
    // pending request on it to be cancelled; it reads and writes no memory of ours. The result
    // is ignored on purpose: "nothing to cancel" is the normal outcome when the operation ended
    // just before the deadline.
    unsafe {
        CancelIoEx(handle as *mut std::ffi::c_void, std::ptr::null());
    }
}

#[cfg(test)]
mod tests {
    use super::user_only_sddl;

    #[test]
    fn descriptor_names_the_user_sid_not_the_owner_rights() {
        // CR50: "owner rights" follows the owner the system picks when the pipe is created,
        // which is the Administrators group for an elevated token. The user is named instead.
        let sddl = user_only_sddl("S-1-5-21-1004336348-1177238915-682003330-1001").unwrap();
        assert_eq!(
            sddl,
            "D:P(A;;GA;;;S-1-5-21-1004336348-1177238915-682003330-1001)"
        );
        assert!(!sddl.contains("OW"));
    }

    #[test]
    fn descriptor_refuses_anything_that_is_not_a_sid() {
        for bad in [
            "",
            "OW",
            "S-1-5-21-1)(A;;GA;;;WD",
            "S-1-5-21 -1",
            "(A;;GA;;;WD)",
        ] {
            assert_eq!(user_only_sddl(bad), None, "{bad:?}");
        }
    }
}
