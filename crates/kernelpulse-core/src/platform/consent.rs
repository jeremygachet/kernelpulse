//! Windows keeps, per user, when each application last used the camera, the microphone or the
//! location (the "recent activity" of the privacy settings). Read only, without administrator
//! rights.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_QWORD, RegCloseKey, RegEnumKeyExW, RegGetValueW,
    RegOpenKeyExW,
};

/// The records of the current user, below `HKEY_CURRENT_USER`.
pub const CONSENT_STORE: &str =
    r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";

/// Sub-key that holds the applications that are not packaged.
const NON_PACKAGED: &str = "NonPackaged";

/// A registry key name has at most 255 characters.
const MAX_KEY_NAME: usize = 256;

/// The last use of one capability by one application, as Windows stores it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsentRecord {
    /// Package family name, or path of the executable with `#` in place of `\`.
    pub app: String,
    /// FILETIME.
    pub start: u64,
    /// FILETIME; 0 while the use is in progress, `None` when Windows did not write it.
    pub stop: Option<u64>,
}

/// An open registry key, closed on drop.
struct Key(HKEY);

impl Key {
    fn open(parent: HKEY, path: &str) -> Option<Self> {
        let path = wide(path);
        let mut key: HKEY = null_mut();
        // SAFETY: `path` is a NUL-terminated UTF-16 string that outlives the call and `key` is a
        // valid out-pointer; `parent` is a predefined key or a key this module keeps open.
        let rc = unsafe { RegOpenKeyExW(parent, path.as_ptr(), 0, KEY_READ, &mut key) };
        (rc == ERROR_SUCCESS).then_some(Self(key))
    }

    /// Name of the sub-key number `index`, `None` after the last one.
    fn child(&self, index: u32) -> Option<String> {
        let mut name = [0u16; MAX_KEY_NAME];
        let mut len = name.len() as u32;
        // SAFETY: the key is open; `name` is owned here and its capacity is passed in `len`,
        // which receives the number of units written (terminator excluded); the optional
        // out-parameters are null, as the API allows.
        let rc = unsafe {
            RegEnumKeyExW(
                self.0,
                index,
                name.as_mut_ptr(),
                &mut len,
                null(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        (rc == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&name[..len as usize]))
    }

    /// The 64-bit value `value` of this key.
    fn qword(&self, value: &str) -> Option<u64> {
        let value = wide(value);
        let mut data = 0u64;
        let mut size = std::mem::size_of::<u64>() as u32;
        // SAFETY: the key is open, and the null sub-key means the key itself; `value` is a
        // NUL-terminated UTF-16 string that outlives the call; `data` is 8 bytes long, as `size`
        // says, and the flag refuses any other type.
        let rc = unsafe {
            RegGetValueW(
                self.0,
                null(),
                value.as_ptr(),
                RRF_RT_REG_QWORD,
                null_mut(),
                (&mut data as *mut u64).cast(),
                &mut size,
            )
        };
        (rc == ERROR_SUCCESS).then_some(data)
    }

    /// Adds the applications listed right below this key that used the capability at least once.
    fn collect(&self, records: &mut Vec<ConsentRecord>) {
        for app in (0..).map_while(|i| self.child(i)) {
            if app == NON_PACKAGED {
                continue;
            }
            // One opening for both values: it is the slow part.
            let Some(key) = Self::open(self.0, &app) else {
                continue;
            };
            if let Some(start) = key.qword("LastUsedTimeStart").filter(|&t| t != 0) {
                let stop = key.qword("LastUsedTimeStop");
                records.push(ConsentRecord { app, start, stop });
            }
        }
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key was opened by `Key::open` and is closed only here.
        unsafe { RegCloseKey(self.0) };
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// The records of `capability` (`webcam`, `microphone`, `location`) in the store at `root`
/// ([`CONSENT_STORE`], another path in tests). `None` when Windows keeps none for it.
pub fn read(root: &str, capability: &str) -> Option<Vec<ConsentRecord>> {
    let key = Key::open(HKEY_CURRENT_USER, &format!(r"{root}\{capability}"))?;
    let mut records = Vec::new();
    key.collect(&mut records);
    if let Some(classic) = Key::open(key.0, NON_PACKAGED) {
        classic.collect(&mut records);
    }
    Some(records)
}

/// Whether Windows keeps records for `capability`.
pub fn is_recorded(root: &str, capability: &str) -> bool {
    Key::open(HKEY_CURRENT_USER, &format!(r"{root}\{capability}")).is_some()
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;
    use windows_sys::Win32::System::Registry::{
        KEY_QUERY_VALUE, REG_OPTION_VOLATILE, REG_QWORD, RegCreateKeyExW, RegDeleteTreeW,
        RegSetValueExW,
    };

    use super::*;

    /// A volatile key of its own below `HKCU\Software`, removed on drop: the real records are
    /// never touched.
    struct TestStore(String);

    impl TestStore {
        fn new(name: &str) -> Self {
            let pid = std::process::id();
            let store = Self(format!(r"Software\kernelpulse-test-consent-{name}-{pid}"));
            store.create("");
            store
        }

        fn create(&self, path: &str) -> Key {
            let full = wide(format!(r"{}\{path}", self.0).trim_end_matches('\\'));
            let mut key: HKEY = null_mut();
            // SAFETY: `full` is NUL-terminated and outlives the call; `key` is a valid
            // out-pointer; the other optional pointers are null, as the API allows.
            let rc = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    full.as_ptr(),
                    0,
                    null(),
                    REG_OPTION_VOLATILE,
                    windows_sys::Win32::System::Registry::KEY_ALL_ACCESS,
                    null(),
                    &mut key,
                    null_mut(),
                )
            };
            assert_eq!(rc, ERROR_SUCCESS);
            Key(key)
        }

        fn set(&self, path: &str, value: &str, data: u64) {
            let key = self.create(path);
            let value = wide(value);
            let bytes = data.to_le_bytes();
            // SAFETY: the key is open, `value` is NUL-terminated and `bytes` is 8 bytes long,
            // as the size says; all of them outlive the call.
            let rc =
                unsafe { RegSetValueExW(key.0, value.as_ptr(), 0, REG_QWORD, bytes.as_ptr(), 8) };
            assert_eq!(rc, ERROR_SUCCESS);
        }
    }

    impl Drop for TestStore {
        fn drop(&mut self) {
            let path = wide(&self.0);
            // SAFETY: `path` is NUL-terminated and names the key this test created.
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, path.as_ptr()) };
        }
    }

