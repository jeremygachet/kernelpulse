//! Owned by T04.
//!
//! Single-instance file lock of the collector.
//!
//! The lock is an advisory lock on a file in the user's runtime directory
//! (`File::try_lock`, no extra crate). The operating system drops it when the process ends,
//! however it ends, so a crashed collector never leaves a stale lock behind.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

use kernelpulse_core::config::{data_dir, project_dirs};

const LOCK_FILE_NAME: &str = "collector.lock";

/// Why the lock could not be taken.
#[derive(Debug)]
pub enum LockError {
    /// Another collector of the same user holds the lock: a benign, expected outcome (autostart
    /// plus a manual launch).
    AlreadyRunning,
    /// The lock directory or file could not be created, opened or locked: a real failure, the
    /// collector would silently never run.
    Io { what: String, source: io::Error },
}

impl std::fmt::Display for LockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AlreadyRunning => f.write_str("another collector instance is already running"),
            Self::Io { what, source } => write!(f, "{what}: {source}"),
        }
    }
}

impl std::error::Error for LockError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::AlreadyRunning => None,
            Self::Io { source, .. } => Some(source),
        }
    }
}

/// Held for as long as this collector runs; dropping it releases the lock.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
    path: PathBuf,
}

impl InstanceLock {
    /// Takes the lock stored in `dir`, creating the directory if needed.
    /// Fails with [`LockError::AlreadyRunning`] when another collector of the same user holds
    /// it, and with [`LockError::Io`] for any other reason.
    pub fn acquire(dir: &Path) -> Result<Self, LockError> {
        std::fs::create_dir_all(dir).map_err(|source| LockError::Io {
            what: format!("cannot create the lock directory {}", dir.display()),
            source,
        })?;
        let path = dir.join(LOCK_FILE_NAME);
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(|source| LockError::Io {
                what: format!("cannot open the lock file {}", path.display()),
                source,
            })?;
        match file.try_lock() {
            Ok(()) => Ok(Self { _file: file, path }),
            Err(TryLockError::WouldBlock) => Err(LockError::AlreadyRunning),
            Err(TryLockError::Error(source)) => Err(LockError::Io {
                what: format!("cannot lock {}", path.display()),
                source,
            }),
        }
    }

    /// Takes the lock in the default location (see [`default_lock_dir`]).
    pub fn acquire_default() -> Result<Self, LockError> {
        Self::acquire(&default_lock_dir())
    }

    /// Path of the lock file.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// The user's runtime directory (`$XDG_RUNTIME_DIR/kernelpulse` on Linux); the data directory
/// where the system has no such directory (Windows).
pub fn default_lock_dir() -> PathBuf {
    project_dirs()
        .and_then(|d| d.runtime_dir().map(Path::to_path_buf))
        .unwrap_or_else(data_dir)
}
