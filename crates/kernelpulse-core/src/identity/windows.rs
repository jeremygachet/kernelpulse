//! Windows identification: version info and Authenticode (safe calls into `platform`).
//!
//! No `unsafe` here: the system calls live in `platform::{wintrust, shell}`. The logic is
//! compiled on every platform and tested with a scripted [`SignatureVerifier`].

use std::path::{Path, PathBuf};

use super::catalog::{self, CatalogMatch, Entry};
use super::{AppIdentity, Env, IconSource, Impersonation, Signature, SignatureVerifier};
use crate::config::Os;
use crate::lang::Lang;
use crate::platform::{shell, wintrust};

/// Signature of `exe`: the embedded one first; only a file with no embedded signature is looked
/// up in the security catalogs (system files such as `notepad.exe` are signed that way).
pub fn signature_of(verifier: &dyn SignatureVerifier, exe: &Path) -> Signature {
    match verifier.verify_direct(exe) {
        wintrust::DirectResult::Signed { signer } => Signature::Verified { signer },
        wintrust::DirectResult::Invalid => Signature::Unsigned,
        wintrust::DirectResult::Unavailable => Signature::Unknown,
        wintrust::DirectResult::NoSignature => match verifier.verify_catalog(exe) {
            wintrust::CatalogResult::Signed { signer } => Signature::Verified { signer },
            wintrust::CatalogResult::NotInCatalog | wintrust::CatalogResult::Invalid => {
                Signature::Unsigned
            }
            wintrust::CatalogResult::Unavailable => Signature::Unknown,
        },
    }
}

/// The canonical path of `exe` (no `\\?\` prefix), or the path as given when it cannot be
/// resolved (missing file, other operating system).
fn canonical(exe: &Path) -> PathBuf {
    match std::fs::canonicalize(exe) {
        Ok(path) => {
            let text = path.to_string_lossy();
            match text.strip_prefix("\\\\?\\") {
                Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
                _ => path,
            }
        }
        Err(_) => exe.to_path_buf(),
    }
}

/// Last component of a Windows path, whatever the operating system running the code (the
/// tests give Windows paths on Linux, where `Path::file_name` only knows `/`).
fn file_name(path: &Path) -> String {
    let text = path.to_string_lossy();
    text.rsplit(['\\', '/'])
        .next()
        .unwrap_or_default()
        .to_string()
}

fn exe_icon_key(exe: &Path) -> Option<String> {
    exe.is_file().then(|| format!("exe:{}", exe.display()))
}

fn bare(display_name: String) -> AppIdentity {
    AppIdentity {
        display_name,
        publisher: None,
        signature: Signature::Unknown,
        description: None,
        icon_key: None,
        package: None,
        impersonation: None,
    }
}

pub(super) fn identify(env: &Env, exe: &Path, lang: Lang) -> AppIdentity {
    if exe.as_os_str().is_empty() {
        return bare(String::new());
    }
    let path = canonical(exe);
    let name = file_name(&path);
    match catalog::catalog_check_with(&name, &path, Os::Windows, &*env.vars) {
        // Path first: a wrong path never triggers the (costly) signature check, and never gets
        // the trusted text of the catalog.
        CatalogMatch::WrongPath { claimed } => AppIdentity {
            impersonation: Some(Impersonation { claimed }),
            ..bare(name)
        },
        CatalogMatch::Genuine(entry) => genuine(env, entry, &path, name, lang),
        CatalogMatch::NotListed => unlisted(env, &path, exe, name),
    }
}

/// The path is the expected one: the signer decides whether the description is deserved.
fn genuine(env: &Env, entry: &'static Entry, path: &Path, name: String, lang: Lang) -> AppIdentity {
    let signature = if path.as_os_str().is_empty() {
        Signature::Unknown
    } else {
        // A failed check (sharing violation, access denied...) may be transient: one retry.
        match signature_of(env.verifier.as_ref(), path) {
            Signature::Unknown => signature_of(env.verifier.as_ref(), path),
            known => known,
        }
    };
    // The check itself failed: nothing proves a spoof, nothing proves the file is genuine.
    // No impersonation alert, but no trusted description either.
    let unverified = matches!(signature, Signature::Unknown)
        && entry.expected_signer.is_some()
        && !path.as_os_str().is_empty();
    if unverified {
        return AppIdentity {
            signature,
            ..bare(name)
        };
    }
    let signer_ok = match (&entry.expected_signer, &signature) {
        // Nothing expected, or nothing to verify (process without an executable file).
        (None, _) => true,
        (Some(_), _) if catalog::expects_no_executable(entry) && path.as_os_str().is_empty() => {
            true
        }
        (Some(expected), Signature::Verified { signer }) => {
            catalog::signer_matches(expected, signer)
        }
        (Some(_), _) => false,
    };
    let publisher = match &signature {
        Signature::Verified { signer } => Some(signer.clone()),
        _ => None,
    };
    if signer_ok {
        AppIdentity {
            display_name: entry
                .title
                .as_ref()
                .map_or_else(|| entry.name.clone(), |t| t.get(lang).to_string()),
            publisher,
            signature,
            description: Some(entry.description.clone()),
            icon_key: exe_icon_key(path),
            package: None,
            impersonation: None,
        }
    } else {
        AppIdentity {
            publisher,
            signature,
            impersonation: Some(Impersonation {
                claimed: entry.name.clone(),
            }),
            ..bare(name)
        }
    }
}

/// A program the catalog knows nothing about: signature and version information.
fn unlisted(env: &Env, path: &Path, exe: &Path, name: String) -> AppIdentity {
    let signature = signature_of(env.verifier.as_ref(), path);
    let version = shell::version_strings(path).unwrap_or_default();
    let publisher = match &signature {
        Signature::Verified { signer } => Some(signer.clone()),
        _ => version.company_name,
    };
    AppIdentity {
        display_name: version.file_description.unwrap_or(name),
        publisher,
        signature,
        description: None,
        icon_key: exe_icon_key(exe),
        package: None,
        impersonation: None,
    }
}

/// The shell icon of `exe`, extracted now.
pub(super) fn icon(exe: &Path) -> Option<IconSource> {
    let icon = shell::icon_rgba(exe)?;
    Some(IconSource::Rgba {
        w: icon.width,
        h: icon.height,
        data: icon.data,
    })
}
