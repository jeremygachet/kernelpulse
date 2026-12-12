//! Owned by T29.
//!
//! Table of executables already seen on this machine (new-application detection, M4) and the
//! watcher that turns the first sight of an executable into an anomaly.
//!
//! An executable is keyed by `(path, size, modification time)`: nothing is hashed in the
//! collection loop (hashing hundreds of binaries at the first collection would be an I/O spike).
//! The SHA-256 is computed later by a background worker, one file per 10 s, at idle I/O
//! priority; it only serves to tell a binary that was really replaced from one that was merely
//! touched.
//!
//! The executables present at the very first collection are registered without a novelty alert
//! (`meta.baseline_done`). The impersonation check (R2, [`catalog_check`], pure) runs on every
//! first sight of an executable, baseline included.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::UNIX_EPOCH;

use anyhow::Result;
use rusqlite::{OptionalExtension, params};

use super::store::Store;
use crate::analyzer::Anomaly;
use crate::config::Os;
use crate::identity::{self, AppIdentity, CatalogMatch, catalog_check};
use crate::lang::Lang;
use crate::model::{Pid, ProcInfo};

/// One file hashed per this many seconds.
pub const HASH_INTERVAL_SECS: f64 = 10.0;

const META_BASELINE_DONE: &str = "baseline_done";

const TABLE: &str = "CREATE TABLE IF NOT EXISTS known_executables (
    path        TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    size        INTEGER NOT NULL,
    mtime       REAL NOT NULL,
    sha256      TEXT,
    first_seen  REAL NOT NULL,
    publisher   TEXT,
    prev_sha256 TEXT
) WITHOUT ROWID";

/// What the table says about an executable that was just observed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Observation {
    /// Never seen at this path.
    New,
    /// Same path, size and modification time as before.
    Known,
    /// Same path, but the size or the modification time moved: the content may have changed.
    Changed,
}

/// What recording a hash revealed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashOutcome {
    /// First hash of the file, or nothing to compare it with.
    Recorded,
    /// The file was touched or rewritten with the same content.
    Unchanged,
    /// The content differs from the one known before the file changed.
    Modified,
}

/// An executable whose hash is still to be computed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingHash {
    pub path: PathBuf,
    pub name: String,
}

