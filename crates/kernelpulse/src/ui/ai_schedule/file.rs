//! `scheduled_analyses.json` and what keeps it safe: reading it without trusting it, writing it
//! atomically, never overwriting what could not be read, and the lock that two interfaces of the
//! same user share.
//!
//! The file holds dossiers in clear text, and it is a file anybody who can write to the data
//! folder can edit: what it holds is only ever sent after a click on it (see the parent module).
//! Here its size is capped, a file that cannot be understood is put aside rather than replaced,
//! and a file that cannot be read right now is left alone.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::ScheduledAnalysis;
use kernelpulse_ai::subject::{AiSubject, AlertRef};
use kernelpulse_core::lang::Lang;

/// Name of the file, in the data folder of the interface.
const FILE_NAME: &str = "scheduled_analyses.json";
/// Format of the file, for a later change of it.
const FILE_VERSION: u64 = 1;
/// A file larger than this is not read: it is put aside.
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// A dossier larger than this is neither scheduled nor accepted from the file.
pub const MAX_DOSSIER_BYTES: usize = 256 * 1024;
/// Copies of unreadable files kept (`.bad`, `.bad.1`, `.bad.2`), the newest first.
const KEPT_COPIES: u32 = 3;

/// Where the file of an interface whose history is `db_path` lives: beside it, in the same data
/// folder as the other files of the interface (and so wherever a test puts them).
pub fn file_beside(db_path: &Path) -> PathBuf {
    db_path.with_file_name(FILE_NAME)
}

// ---------------------------------------------------------------------------------------------
// Entries

fn subject_to_json(subject: &AiSubject) -> Value {
    match subject {
        AiSubject::Process(pid) => json!({ "kind": "process", "pid": pid }),
        AiSubject::Program(name) => json!({ "kind": "program", "name": name }),
        AiSubject::Alert(a) => json!({
            "kind": "alert", "ts": a.ts, "pid": a.pid, "name": a.name, "alert_kind": a.kind
        }),
        AiSubject::Machine { from, to } => json!({ "kind": "machine", "from": from, "to": to }),
    }
}

fn subject_from_json(value: &Value) -> Option<AiSubject> {
    let text = |key: &str| value.get(key)?.as_str().map(str::to_string);
    let number = |key: &str| value.get(key)?.as_f64();
    let pid = |key: &str| u32::try_from(value.get(key)?.as_u64()?).ok();
    match value.get("kind")?.as_str()? {
        "process" => Some(AiSubject::Process(pid("pid")?)),
        "program" => Some(AiSubject::Program(text("name")?)),
        "alert" => Some(AiSubject::Alert(AlertRef {
            ts: number("ts")?,
            pid: pid("pid")?,
            name: text("name")?,
            kind: text("alert_kind")?,
        })),
        "machine" => Some(AiSubject::Machine {
            from: number("from")?,
            to: number("to")?,
        }),
        _ => None,
    }
}

fn item_to_json(item: &ScheduledAnalysis) -> Value {
    json!({
        "id": item.id,
        "subject": subject_to_json(&item.subject),
        "name": item.name,
        "who": item.who,
        "dossier": item.dossier,
        "trigger": item.trigger,
        "conditions": item.conditions,
        "created": item.created,
        "provider": item.provider,
        "model": item.model,
        "effort": item.effort,
        "lang": item.lang,
    })
}

fn item_from_json(value: &Value) -> Option<ScheduledAnalysis> {
    let dossier = value.get("dossier")?.as_str()?;
    if dossier.len() > MAX_DOSSIER_BYTES {
        return None;
    }
    Some(ScheduledAnalysis {
        id: value.get("id")?.as_u64()?,
        subject: subject_from_json(value.get("subject")?)?,
        name: value.get("name")?.as_str()?.to_string(),
        who: value.get("who")?.as_str()?.to_string(),
        dossier: dossier.to_string(),
        trigger: serde_json::from_value(value.get("trigger")?.clone()).ok()?,
        conditions: serde_json::from_value(value.get("conditions")?.clone()).ok()?,
        created: value.get("created")?.as_f64()?,
        provider: serde_json::from_value(value.get("provider")?.clone()).ok()?,
        model: value.get("model")?.as_str().map(str::to_string),
        // Written since the effort and the language are frozen too; a file from before has
        // neither, which reads as "not what is used now", and asks.
        effort: value
            .get("effort")
            .and_then(Value::as_str)
            .map(str::to_string),
        lang: value
            .get("lang")
            .and_then(|v| serde_json::from_value::<Lang>(v.clone()).ok())
            .unwrap_or_default(),
    })
}

// ---------------------------------------------------------------------------------------------
// Reading

/// Why a file could not be read.
enum Failure {
    /// It exists and cannot be read now (locked, no right, a folder...): left alone.
    Unreadable(io::Error),
    /// It was read, and it is no list of analyses.
    Damaged(String),
}

/// What is in `bytes`, and how many entries were left out (they make no sense, are too big or
/// repeat an identifier).
fn parse(bytes: &[u8]) -> Result<(Vec<ScheduledAnalysis>, usize), String> {
    let text = std::str::from_utf8(bytes).map_err(|e| format!("not valid text: {e}"))?;
    let root: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    let list = root
        .get("analyses")
        .and_then(Value::as_array)
        .ok_or("no list of analyses")?;
    let mut items: Vec<ScheduledAnalysis> = Vec::new();
    for item in list.iter().filter_map(item_from_json) {
        if !items.iter().any(|i| i.id == item.id) {
            items.push(item);
        }
    }
    let left_out = list.len() - items.len();
    Ok((items, left_out))
}

