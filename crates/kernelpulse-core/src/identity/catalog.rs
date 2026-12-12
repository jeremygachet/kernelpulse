//! Catalog of well-known system programs (`data/known_processes.json`), written for KernelPulse
//! (open data, no third-party text), with the places where each program is expected to live.
//!
//! The catalog is both a dictionary (plain-language descriptions in French and English) and a
//! reference for anti-impersonation (R2): [`catalog_check`] tells whether a program that carries
//! the name of a catalog entry sits where that entry says it should.
//!
//! ### File format
//!
//! A JSON array of entries:
//!
//! * `name`: process name (Windows: case-insensitive; Linux: exact, see below);
//! * `os`: `"Windows"` or `"Linux"`;
//! * `title` (optional): `{ "en", "fr" }` friendly name;
//! * `expected_paths`: path patterns of the legitimate executable. `%NAME%` is an environment
//!   variable (Windows; `SystemRoot`, `ProgramFiles`... have defaults), `*` matches any text
//!   inside one folder name, `**` matches any text including folder separators, and `(none)`
//!   stands for "no executable file" (kernel threads, `vmmem`, `System`...). Windows patterns
//!   ignore case and the kind of slash; Linux patterns are exact;
//! * `expected_signer` (Windows entries): the signer a genuine file must be verified as; a
//!   trailing `*` accepts any signer starting with the text (`Microsoft*`), comparison ignores
//!   case. Not required for `(none)` entries (there is no file to verify);
//! * `description`: `{ "en", "fr" }` plain-language explanation.
//!
//! Linux process names are limited to 15 characters by the kernel (`comm`), and kernel threads
//! carry a per-CPU suffix (`kworker/0:1`, `ksoftirqd/3`, `kswapd0`): the lookup also tries the
//! name up to the first `/` or `:`, with trailing digits removed, and the entries whose name
//! starts with a 15-character name.

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use serde::Deserialize;

use super::LocalizedText;
use crate::config::Os;

/// Token of `expected_paths` for processes that have no executable file.
pub const NO_EXECUTABLE: &str = "(none)";

/// One well-known program.
#[derive(Debug, Clone, Deserialize)]
pub struct Entry {
    pub name: String,
    pub os: Os,
    #[serde(default)]
    pub title: Option<LocalizedText>,
    pub expected_paths: Vec<String>,
    #[serde(default)]
    pub expected_signer: Option<String>,
    pub description: LocalizedText,
}

/// Result of [`catalog_check`].
#[derive(Debug, Clone)]
pub enum CatalogMatch {
    /// The name is not in the catalog (or the path is unknown: nothing can be said).
    NotListed,
    /// The name is in the catalog and the path is one of the expected paths. The signer, if the
    /// entry expects one, has still to be verified (see [`Entry::expected_signer`]).
    Genuine(&'static Entry),
    /// The name is in the catalog, but the executable is somewhere else.
    WrongPath { claimed: String },
}

struct Catalog {
    entries: Vec<Entry>,
    /// (os, lookup key) -> index in `entries`.
    index: HashMap<(Os, String), usize>,
}

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let entries: Vec<Entry> =
            serde_json::from_str(include_str!("../../data/known_processes.json"))
                .expect("data/known_processes.json is valid (checked by the catalog tests)");
        let index = entries
            .iter()
            .enumerate()
            .map(|(i, e)| ((e.os, key(e.os, &e.name)), i))
            .collect();
        Catalog { entries, index }
    })
}

/// Lookup key of a process name: Windows names ignore case, Linux names do not.
fn key(os: Os, name: &str) -> String {
    match os {
        Os::Windows => name.to_lowercase(),
        Os::Linux => name.to_string(),
    }
}

/// All the entries of the catalog.
pub fn entries() -> &'static [Entry] {
    &catalog().entries
}

/// The entry for a process name, if any.
pub fn lookup(name: &str, os: Os) -> Option<&'static Entry> {
    let catalog = catalog();
    let find = |candidate: &str| {
        catalog
            .index
            .get(&(os, key(os, candidate)))
            .map(|&i| &catalog.entries[i])
    };
    if let Some(entry) = find(name) {
        return Some(entry);
    }
    if os == Os::Linux {
        // Kernel threads: `kworker/0:1` -> `kworker`, `kswapd0` -> `kswapd`.
        let base = name.split(['/', ':']).next().unwrap_or(name);
        let stem = base.trim_end_matches(|c: char| c.is_ascii_digit());
        for candidate in [base, stem] {
            if candidate != name
                && !candidate.is_empty()
                && let Some(entry) = find(candidate)
            {
                return Some(entry);
            }
        }
        // `comm` is cut at 15 characters.
        if name.chars().count() == 15 {
            return catalog
                .entries
                .iter()
                .find(|e| e.os == Os::Linux && e.name.len() > 15 && e.name.starts_with(name));
        }
    }
    None
}