    #[test]
    fn reads_packaged_and_classic_applications() {
        let store = TestStore::new("read");
        store.set(r"webcam\Cam_8wekyb", "LastUsedTimeStart", 10);
        store.set(r"webcam\Cam_8wekyb", "LastUsedTimeStop", 20);
        store.set(r"webcam\NonPackaged\C:#a#b.exe", "LastUsedTimeStart", 30);
        store.set(r"webcam\NonPackaged\C:#a#b.exe", "LastUsedTimeStop", 0);
        // Allowed, but never used.
        store.create(r"webcam\Never_8wekyb");

        let reading = read(Hive::User, &store.0, "webcam");
        assert!(!reading.refused);
        assert_eq!(
            reading.records.expect("the capability is recorded"),
            [
                ConsentRecord {
                    app: "Cam_8wekyb".into(),
                    start: 10,
                    stop: Some(20),
                },
                ConsentRecord {
                    app: "C:#a#b.exe".into(),
                    start: 30,
                    stop: Some(0),
                },
            ]
        );
    }

    #[test]
    fn a_capability_without_key_is_not_an_empty_list() {
        let store = TestStore::new("absent");
        store.create("microphone");
        assert_eq!(
            read(Hive::User, &store.0, "webcam"),
            Reading {
                records: None,
                refused: false,
            }
        );
        assert_eq!(
            read(Hive::User, &store.0, "microphone"),
            Reading {
                records: Some(Vec::new()),
                refused: false,
            }
        );
    }

    /// A key that may not be listed is refused, not empty: here a handle without the right to
    /// list, which fails as a key of another user would.
    #[test]
    fn a_refused_key_is_not_an_empty_list() {
        let store = TestStore::new("refused");
        store.set(r"webcam\Cam_8wekyb", "LastUsedTimeStart", 10);
        let path = wide(&format!(r"{}\webcam", store.0));
        let mut key: HKEY = null_mut();
        // SAFETY: `path` is NUL-terminated and outlives the call; `key` is a valid out-pointer.
        let rc = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                0,
                KEY_QUERY_VALUE,
                &mut key,
            )
        };
        assert_eq!(rc, ERROR_SUCCESS);
        let key = Key(key);
        assert_eq!(key.child(0), Err(ERROR_ACCESS_DENIED));
        assert_eq!(
            read_key(&key),
            Reading {
                records: None,
                refused: true,
            }
        );
    }

    #[test]
    fn only_a_missing_key_counts_as_absent() {
        assert_eq!(existing(ERROR_SUCCESS), Ok(Some(())));
        assert_eq!(existing(ERROR_FILE_NOT_FOUND), Ok(None));
        assert_eq!(existing(ERROR_PATH_NOT_FOUND), Ok(None));
        assert_eq!(existing(ERROR_ACCESS_DENIED), Err(ERROR_ACCESS_DENIED));
    }
}
