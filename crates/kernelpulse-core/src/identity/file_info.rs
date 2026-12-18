//! What the file of a program says about itself: size, dates, version, certificate country, and
//! when KernelPulse first saw it. Read on demand, for the card of one program; the reads touch
//! the disk and the history, so the interface calls this from a worker thread.

use std::path::Path;
use std::time::SystemTime;

use crate::history::store::Store;
use crate::platform::{shell, wintrust};

/// The facts about one executable file. A fact that cannot be read is `None`, never a made-up
/// value.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FileInfo {
    pub file_name: String,
    /// `FileVersion` of the version resource (Windows).
    pub version: Option<String>,
    pub size: Option<u64>,
    /// Unix seconds; not every file system records it.
    pub created: Option<f64>,
    /// Unix seconds.
    pub modified: Option<f64>,
    /// Unix seconds, from the history of KernelPulse (`known_executables`).
    pub first_seen: Option<f64>,
    /// Two-letter country of the certificate that signed the file, when it is valid and says one.
    pub signer_country: Option<String>,
}

/// Reads the facts about `exe`. `history` is the database where first sightings are recorded; a
/// history that cannot be read only costs the first sighting.
pub fn read_file_info(exe: &Path, history: Option<&Path>) -> FileInfo {
    let meta = std::fs::metadata(exe).ok();
    let unix = |t: std::io::Result<SystemTime>| {
        t.ok()
            .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|d| d.as_secs_f64())
    };
    // Past the old 260-character limit the version and the signature only read in the extended
    // form of the path.
    let long = shell::extended_path(exe);
    let first_seen = history
        .and_then(|db| Store::open_read_only(db).ok())
        .and_then(|store| store.first_seen(exe).ok().flatten());
    FileInfo {
        file_name: exe
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        version: shell::file_version(&long),
        size: meta.as_ref().map(|m| m.len()),
        created: meta.as_ref().and_then(|m| unix(m.created())),
        modified: meta.as_ref().and_then(|m| unix(m.modified())),
        first_seen,
        signer_country: wintrust::signer_country(&long).and_then(|c| country_code(&c)),
    }
}

/// A country as two ASCII letters, upper case; anything else is dropped (the text comes from a
/// certificate somebody else made).
pub fn country_code(text: &str) -> Option<String> {
    let text = text.trim();
    (text.len() == 2 && text.bytes().all(|b| b.is_ascii_alphabetic()))
        .then(|| text.to_ascii_uppercase())
}