/// Does the program called `name`, running from `exe`, sit where the catalog says it should?
///
/// Pure: no file is touched. Windows variables (`%SystemRoot%`...) come from the environment
/// of this process, with the usual defaults. An empty `exe` (unreadable or absent executable)
/// is `NotListed` unless the entry expects no executable: nothing can be concluded from a path
/// that is not known.
pub fn catalog_check(name: &str, exe: &Path, os: Os) -> CatalogMatch {
    catalog_check_with(name, exe, os, &process_var)
}

/// [`catalog_check`] with the environment variables injected.
pub fn catalog_check_with(
    name: &str,
    exe: &Path,
    os: Os,
    vars: &dyn Fn(&str) -> Option<String>,
) -> CatalogMatch {
    let Some(entry) = lookup(name, os) else {
        return CatalogMatch::NotListed;
    };
    if let Some(real_name) = truncated_real_name(name, entry, exe, os) {
        return check_truncated(entry, real_name, exe, vars);
    }
    match entry_matches_path(entry, exe, vars) {
        PathVerdict::Matches => CatalogMatch::Genuine(entry),
        PathVerdict::Unknown => CatalogMatch::NotListed,
        PathVerdict::Differs => CatalogMatch::WrongPath {
            claimed: entry.name.clone(),
        },
    }
}

/// When `name` is a 15-character `comm` (Linux) that matched `entry` only by prefix, the file
/// name of the executable if it is longer than `name` and starts with it: the kernel cut the
/// name of a longer program (`xdg-desktop-portal-gnome` is seen as `xdg-desktop-por`).
fn truncated_real_name<'a>(name: &str, entry: &Entry, exe: &'a Path, os: Os) -> Option<&'a str> {
    if os != Os::Linux || name.chars().count() != 15 || entry.name.chars().count() <= 15 {
        return None;
    }
    let real = exe.file_name()?.to_str()?;
    (real.chars().count() > 15 && real.starts_with(name)).then_some(real)
}

/// Check of a program whose `comm` was cut by the kernel, using the real file name.
///
/// The directory patterns of the entry are applied to the real name. A file that is not the
/// entry itself is never given the entry's description (`Genuine`): it is only judged on where
/// it lives, so that a lookalike dropped in a temporary folder is still reported.
fn check_truncated(
    entry: &'static Entry,
    real_name: &str,
    exe: &Path,
    vars: &dyn Fn(&str) -> Option<String>,
) -> CatalogMatch {
    if real_name == entry.name {
        return match entry_matches_path(entry, exe, vars) {
            PathVerdict::Matches => CatalogMatch::Genuine(entry),
            PathVerdict::Unknown => CatalogMatch::NotListed,
            PathVerdict::Differs => CatalogMatch::WrongPath {
                claimed: entry.name.clone(),
            },
        };
    }
    // The file name may extend the entry name (`xdg-desktop-portal-gnome`) or only share its
    // first 15 characters (`systemd-journal-evil`): the kernel shows both under the entry's
    // `comm`, so both are judged on where they live, never skipped.
    let mut derived = entry.clone();
    derived.expected_paths = entry
        .expected_paths
        .iter()
        .map(|p| match p.strip_suffix(entry.name.as_str()) {
            Some(dir) => format!("{dir}{real_name}"),
            None => p.clone(),
        })
        .collect();
    match entry_matches_path(&derived, exe, vars) {
        PathVerdict::Differs => CatalogMatch::WrongPath {
            claimed: entry.name.clone(),
        },
        PathVerdict::Matches | PathVerdict::Unknown => CatalogMatch::NotListed,
    }
}

/// Whether the entry expects no executable file at all.
pub fn expects_no_executable(entry: &Entry) -> bool {
    entry.expected_paths.iter().any(|p| p == NO_EXECUTABLE)
}

pub(crate) enum PathVerdict {
    Matches,
    Differs,
    /// The executable path is not known, so it cannot be compared.
    Unknown,
}

