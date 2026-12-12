//! Identity of the current user: used to name the IPC socket / pipe and to set its permissions.
//!
//! Owned by T01; T18 only adds `is_elevated`.

/// Numeric user id on Unix; `None` on Windows.
pub fn current_uid() -> Option<u32> {
    #[cfg(unix)]
    {
        // SAFETY: getuid has no preconditions and cannot fail.
        Some(unsafe { libc::getuid() })
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// Whether the process runs with administrator rights: effective UID 0 on Unix, an elevated
/// token on Windows.
pub fn is_elevated() -> bool {
    #[cfg(unix)]
    {
        // SAFETY: geteuid has no preconditions and cannot fail.
        unsafe { libc::geteuid() == 0 }
    }
    #[cfg(windows)]
    {
        windows_is_elevated()
    }
}

#[cfg(windows)]
fn windows_is_elevated() -> bool {
    use std::ffi::c_void;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    // SAFETY: the out-buffer is a TOKEN_ELEVATION owned by this function with the size passed to
    // the API; the token handle is closed on every path.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut returned = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast::<c_void>(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

/// Stable identifier of the current user, safe to embed in a socket or pipe name: only ASCII
/// letters, digits, `-` and `_`. The UID on Unix; the SID of the process token on
/// Windows (the user name only if the SID cannot be read). Never empty.
pub fn current_user_key() -> String {
    let raw = user_key_raw();
    let key: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if key.is_empty() {
        "unknown".to_string()
    } else {
        key
    }
}

#[cfg(unix)]
fn user_key_raw() -> String {
    current_uid().map(|u| u.to_string()).unwrap_or_default()
}

#[cfg(windows)]
fn user_key_raw() -> String {
    compose_user_key(windows_sid_string(), std::env::var("USERNAME").ok())
}

/// The key of a Windows user: the SID alone, which identifies the user whatever the environment
/// of the process. `USERNAME` is inherited and can be unset, empty, differently cased or
/// forged, so it is only a last resort when the SID cannot be read; the collector and the
/// interface must derive the same pipe name.
#[cfg_attr(not(windows), allow(dead_code))]
fn compose_user_key(sid: Option<String>, name: Option<String>) -> String {
    sid.filter(|s| !s.is_empty())
        .or(name)
        .unwrap_or_default()
}

/// SID of the user of the current process token, as a string (`S-1-5-21-...`).
#[cfg(windows)]
fn windows_sid_string() -> Option<String> {
    use std::ffi::c_void;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    // SAFETY: every pointer passed to the API points to memory owned by this function and valid
    // for the stated size; the token handle is closed on every path; the string allocated by
    // ConvertSidToStringSidW is copied then released with LocalFree.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let mut needed = 0u32;
        // First call: ask for the size of the TOKEN_USER buffer.
        GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        if needed == 0 {
            CloseHandle(token);
            return None;
        }
        // u64 elements: TOKEN_USER contains pointers and needs 8-byte alignment.
        let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr().cast::<c_void>(),
            needed,
            &mut needed,
        );
        CloseHandle(token);
        if ok == 0 {
            return None;
        }
        let user = &*buf.as_ptr().cast::<TOKEN_USER>();
        let mut wide: *mut u16 = std::ptr::null_mut();
        if ConvertSidToStringSidW(user.User.Sid, &mut wide) == 0 || wide.is_null() {
            return None;
        }
        let mut len = 0;
        while *wide.add(len) != 0 {
            len += 1;
        }
        let sid = String::from_utf16_lossy(std::slice::from_raw_parts(wide, len));
        LocalFree(wide.cast::<c_void>());
        Some(sid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SID: &str = "S-1-5-21-1-2-3-1001";

    /// The SID alone names the user: the `USERNAME` variable is inherited, so it can be unset,
    /// empty, differently cased or forged, and the GUI and the collector must still agree.
    #[test]
    fn the_sid_alone_names_the_windows_user() {
        let sid = || Some(SID.to_string());
        let expected = compose_user_key(sid(), Some("Alice".to_string()));
        assert_eq!(expected, SID);
        for name in [
            None,
            Some(String::new()),
            Some("alice".to_string()),
            Some("mallory".to_string()),
        ] {
            assert_eq!(compose_user_key(sid(), name), expected);
        }
    }

    #[test]
    fn the_name_is_only_a_fallback_when_the_sid_is_unavailable() {
        assert_eq!(compose_user_key(None, Some("Alice".to_string())), "Alice");
        assert_eq!(compose_user_key(None, None), "");
    }
}
