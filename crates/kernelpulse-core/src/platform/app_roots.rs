//! Where Windows installs the packaged applications, and which of these folders can be trusted to
//! name an application: on a drive other than the system one, any user may create the folder.

use std::collections::BTreeMap;
use std::os::windows::fs::MetadataExt;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{OWNER_SECURITY_INFORMATION, PSID};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW};
use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;

/// `DRIVE_FIXED`: neither a network share nor a memory card. An external USB disk is a fixed one.
const DRIVE_FIXED: u32 = 3;

/// The accounts Windows installs applications with: SYSTEM and TrustedInstaller.
const SYSTEM_OWNERS: [&str; 2] = [
    "S-1-5-18",
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",
];

/// A folder that was not trusted is looked at again after this time: it may have been created
/// meanwhile by an installation.
const RECHECK: Duration = Duration::from_secs(600);

/// The Windows folder (`C:\Windows`), asked once.
pub fn windows_dir() -> &'static str {
    static DIR: OnceLock<String> = OnceLock::new();
    DIR.get_or_init(|| {
        let mut buf = [0u16; 260];
        // SAFETY: `buf` is owned here and its capacity is passed; the call returns the number of
        // units written, or a larger number when the buffer is too small.
        let len = unsafe { GetSystemWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) };
        match buf.get(..len as usize) {
            Some(dir) if !dir.is_empty() => String::from_utf16_lossy(dir),
            _ => r"C:\Windows".to_string(),
        }
    })
}

/// Whether Windows itself made the folder `root` of a fixed drive. Never waits for the disk: the
/// answer is looked up on a thread of its own and is `false` until it is known, so this can be
/// called while drawing.
pub fn made_by_system(root: &str) -> bool {
    /// `None` while the check runs, then its result and when it was found.
    type Answer = Option<(bool, Instant)>;
    static ANSWERS: Mutex<BTreeMap<String, Answer>> = Mutex::new(BTreeMap::new());
    let answers = || ANSWERS.lock().unwrap_or_else(PoisonError::into_inner);

    let key = root.to_ascii_lowercase();
    {
        let mut answers = answers();
        match answers.get(&key) {
            Some(None) => return false,
            Some(Some((trusted, at))) if *trusted || at.elapsed() < RECHECK => return *trusted,
            _ => answers.insert(key.clone(), None),
        };
    }
    let checked = key.clone();
    let started = std::thread::Builder::new().spawn(move || {
        let trusted = is_fixed_drive(&checked) && owned_by_system(&checked);
        answers().insert(checked, Some((trusted, Instant::now())));
    });
    if started.is_err() {
        answers().remove(&key);
    }
    false
}

/// Whether `path` (`D:\...`) is on a fixed drive, which can be external or asleep. Does not touch
/// the disk.
pub fn is_fixed_drive(path: &str) -> bool {
    let Some(drive) = path.get(..2).filter(|d| d.ends_with(':')) else {
        return false;
    };
    let root = wide(&format!("{drive}\\"));
    // SAFETY: `root` is a NUL-terminated UTF-16 string that outlives the call.
    unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_FIXED }
}

/// Whether the folder `path` is a real one (a link could be moved elsewhere later) owned by
/// Windows. `false` when the owner cannot be read.
fn owned_by_system(path: &str) -> bool {
    let real = std::fs::symlink_metadata(path)
        .is_ok_and(|m| m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0);
    real && owner_of(path).is_some_and(|sid| SYSTEM_OWNERS.contains(&sid.as_str()))
}

/// SID of the owner of `path`, as text.
fn owner_of(path: &str) -> Option<String> {
    let path = wide(path);
    // SAFETY: `path` is NUL-terminated and outlives the call. `owner` points into `descriptor`,
    // which is released only after the SID was converted; the text is copied, then released. Both
    // are allocated by the system and released with LocalFree, as it requires.
    unsafe {
        let mut owner: PSID = std::ptr::null_mut();
        let mut descriptor = std::ptr::null_mut();
        let rc = GetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut descriptor,
        );
        if rc != ERROR_SUCCESS {
            return None;
        }
        let mut text: *mut u16 = std::ptr::null_mut();
        let converted = !owner.is_null() && ConvertSidToStringSidW(owner, &mut text) != 0;
        let sid = (converted && !text.is_null()).then(|| {
            let len = (0..).take_while(|&i| *text.add(i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
        });
        LocalFree(text.cast());
        LocalFree(descriptor);
        sid
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_folder_belongs_to_windows() {
        assert!(owned_by_system(windows_dir()));
        assert!(is_fixed_drive(windows_dir()));
    }

    #[test]
    fn a_folder_made_by_a_user_is_not_trusted() {
        let dir = tempfile::tempdir().expect("temporary folder");
        let mine = dir.path().to_string_lossy().into_owned();
        assert!(!owned_by_system(&mine));
        assert!(!owned_by_system(&format!(r"{mine}\missing")));
    }

    #[test]
    fn a_path_without_drive_is_not_on_a_fixed_drive() {
        for path in ["", "C", r"\\server\share", "é:"] {
            assert!(!is_fixed_drive(path), "{path}");
        }
    }

    /// The first answer does not wait for the check; the right one comes soon after.
    #[test]
    fn the_answer_comes_later_and_stays() {
        assert!(!made_by_system(windows_dir()));
        let start = Instant::now();
        while !made_by_system(windows_dir()) {
            assert!(start.elapsed() < Duration::from_secs(30), "no answer");
            std::thread::yield_now();
        }
        assert!(made_by_system(&windows_dir().to_uppercase()));
    }
}