pub(crate) fn entry_matches_path(
    entry: &Entry,
    exe: &Path,
    vars: &dyn Fn(&str) -> Option<String>,
) -> PathVerdict {
    if exe.as_os_str().is_empty() {
        return if expects_no_executable(entry) {
            PathVerdict::Matches
        } else {
            PathVerdict::Unknown
        };
    }
    let exe_text = normalize(&exe.to_string_lossy(), entry.os);
    let sep = separator(entry.os);
    let exe_chars: Vec<char> = exe_text.chars().collect();
    let matched = entry
        .expected_paths
        .iter()
        .filter(|p| p.as_str() != NO_EXECUTABLE)
        .flat_map(|pattern| {
            // A per-user location belongs to whichever account installed the program, not
            // only to the account KernelPulse runs under (another user, an elevated admin, a
            // service): the process value is tried first, then any profile.
            let mut candidates: Vec<String> = expand(pattern, entry.os, vars).into_iter().collect();
            if entry.os == Os::Windows && pattern.contains(LOCAL_APP_DATA) {
                candidates.push(pattern.replace(LOCAL_APP_DATA, ANY_PROFILE_LOCAL_APP_DATA));
            }
            candidates
        })
        .any(|pattern| {
            let pattern: Vec<char> = normalize(&pattern, entry.os).chars().collect();
            glob(&pattern, &exe_chars, sep)
        });
    if matched {
        PathVerdict::Matches
    } else {
        PathVerdict::Differs
    }
}

/// Per-user variable of the catalog patterns.
const LOCAL_APP_DATA: &str = "%LocalAppData%";

/// Any account's `%LocalAppData%` (the drive and the user folder are wildcards).
const ANY_PROFILE_LOCAL_APP_DATA: &str = "*\\Users\\*\\AppData\\Local";

/// Does `signer` satisfy the `expected` signer of an entry?
pub fn signer_matches(expected: &str, signer: &str) -> bool {
    let (expected, signer) = (expected.trim().to_lowercase(), signer.trim().to_lowercase());
    match expected.strip_suffix('*') {
        Some(prefix) => signer.starts_with(prefix),
        None => signer == expected,
    }
}

fn separator(os: Os) -> char {
    match os {
        Os::Windows => '\\',
        Os::Linux => '/',
    }
}

/// Windows: lower case, backslashes, no `\\?\` prefix, no trailing separator. Linux: as is.
fn normalize(path: &str, os: Os) -> String {
    match os {
        Os::Linux => path.to_string(),
        Os::Windows => {
            let path = path.replace('/', "\\").to_lowercase();
            let path = path.strip_prefix("\\\\?\\").unwrap_or(&path);
            path.trim_end_matches('\\').to_string()
        }
    }
}

/// Replaces `%NAME%` by the value of the variable. `None` when a variable has no value.
fn expand(pattern: &str, os: Os, vars: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    if os == Os::Linux || !pattern.contains('%') {
        return Some(pattern.to_string());
    }
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after.find('%')?;
        let name = &after[..end];
        let value = vars(name).or_else(|| default_var(name))?;
        out.push_str(value.trim_end_matches(['\\', '/']));
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// Usual values of the Windows variables, used when the process does not define them (and by
/// the tests, which run on other operating systems).
fn default_var(name: &str) -> Option<String> {
    let value = match name.to_ascii_uppercase().as_str() {
        "SYSTEMROOT" | "WINDIR" => "C:\\Windows",
        "PROGRAMFILES" | "PROGRAMW6432" => "C:\\Program Files",
        "PROGRAMFILES(X86)" => "C:\\Program Files (x86)",
        "PROGRAMDATA" => "C:\\ProgramData",
        "SYSTEMDRIVE" => "C:",
        _ => return None,
    };
    Some(value.to_string())
}

/// Variables of this process that catalog patterns use, read once.
fn process_var(name: &str) -> Option<String> {
    static VARS: OnceLock<HashMap<String, String>> = OnceLock::new();
    let vars = VARS.get_or_init(|| {
        [
            "SystemRoot",
            "windir",
            "ProgramFiles",
            "ProgramW6432",
            "ProgramFiles(x86)",
            "ProgramData",
            "SystemDrive",
            "LocalAppData",
        ]
        .iter()
        .filter_map(|n| std::env::var(n).ok().map(|v| (n.to_ascii_uppercase(), v)))
        .collect()
    });
    vars.get(&name.to_ascii_uppercase()).cloned()
}

/// Glob matching: `*` any text without a separator, `**` any text.
fn glob(pattern: &[char], text: &[char], sep: char) -> bool {
    match pattern.first() {
        None => text.is_empty(),
        Some('*') => {
            let double = pattern.get(1) == Some(&'*');
            let rest = if double { &pattern[2..] } else { &pattern[1..] };
            for i in 0..=text.len() {
                if glob(rest, &text[i..], sep) {
                    return true;
                }
                if i < text.len() && !double && text[i] == sep {
                    break;
                }
            }
            false
        }
        Some(&c) => text.first() == Some(&c) && glob(&pattern[1..], &text[1..], sep),
    }
}
