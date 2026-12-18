//! Authenticode signature checks (Windows): `WinVerifyTrust` on the file itself, and through
//! the security catalogs of Windows for the system files that carry no embedded signature
//! (`notepad.exe`, `svchost.exe`, ... answer `TRUST_E_NOSIGNATURE` to a direct check).
//!
//! The result types exist on every platform so that the identification logic and its tests
//! compile and run everywhere; the checks themselves are reported as `Unavailable` outside
//! Windows.

use std::path::Path;

/// Answer of a direct (embedded signature) check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirectResult {
    /// A valid, trusted signature made by `signer` (certificate subject, simple display name).
    Signed { signer: String },
    /// The file carries no signature.
    NoSignature,
    /// A signature is present but is not valid or not trusted (altered file, untrusted root...).
    Invalid,
    /// The check could not run (file missing or unreadable, not Windows).
    Unavailable,
}

/// Answer of a catalog check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogResult {
    /// The file is listed in a security catalog whose signature is valid and trusted.
    Signed { signer: String },
    /// No security catalog contains the hash of this file.
    NotInCatalog,
    /// Listed in a catalog, but the catalog signature is not valid or not trusted.
    Invalid,
    /// The check could not run (file missing or unreadable, not Windows).
    Unavailable,
}

/// Verifies the signature embedded in `exe`. Revocation lists are not fetched (no network
/// access, predictable latency).
pub fn verify_direct(exe: &Path) -> DirectResult {
    imp::verify_direct(exe)
}

/// Verifies `exe` through the Windows security catalogs.
pub fn verify_catalog(exe: &Path) -> CatalogResult {
    imp::verify_catalog(exe)
}

