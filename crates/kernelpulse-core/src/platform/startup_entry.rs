//! The entry that starts the collector with the session, as the system has it: the value of the
//! `Run` key (Windows) or the `.desktop` file (Linux). Only looked at here, never written: the
//! collector installs and removes it.

/// Name of the entry: registry value on Windows, stem of the `.desktop` file on Linux.
pub const ENTRY_NAME: &str = "kernelpulse-collector";

/// Whether the entry is there for the current user. One that was switched off in the Task Manager
/// still is: the user installed it, then chose not to use it.
pub fn exists() -> bool {
    imp::exists()
}

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_ANY, RegGetValueW};

    const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    pub fn exists() -> bool {
        let (key, name) = (wide(RUN_KEY), wide(super::ENTRY_NAME));
        // SAFETY: `key` and `name` are NUL-terminated UTF-16 strings that outlive the call. The
        // three output pointers are null, which asks only whether the value is there.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_ANY,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        status == ERROR_SUCCESS
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn exists() -> bool {
        directories::BaseDirs::new().is_some_and(|dirs| {
            dirs.config_dir()
                .join("autostart")
                .join(format!("{}.desktop", super::ENTRY_NAME))
                .exists()
        })
    }
}
