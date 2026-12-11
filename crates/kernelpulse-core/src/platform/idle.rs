//! Owned by T30 (the file was declared by T01).
//!
//! Time since the last user input. Only Windows has a source in lot 1 (`GetLastInputInfo`);
//! on Linux the idle detection needs a desktop-session service (D-Bus), which is left to a later
//! lot, so the function reports "unknown" there.

/// Seconds since the last keyboard or mouse input of the current desktop session, or `None` when
/// it cannot be known (every platform but Windows, or a session without input information).
pub fn idle_seconds() -> Option<f64> {
    #[cfg(windows)]
    {
        windows_idle_seconds()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(windows)]
fn windows_idle_seconds() -> Option<f64> {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `info` is a valid LASTINPUTINFO whose `cbSize` is set as the API requires;
    // GetTickCount has no preconditions.
    let (ok, now) = unsafe { (GetLastInputInfo(&mut info), GetTickCount()) };
    if ok == 0 {
        return None;
    }
    // Both values are 32-bit millisecond tick counts that wrap together every 49.7 days.
    Some(f64::from(now.wrapping_sub(info.dwTime)) / 1000.0)
}