/// Country (`C=` attribute) of the certificate that signed `exe`, when its signature (embedded, or
/// through a security catalog) is valid and the certificate states one. Raw text from the certificate: the caller checks it.
pub fn signer_country(exe: &Path) -> Option<String> {
    imp::signer_country(exe)
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows_sys::Win32::Foundation::{
        CloseHandle, GENERIC_READ, GetLastError, HANDLE, INVALID_HANDLE_VALUE, TRUST_E_NOSIGNATURE,
        TRUST_E_PROVIDER_UNKNOWN, TRUST_E_SUBJECT_FORM_UNKNOWN,
    };
    use windows_sys::Win32::Security::Cryptography::Catalog::{
        CATALOG_INFO, CryptCATAdminAcquireContext2, CryptCATAdminCalcHashFromFileHandle2,
        CryptCATAdminEnumCatalogFromHash, CryptCATAdminReleaseCatalogContext,
        CryptCATAdminReleaseContext, CryptCATCatalogInfoFromContext,
    };
    use windows_sys::Win32::Security::Cryptography::{
        CERT_NAME_ATTR_TYPE, CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW,
    };
    use windows_sys::Win32::Security::WinTrust::{
        WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_CATALOG_INFO, WINTRUST_DATA,
        WINTRUST_FILE_INFO, WTD_CHOICE_CATALOG, WTD_CHOICE_FILE, WTD_REVOKE_NONE,
        WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvCertFromChain,
        WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_EXISTING,
    };

    use super::{CatalogResult, DirectResult};

    /// WinTrust provider flags: no network access for revocation or URL retrieval.
    const WTD_CACHE_ONLY_URL_RETRIEVAL: u32 = 4096;
    const WTD_REVOCATION_CHECK_NONE: u32 = 16;
    /// `szOID_COUNTRY_NAME`, NUL-terminated.
    const OID_COUNTRY_NAME: &[u8] = b"2.5.4.6\0";

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    fn wide_str(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    thread_local! {
        /// Country of the certificate of the catalog that last validated a file on this thread.
        static CATALOG_COUNTRY: std::cell::RefCell<Option<String>> =
            const { std::cell::RefCell::new(None) };
    }

    /// Outcome of one `WinVerifyTrust` run.
    struct Trust {
        status: i32,
        /// Error code to inspect when `status` is `TRUST_E_NOSIGNATURE`.
        last_error: u32,
        signer: Option<String>,
        country: Option<String>,
    }

    /// Runs `WinVerifyTrust` on `data` (already filled with the subject) and extracts the
    /// signer name when the verification succeeded. Always closes the provider state.
    ///
    /// # Safety
    /// `data` must be a fully initialised `WINTRUST_DATA` whose subject pointers stay valid
    /// for the whole call.
    unsafe fn run_wintrust(data: &mut WINTRUST_DATA) -> Trust {
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        data.cbStruct = std::mem::size_of::<WINTRUST_DATA>() as u32;
        data.dwUIChoice = WTD_UI_NONE;
        data.fdwRevocationChecks = WTD_REVOKE_NONE;
        data.dwProvFlags = WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE;
        data.dwStateAction = WTD_STATEACTION_VERIFY;
        // SAFETY: the caller guarantees `data` is valid; INVALID_HANDLE_VALUE as the window
        // handle means "no user interface".
        let (status, last_error) = unsafe {
            let status = WinVerifyTrust(
                INVALID_HANDLE_VALUE,
                &mut action,
                (data as *mut WINTRUST_DATA).cast(),
            );
            (status, GetLastError())
        };
        let (signer, country) = if status == 0 {
            // SAFETY: the state handle was just produced by the VERIFY action above and is
            // released by the CLOSE action below; the provider data it points to is owned by
            // the state and only read here.
            unsafe {
                (
                    signer_string(
                        data.hWVTStateData,
                        CERT_NAME_SIMPLE_DISPLAY_TYPE,
                        std::ptr::null(),
                    ),
                    signer_string(
                        data.hWVTStateData,
                        CERT_NAME_ATTR_TYPE,
                        OID_COUNTRY_NAME.as_ptr().cast(),
                    ),
                )
            }
        } else {
            (None, None)
        };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        // SAFETY: closes the state opened above, with the same data block.
        unsafe {
            WinVerifyTrust(
                INVALID_HANDLE_VALUE,
                &mut action,
                (data as *mut WINTRUST_DATA).cast(),
            );
        }
        Trust {
            status,
            last_error,
            signer,
            country,
        }
    }

    /// One string of the certificate that signed the verified subject: its display name, or an
    /// attribute of its subject named by `para` (see `CertGetNameStringW`).
    ///
    /// # Safety
    /// `state` must be the live state handle of a successful `WTD_STATEACTION_VERIFY`, and `para`
    /// what `kind` expects (null, or a NUL-terminated OID for `CERT_NAME_ATTR_TYPE`).
    unsafe fn signer_string(state: HANDLE, kind: u32, para: *const c_void) -> Option<String> {
        // SAFETY: all returned pointers belong to the provider state and are checked for null
        // before use; they stay valid until the state is closed by the caller.
        unsafe {
            let provider = WTHelperProvDataFromStateData(state);
            if provider.is_null() {
                return None;
            }
            let signer = WTHelperGetProvSignerFromChain(provider, 0, 0, 0);
            if signer.is_null() {
                return None;
            }
            let cert = WTHelperGetProvCertFromChain(signer, 0);
            if cert.is_null() || (*cert).pCert.is_null() {
                return None;
            }
            let mut name = [0u16; 256];
            let len = CertGetNameStringW(
                (*cert).pCert,
                kind,
                0,
                para,
                name.as_mut_ptr(),
                name.len() as u32,
            );
            // `len` counts the terminating NUL.
            if len <= 1 {
                return None;
            }
            Some(String::from_utf16_lossy(&name[..(len - 1) as usize]))
        }
    }

    fn not_signed_error(code: u32) -> bool {
        [
            TRUST_E_NOSIGNATURE,
            TRUST_E_PROVIDER_UNKNOWN,
            TRUST_E_SUBJECT_FORM_UNKNOWN,
        ]
        .iter()
        .any(|&e| e as u32 == code)
    }

    /// `WinVerifyTrust` on the embedded signature of `exe`.
    fn trust_file(exe: &Path) -> Trust {
        let path = wide(exe);
        let mut file = WINTRUST_FILE_INFO {
            cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
            pcwszFilePath: path.as_ptr(),
            hFile: std::ptr::null_mut(),
            pgKnownSubject: std::ptr::null_mut(),
        };
        let mut data = WINTRUST_DATA {
            dwUnionChoice: WTD_CHOICE_FILE,
            ..Default::default()
        };
        data.Anonymous.pFile = &mut file;
        // SAFETY: `data` is initialised and points to `file` and `path`, which outlive the call.
        unsafe { run_wintrust(&mut data) }
    }

    pub fn signer_country(exe: &Path) -> Option<String> {
        if std::fs::metadata(exe).is_err() {
            return None;
        }
        let trust = trust_file(exe);
        if trust.status == 0 && trust.country.is_some() {
            return trust.country;
        }
        // Catalog-signed system files (notepad, cmd...) carry no embedded signature.
        CATALOG_COUNTRY.with(|c| *c.borrow_mut() = None);
        match verify_catalog(exe) {
            CatalogResult::Signed { .. } => CATALOG_COUNTRY.with(|c| c.borrow_mut().take()),
            _ => None,
        }
    }

    pub fn verify_direct(exe: &Path) -> DirectResult {
        if std::fs::metadata(exe).is_err() {
            return DirectResult::Unavailable;
        }
        let trust = trust_file(exe);
        if trust.status == 0 {
            return match trust.signer {
                Some(signer) => DirectResult::Signed { signer },
                None => DirectResult::Invalid,
            };
        }
        if trust.status == TRUST_E_NOSIGNATURE {
            // `GetLastError` is only a hint (it can be stale or differ for catalog-signed
            // system files), so it is not the only way to say "unsigned": the status itself
            // is `TRUST_E_NOSIGNATURE` and the file can be read. Only a file that cannot be
            // opened at all (access denied...) is reported as unavailable.
            return if not_signed_error(trust.last_error) || std::fs::File::open(exe).is_ok() {
                DirectResult::NoSignature
            } else {
                DirectResult::Unavailable
            };
        }
        if trust.status == TRUST_E_PROVIDER_UNKNOWN || trust.status == TRUST_E_SUBJECT_FORM_UNKNOWN
        {
            return DirectResult::NoSignature;
        }
        DirectResult::Invalid
    }

    /// Closes the file handle when dropped.
    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            // SAFETY: the handle was returned by CreateFileW and is closed exactly once.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    /// Releases a catalog administrator context (and the catalog found in it) when dropped.
    struct CatAdmin {
        admin: isize,
        catalog: isize,
    }

    impl Drop for CatAdmin {
        fn drop(&mut self) {
            // SAFETY: both handles come from the CryptCATAdmin functions and are released once.
            unsafe {
                if self.catalog != 0 {
                    CryptCATAdminReleaseCatalogContext(self.admin, self.catalog, 0);
                }
                if self.admin != 0 {
                    CryptCATAdminReleaseContext(self.admin, 0);
                }
            }
        }
    }

    pub fn verify_catalog(exe: &Path) -> CatalogResult {
        let path = wide(exe);
        // SAFETY: `path` is a NUL-terminated UTF-16 buffer; the other arguments are plain flags.
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return CatalogResult::Unavailable;
        }
        let file = OwnedHandle(handle);
        // Windows catalogs hold SHA-256 hashes (recent files) or SHA-1 hashes (older ones).
        let mut unavailable = false;
        for algorithm in ["SHA256", "SHA1"] {
            match try_catalog(&path, &file, algorithm) {
                Lookup::Found(result) => return result,
                Lookup::NotFound => {}
                Lookup::Unavailable => unavailable = true,
            }
        }
        // A failed lookup (Cryptographic Services unreachable, hash not computable) is not an
        // answer: only a lookup that ran can say the file is in no catalog.
        if unavailable {
            CatalogResult::Unavailable
        } else {
            CatalogResult::NotInCatalog
        }
    }

    /// Outcome of looking the file up with one hash algorithm.
    enum Lookup {
        /// A catalog lists the file: its verdict (the first valid catalog wins).
        Found(CatalogResult),
        /// The lookup ran and no catalog lists the hash.
        NotFound,
        /// The lookup itself failed.
        Unavailable,
    }

    /// Looks the file up with one hash algorithm, trying every catalog that lists its hash
    /// until one of them validates.
    fn try_catalog(path: &[u16], file: &OwnedHandle, algorithm: &str) -> Lookup {
        let algorithm = wide_str(algorithm);
        let mut admin = CatAdmin {
            admin: 0,
            catalog: 0,
        };
        let mut hash = [0u8; 64];
        let mut hash_len = hash.len() as u32;
        // SAFETY: every pointer refers to a live local buffer of the size announced next to
        // it; the handles obtained here are released by `CatAdmin::drop` and `OwnedHandle`.
        unsafe {
            if CryptCATAdminAcquireContext2(
                &mut admin.admin,
                std::ptr::null(),
                algorithm.as_ptr(),
                std::ptr::null(),
                0,
            ) == 0
            {
                return Lookup::Unavailable;
            }
            if CryptCATAdminCalcHashFromFileHandle2(
                admin.admin,
                file.0,
                &mut hash_len,
                hash.as_mut_ptr(),
                0,
            ) == 0
            {
                return Lookup::Unavailable;
            }
        }
        // The member tag of a catalog entry is the hash in upper-case hexadecimal.
        let tag: String = hash[..hash_len as usize]
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect();
        let tag = wide_str(&tag);

        let mut verdict = Lookup::NotFound;
        loop {
            // SAFETY: `hash` holds `hash_len` bytes. Passing the previous catalog context makes
            // the call release it and return the next one (0 when there is none, the previous
            // one being released either way), so `admin.catalog` is reset to 0 first and only
            // set again to a context that is still live.
            let next = unsafe {
                let mut previous = admin.catalog;
                let previous_ptr = if previous == 0 {
                    std::ptr::null_mut()
                } else {
                    std::ptr::from_mut(&mut previous)
                };
                admin.catalog = 0;
                CryptCATAdminEnumCatalogFromHash(
                    admin.admin,
                    hash.as_ptr(),
                    hash_len,
                    0,
                    previous_ptr,
                )
            };
            if next == 0 {
                break;
            }
            admin.catalog = next;
            let result = verify_member(path, file, &admin, &mut hash, hash_len, &tag);
            let signed = matches!(result, CatalogResult::Signed { .. });
            verdict = Lookup::Found(result);
            if signed {
                break;
            }
        }
        verdict
    }

    /// Validates the signature of the catalog `admin.catalog` for the file whose hash is `hash`.
    fn verify_member(
        path: &[u16],
        file: &OwnedHandle,
        admin: &CatAdmin,
        hash: &mut [u8; 64],
        hash_len: u32,
        tag: &[u16],
    ) -> CatalogResult {
        let mut catalog_info = CATALOG_INFO {
            cbStruct: std::mem::size_of::<CATALOG_INFO>() as u32,
            wszCatalogFile: [0; 260],
        };
        // SAFETY: `admin.catalog` is a live catalog context and `catalog_info` a local buffer
        // of the announced size.
        let ok = unsafe { CryptCATCatalogInfoFromContext(admin.catalog, &mut catalog_info, 0) };
        if ok == 0 {
            return CatalogResult::Invalid;
        }

        let mut member = WINTRUST_CATALOG_INFO {
            cbStruct: std::mem::size_of::<WINTRUST_CATALOG_INFO>() as u32,
            dwCatalogVersion: 0,
            pcwszCatalogFilePath: catalog_info.wszCatalogFile.as_ptr(),
            pcwszMemberTag: tag.as_ptr(),
            pcwszMemberFilePath: path.as_ptr(),
            hMemberFile: file.0,
            pbCalculatedFileHash: hash.as_mut_ptr(),
            cbCalculatedFileHash: hash_len,
            pcCatalogContext: std::ptr::null_mut(),
            hCatAdmin: admin.admin,
        };
        let mut data = WINTRUST_DATA {
            dwUnionChoice: WTD_CHOICE_CATALOG,
            ..Default::default()
        };
        data.Anonymous.pCatalog = &mut member;
        // SAFETY: `data` points to `member`, whose own pointers (catalog path, tag, file path,
        // hash, handles) all outlive the call.
        let trust = unsafe { run_wintrust(&mut data) };
        match (trust.status, trust.signer) {
            (0, Some(signer)) => {
                CATALOG_COUNTRY.with(|c| *c.borrow_mut() = trust.country);
                CatalogResult::Signed { signer }
            }
            _ => CatalogResult::Invalid,
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    use super::{CatalogResult, DirectResult};

    pub fn verify_direct(_exe: &Path) -> DirectResult {
        DirectResult::Unavailable
    }

    pub fn verify_catalog(_exe: &Path) -> CatalogResult {
        CatalogResult::Unavailable
    }

    pub fn signer_country(_exe: &Path) -> Option<String> {
        None
    }
}
