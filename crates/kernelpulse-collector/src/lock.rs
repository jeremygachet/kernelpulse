//! Owned by T04.
//!
//! Single-instance file lock of the collector.
//!
//! The lock is an advisory lock on a file in the user's runtime directory
//! (`File::try_lock`, no extra crate). The operating system drops it when the process ends,
//! however it ends, so a crashed collector never leaves a stale lock behind.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use kernelpulse_core::config::{data_dir, project_dirs};

const LOCK_FILE_NAME: &str = "collector.lock";

/// Held for as long as this collector runs; dropping it releases the lock.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
    path: PathBuf,
}

impl InstanceLock {
    /// Takes the lock stored in `dir`, creating the directory if needed.
    /// Fails when another collector of the same user holds it.
    pub fn acquire(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("cannot create the lock directory {}", dir.display()))?;
        let path = dir.join(LOCK_FILE_NAME);
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .with_context(|| format!("cannot open the lock file {}", path.display()))?;
        match file.try_lock() {
            Ok(()) => Ok(Self { _file: file, path }),
            Err(TryLockError::WouldBlock) => {
                bail!("another collector instance is already running")
            }
            Err(TryLockError::Error(e)) => {
                Err(e).with_context(|| format!("cannot lock {}", path.display()))
            }
        }
    }

    /// Takes the lock in the default location (see [`default_lock_dir`]).
    pub fn acquire_default() -> Result<Self> {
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