fn path_key(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

impl Store {
    fn ensure_known_executables(&self) -> Result<()> {
        self.conn.execute(TABLE, [])?;
        Ok(())
    }

    /// Registers the sighting of an executable. `name` is the process name (needed to check the
    /// catalog). No hashing: the key is `(path, size, mtime)`.
    pub fn observe_executable(
        &self,
        path: &Path,
        name: &str,
        size: u64,
        mtime: f64,
        now: f64,
    ) -> Result<Observation> {
        self.ensure_known_executables()?;
        let key = path_key(path);
        let size = i64::try_from(size).unwrap_or(i64::MAX);
        let row: Option<(i64, f64)> = self
            .conn
            .query_row(
                "SELECT size, mtime FROM known_executables WHERE path = ?1",
                [&key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        match row {
            None => {
                self.conn.execute(
                    "INSERT INTO known_executables (path, name, size, mtime, first_seen)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![key, name, size, mtime, now],
                )?;
                Ok(Observation::New)
            }
            Some((s, m)) if s == size && m == mtime => Ok(Observation::Known),
            Some(_) => {
                // The hash is to be recomputed; the previous one is kept for the comparison.
                self.conn.execute(
                    "UPDATE known_executables
                     SET name = ?2, size = ?3, mtime = ?4,
                         prev_sha256 = COALESCE(sha256, prev_sha256), sha256 = NULL
                     WHERE path = ?1",
                    params![key, name, size, mtime],
                )?;
                Ok(Observation::Changed)
            }
        }
    }

    /// Up to `limit` executables whose hash has not been computed yet, oldest first.
    pub fn pending_hashes(&self, limit: usize) -> Result<Vec<PendingHash>> {
        self.ensure_known_executables()?;
        let mut stmt = self.conn.prepare(
            "SELECT path, name FROM known_executables
             WHERE sha256 IS NULL ORDER BY first_seen, path LIMIT ?1",
        )?;
        let rows = stmt.query_map([i64::try_from(limit).unwrap_or(i64::MAX)], |r| {
            Ok(PendingHash {
                path: PathBuf::from(r.get::<_, String>(0)?),
                name: r.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Records the SHA-256 of an executable (an empty string marks a file that cannot be read,
    /// so that it is not retried forever) and says whether it differs from the previous one.
    pub fn set_hash(&self, path: &Path, sha256: &str) -> Result<HashOutcome> {
        self.ensure_known_executables()?;
        let key = path_key(path);
        let previous: Option<String> = self
            .conn
            .query_row(
                "SELECT prev_sha256 FROM known_executables WHERE path = ?1",
                [&key],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        self.conn.execute(
            "UPDATE known_executables SET sha256 = ?2, prev_sha256 = NULL WHERE path = ?1",
            params![key, sha256],
        )?;
        Ok(match previous.filter(|p| !p.is_empty()) {
            _ if sha256.is_empty() => HashOutcome::Recorded,
            None => HashOutcome::Recorded,
            Some(p) if p == sha256 => HashOutcome::Unchanged,
            Some(_) => HashOutcome::Modified,
        })
    }

    /// Remembers the verified publisher of an executable (display only).
    pub fn set_publisher(&self, path: &Path, publisher: &str) -> Result<()> {
        self.ensure_known_executables()?;
        self.conn.execute(
            "UPDATE known_executables SET publisher = ?2 WHERE path = ?1",
            params![path_key(path), publisher],
        )?;
        Ok(())
    }

    /// Whether the first collection (the baseline) has been recorded.
    pub fn baseline_done(&self) -> Result<bool> {
        let value: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                [META_BASELINE_DONE],
                |r| r.get(0),
            )
            .optional()?;
        Ok(value.is_some())
    }

    /// Records that the first collection is over: executables seen from now on are new.
    pub fn mark_baseline_done(&self, now: f64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![META_BASELINE_DONE, now.to_string()],
        )?;
        Ok(())
    }
}

/// What the watcher asks of the machine: identity of a program and hash of a file. Injectable
/// for tests.
pub trait ExeProbe: Send + Sync {
    fn identify(&self, exe: &Path) -> AppIdentity;
    fn sha256(&self, exe: &Path) -> Result<String>;
}

/// The probe of the real machine.
pub struct SystemProbe;

impl ExeProbe for SystemProbe {
    fn identify(&self, exe: &Path) -> AppIdentity {
        identity::identify(exe, Lang::En)
    }

    fn sha256(&self, exe: &Path) -> Result<String> {
        identity::sha256(exe)
    }
}

/// Background thread that hashes the files it is given, at idle I/O priority.
struct HashWorker {
    jobs: Sender<PathBuf>,
    results: Receiver<(PathBuf, Result<String, String>)>,
}

impl HashWorker {
    fn spawn(probe: Arc<dyn ExeProbe>) -> Option<Self> {
        let (jobs, job_rx) = channel::<PathBuf>();
        let (result_tx, results) = channel();
        std::thread::Builder::new()
            .name("kernelpulse-hasher".into())
            .spawn(move || {
                if let Err(e) = crate::platform::priority::lower_thread_io_priority() {
                    log::debug!("hash worker keeps its I/O priority: {e:#}");
                }
                while let Ok(path) = job_rx.recv() {
                    let hash = probe.sha256(&path).map_err(|e| format!("{e:#}"));
                    if result_tx.send((path, hash)).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self { jobs, results })
    }
}

/// Size and modification time (Unix seconds) of a file; zeros when it cannot be read.
fn file_stamp(path: &Path) -> (u64, f64) {
    std::fs::metadata(path)
        .map(|m| {
            let mtime = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0.0, |d| d.as_secs_f64());
            (m.len(), mtime)
        })
        .unwrap_or((0, 0.0))
}

/// Turns the sighting of executables into anomalies (new application, impersonation) and
/// drives the deferred hashing.
pub struct ExeWatcher {
    probe: Arc<dyn ExeProbe>,
    os: Os,
    baseline_done: Option<bool>,
    /// Process instances already looked at (pid, start time): a running program costs no `stat`.
    seen: HashSet<(Pid, u64)>,
    /// Running programs by executable path, to put a pid on a late (hash) alert.
    running: HashMap<PathBuf, (Pid, String)>,
    worker: Option<HashWorker>,
    in_flight: bool,
    last_submit: Option<f64>,
    submitted: usize,
}

impl ExeWatcher {
    pub fn new(probe: Arc<dyn ExeProbe>, os: Os) -> Self {
        Self {
            probe,
            os,
            baseline_done: None,
            seen: HashSet::new(),
            running: HashMap::new(),
            worker: None,
            in_flight: false,
            last_submit: None,
            submitted: 0,
        }
    }

    /// A watcher over the real machine.
    pub fn system() -> Self {
        Self::new(Arc::new(SystemProbe), Os::current())
    }

    /// Number of files handed to the hash worker so far.
    pub fn hash_jobs_submitted(&self) -> usize {
        self.submitted
    }

    /// Whether a file is being hashed.
    pub fn hashing_in_flight(&self) -> bool {
        self.in_flight
    }

    /// Looks at the processes of one collection. Returns the anomalies to raise: an impersonation
    /// (always, baseline included) or a new application (never during the baseline).
    pub fn observe(&mut self, store: &Store, procs: &[ProcInfo], now: f64) -> Result<Vec<Anomaly>> {
        let baseline_done = match self.baseline_done {
            Some(done) => done,
            None => store.baseline_done()?,
        };
        let mut out = Vec::new();
        let mut current = HashSet::new();
        let mut failures = 0usize;
        self.running.clear();
        for p in procs {
            let Some(exe) = p.exe.as_deref().filter(|e| !e.is_empty()) else {
                continue;
            };
            let key = (p.pid, p.start_time);
            current.insert(key);
            let path = PathBuf::from(exe);
            self.running.insert(path.clone(), (p.pid, p.name.clone()));
            if self.seen.contains(&key) {
                continue;
            }
            let (size, mtime) = file_stamp(&path);
            // A sighting counts only once the table has taken it: if the write fails (database
            // busy), the process is looked at again at the next collection, and the alert is
            // not lost. The other processes of this collection are still handled.
            match store.observe_executable(&path, &p.name, size, mtime, now) {
                Ok(Observation::New) => {
                    self.seen.insert(key);
                }
                Ok(_) => {
                    self.seen.insert(key);
                    continue;
                }
                Err(e) => {
                    if failures == 0 {
                        log::warn!("cannot register {}, will retry: {e:#}", path.display());
                    }
                    failures += 1;
                    continue;
                }
            }
            if let CatalogMatch::WrongPath { claimed } = catalog_check(&p.name, &path, self.os) {
                out.push(Anomaly::impersonation(p.pid, &p.name, &claimed, now));
            } else if baseline_done {
                out.push(self.appearance(store, p.pid, &p.name, &path, now));
            }
        }
        self.seen.retain(|k| current.contains(k));
        // The baseline is over only when every executable of the first collection is registered.
        if failures == 0 {
            if !baseline_done {
                store.mark_baseline_done(now)?;
            }
            self.baseline_done = Some(true);
        }
        Ok(out)
    }

    /// The anomaly of an executable that appeared: impersonation when the identity shows an
    /// unexpected signer, otherwise a new application.
    fn appearance(&self, store: &Store, pid: Pid, name: &str, path: &Path, now: f64) -> Anomaly {
        let identity = self.probe.identify(path);
        if let Some(i) = &identity.impersonation {
            return Anomaly::impersonation(pid, name, &i.claimed, now);
        }
        if let crate::identity::Signature::Verified { signer } = &identity.signature {
            // Display only: failing to store the publisher must not lose the alert.
            if let Err(e) = store.set_publisher(path, signer) {
                log::warn!("cannot store the publisher of {}: {e:#}", path.display());
            }
        }
        Anomaly::new_application(pid, name, &identity.signature, now)
    }

    /// One step of the deferred hashing: collects the finished hash, if any, then starts the next
    /// file when 10 s have passed since the previous one. Returns the anomalies of binaries whose
    /// content turned out to have changed.
    pub fn hash_step(&mut self, store: &Store, now: f64) -> Result<Vec<Anomaly>> {
        let mut out = Vec::new();
        if let Some(worker) = &self.worker {
            loop {
                match worker.results.try_recv() {
                    Ok((path, result)) => {
                        self.in_flight = false;
                        let hash = result.unwrap_or_else(|e| {
                            log::debug!("cannot hash {}: {e}", path.display());
                            String::new()
                        });
                        if store.set_hash(&path, &hash)? == HashOutcome::Modified {
                            let (pid, name) =
                                self.running.get(&path).cloned().unwrap_or_else(|| {
                                    let name = path
                                        .file_name()
                                        .map(|n| n.to_string_lossy().into_owned())
                                        .unwrap_or_default();
                                    (0, name)
                                });
                            out.push(self.appearance(store, pid, &name, &path, now));
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.worker = None;
                        self.in_flight = false;
                        break;
                    }
                }
            }
        }
        if self.in_flight
            || self
                .last_submit
                .is_some_and(|t| now - t < HASH_INTERVAL_SECS)
        {
            return Ok(out);
        }
        let Some(job) = store.pending_hashes(1)?.into_iter().next() else {
            return Ok(out);
        };
        if self.worker.is_none() {
            self.worker = HashWorker::spawn(self.probe.clone());
        }
        if let Some(worker) = &self.worker
            && worker.jobs.send(job.path).is_ok()
        {
            self.in_flight = true;
            self.last_submit = Some(now);
            self.submitted += 1;
        }
        Ok(out)
    }
}