/// The bytes of the file, none when it is missing.
fn read_bytes(path: &Path) -> Result<Option<Vec<u8>>, Failure> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Failure::Unreadable(e)),
    };
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(Failure::Unreadable)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(Failure::Damaged(format!(
            "larger than {MAX_FILE_BYTES} bytes"
        )));
    }
    Ok(Some(bytes))
}

fn read_strict(path: &Path) -> Result<(Vec<ScheduledAnalysis>, usize), Failure> {
    match read_bytes(path)? {
        None => Ok((Vec::new(), 0)),
        Some(bytes) => parse(&bytes).map_err(Failure::Damaged),
    }
}

/// What the file at `path` holds. A file that is missing, cannot be read or makes no sense holds
/// nothing, and an entry that makes no sense is left out without taking the others with it. This
/// does not touch the file: [`open`] is what the interface uses.
pub fn read_file(path: &Path) -> Vec<ScheduledAnalysis> {
    read_strict(path)
        .map(|(items, _)| items)
        .unwrap_or_default()
}

/// What reading the file for the interface gave.
pub struct Opened {
    pub items: Vec<ScheduledAnalysis>,
    pub state: State,
}

pub enum State {
    Readable,
    /// The file (or the part of it that made no sense) was kept under this name, and the list
    /// goes on with what could be read.
    PutAside(String),
    /// The file exists and could be neither read nor put aside: it is left alone, and nothing is
    /// written over it until it can be read.
    Unreadable(io::Error),
}

/// Reads the file for the interface, with the lock held. A file that makes no sense (or is too
/// big) is renamed `.bad` and the list starts empty; one with entries that make no sense is kept
/// as `.bad` and rewritten without them; one that cannot be read stays untouched.
pub fn open(path: &Path) -> Opened {
    let unreadable = |e| Opened {
        items: Vec::new(),
        state: State::Unreadable(e),
    };
    match read_strict(path) {
        Ok((items, 0)) => Opened {
            items,
            state: State::Readable,
        },
        Ok((items, left_out)) => {
            log::warn!(
                "{left_out} entr(ies) of {} cannot be used: the file is kept aside",
                path.display()
            );
            match put_aside(path, true) {
                Ok(name) => {
                    if let Err(e) = write_or_remove(path, &items) {
                        log::warn!("{} cannot be rewritten: {e}", path.display());
                    }
                    Opened {
                        items,
                        state: State::PutAside(name),
                    }
                }
                Err(e) => unreadable(e),
            }
        }
        Err(Failure::Unreadable(e)) => {
            log::warn!("{} cannot be read: {e}", path.display());
            unreadable(e)
        }
        Err(Failure::Damaged(reason)) => {
            log::warn!("{} is unusable ({reason}): put aside", path.display());
            match put_aside(path, false) {
                Ok(name) => Opened {
                    items: Vec::new(),
                    state: State::PutAside(name),
                },
                Err(e) => unreadable(e),
            }
        }
    }
}

/// `scheduled_analyses.json` -> `.bad`, `.bad.1`, `.bad.2`.
fn aside_name(path: &Path, n: u32) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match n {
        0 => path.with_file_name(format!("{name}.bad")),
        n => path.with_file_name(format!("{name}.bad.{n}")),
    }
}

/// Keeps `path` as `.bad` (copied, or moved when `copy` is false), after pushing the older copies
/// down and letting the oldest go. Returns the name of the copy.
fn put_aside(path: &Path, copy: bool) -> io::Result<String> {
    let last = KEPT_COPIES - 1;
    let _ = std::fs::remove_file(aside_name(path, last));
    for n in (0..last).rev() {
        let from = aside_name(path, n);
        if from.exists() {
            std::fs::rename(&from, aside_name(path, n + 1))?;
        }
    }
    let aside = aside_name(path, 0);
    if copy {
        std::fs::copy(path, &aside)?;
    } else {
        std::fs::rename(path, &aside)?;
    }
    Ok(aside
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned())
}

/// Removes the temporary files a write that was cut short left in the folder: they hold a
/// dossier in clear. The lock must be held, or one could be a write in progress.
pub fn remove_stale_temporaries(path: &Path) {
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    let prefix = format!(
        "{}.",
        path.file_name().unwrap_or_default().to_string_lossy()
    );
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(&prefix) && name.ends_with(".tmp") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Writing

/// Writes `items` to `path`: a temporary file next to it, then a rename, so that the file is
/// always the old one or the new one. A list that would not be read back (too big) is refused.
pub fn write_file(path: &Path, items: &[ScheduledAnalysis]) -> io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = path.with_file_name(tmp_name);
    let root = json!({
        "version": FILE_VERSION,
        "analyses": items.iter().map(item_to_json).collect::<Vec<_>>(),
    });
    let text = serde_json::to_string_pretty(&root)?;
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the list would be larger than 1 MiB",
        ));
    }
    let write = || -> io::Result<()> {
        let mut file = File::create(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Writes the file, or removes it when nothing is scheduled any more.
pub fn write_or_remove(path: &Path, items: &[ScheduledAnalysis]) -> io::Result<()> {
    if items.is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    write_file(path, items)
}

// ---------------------------------------------------------------------------------------------
// The lock

/// Held while the list is read, changed and written, so that two interfaces of the same user
/// never overwrite each other; released when dropped (or when the process ends, however it ends).
#[derive(Debug)]
pub struct Lock {
    _file: File,
}

/// Takes the lock stored beside `path`. Fails with `WouldBlock` when the other interface holds
/// it: it is never waited for (the interface thread must not stall), the caller tries again.
pub fn lock(path: &Path) -> io::Result<Lock> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Lock { _file: file }),
        Err(TryLockError::WouldBlock) => Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "another window of KernelPulse is using the list",
        )),
        Err(TryLockError::Error(e)) => Err(e),
    }
}
