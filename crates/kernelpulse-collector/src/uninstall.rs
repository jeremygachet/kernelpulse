//! `--uninstall [--purge-data]`: removes what KernelPulse leaves outside its program folder.
//!
//! The automatic start and its hash always go. The history, the settings and the API keys go
//! only when asked for. The program files are the business of whoever installed them (the
//! scripts of `scripts/`, a future installer), which calls this first.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::DATA_DIR_ENV;
use crate::autostart::Autostart;
use crate::lock::{InstanceLock, LockError};

/// Name of the folder of the application, directly under the settings or data folder of the user.
const FOLDER_NAME: &str = "kernelpulse";

/// Option of the interface that empties the keyring.
const DELETE_KEYS_FLAG: &str = "--delete-api-keys";

/// A folder that belongs to the application. Only its base is given: the last component is
/// always [`FOLDER_NAME`], so that no mistake can designate the folder of someone else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnFolder {
    path: PathBuf,
}

impl OwnFolder {
    pub fn new(base: PathBuf) -> Self {
        Self {
            path: base.join(FOLDER_NAME),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Deletes the folder and its content. A link is never followed: one in place of the folder
    /// is refused, one inside it is removed without its target (`remove_dir_all` does that).
    fn delete(&self) -> Outcome {
        if !self.path.is_absolute() {
            return Outcome::Failed("refused, not an absolute path".to_string());
        }
        match fs::symlink_metadata(&self.path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Outcome::Absent,
            Err(e) => Outcome::Failed(e.to_string()),
            // Also true for a junction.
            Ok(m) if m.file_type().is_symlink() => {
                Outcome::Failed("refused, it is a link to another folder".to_string())
            }
            Ok(_) => fs::remove_dir_all(&self.path).into(),
        }
    }
}

/// The folders that hold the settings and the history. Refused when the environment moves them:
/// such a folder was chosen by the user and can hold anything.
pub fn own_folders(env: &dyn Fn(&str) -> Option<String>) -> Result<Vec<OwnFolder>, String> {
    for name in [DATA_DIR_ENV, "KERNELPULSE_CONFIG_DIR"] {
        if let Some(dir) = env(name).filter(|dir| !dir.is_empty()) {
            return Err(format!(
                "refused, {name} moves them to {dir}: delete that folder yourself"
            ));
        }
    }
    let dirs = directories::BaseDirs::new().ok_or("cannot determine the user folders")?;
    // The same folder twice on Windows (`%APPDATA%`), where it also holds the window state.
    let mut folders = vec![
        OwnFolder::new(dirs.config_dir().to_path_buf()),
        OwnFolder::new(dirs.data_dir().to_path_buf()),
    ];
    folders.dedup();
    Ok(folders)
}

/// Deletes the API keys through `interface`, the KernelPulse window program. The collector does
/// not link the keyring code (nor the network code that comes with it), to stay small.
pub fn delete_keys_with(interface: &Path) -> Result<(), String> {
    if !interface.is_file() {
        return Err(format!(
            "{} not found; delete the `kernelpulse` entries of the system keyring yourself",
            interface.display()
        ));
    }
    let out = Command::new(interface)
        .arg(DELETE_KEYS_FLAG)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run {}: {e}", interface.display()))?;
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let reason = stderr.lines().next().unwrap_or("no message");
    Err(format!("{}: {reason}", interface.display()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Removed,
    Absent,
    Kept,
    Failed(String),
}

impl From<io::Result<()>> for Outcome {
    fn from(result: io::Result<()>) -> Self {
        match result {
            Ok(()) => Self::Removed,
            Err(e) => Self::Failed(e.to_string()),
        }
    }
}

/// One line of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub what: String,
    pub outcome: Outcome,
}

impl std::fmt::Display for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = &self.what;
        match &self.outcome {
            Outcome::Removed => write!(f, "removed: {what}"),
            Outcome::Absent => write!(f, "nothing to remove: {what}"),
            Outcome::Kept => write!(f, "kept: {what}"),
            Outcome::Failed(why) => write!(f, "FAILED: {what}: {why}"),
        }
    }
}

/// Everything the uninstallation acts on, injected by the tests.
pub struct Uninstaller<'a> {
    pub autostart: Autostart,
    pub folders: Result<Vec<OwnFolder>, String>,
    /// Where a running collector holds its lock.
    pub lock_dir: PathBuf,
    pub delete_keys: &'a dyn Fn() -> Result<(), String>,
}

impl Uninstaller<'_> {
    /// Does as much as possible and reports each step: one failure does not stop the others.
    pub fn run(&self, purge_data: bool) -> Vec<Step> {
        let step = |what: &str, outcome| Step {
            what: what.to_string(),
            outcome,
        };
        let other_copy = self.autostart.other_copy();
        let mut steps = vec![match &other_copy {
            Some(exe) => step(
                &format!("automatic start, it belongs to {}", exe.display()),
                Outcome::Kept,
            ),
            None => step(
                "automatic start and its recorded hash",
                match self.autostart.uninstall() {
                    Ok(()) => Outcome::Removed,
                    Err(e) => Outcome::Failed(e.to_string()),
                },
            ),
        }];
        let data = "history, settings and API keys";
        if !purge_data {
            steps.push(step(data, Outcome::Kept));
            return steps;
        }
        // They also serve the other copy, whose recorded hash is in the settings folder.
        if let Some(exe) = other_copy {
            let why = format!("refused, {} uses them too", exe.display());
            steps.push(step(data, Outcome::Failed(why)));
            return steps;
        }
        if let Err(why) = self.no_collector_running() {
            steps.push(step(data, Outcome::Failed(why)));
            return steps;
        }
        steps.push(step(
            "API keys",
            match (self.delete_keys)() {
                Ok(()) => Outcome::Removed,
                Err(why) => Outcome::Failed(why),
            },
        ));
        match &self.folders {
            Ok(folders) => steps.extend(
                folders
                    .iter()
                    .map(|f| step(&f.path.display().to_string(), f.delete())),
            ),
            Err(why) => steps.push(step("history and settings", Outcome::Failed(why.clone()))),
        }
        steps
    }

    /// A running collector would write its history again, or keep half of the files open.
    fn no_collector_running(&self) -> Result<(), String> {
        // Taking the lock would create the folder.
        if !self.lock_dir.is_dir() {
            return Ok(());
        }
        match InstanceLock::acquire(&self.lock_dir) {
            Ok(_) => Ok(()),
            Err(LockError::AlreadyRunning) => {
                Err("the collector is running, stop it first".to_string())
            }
            Err(e) => Err(format!("cannot tell whether the collector is running: {e}")),
        }
    }
}

/// The interface installed next to this collector.
pub fn interface_next_to(collector: &Path) -> PathBuf {
    collector.with_file_name(format!("kernelpulse{}", std::env::consts::EXE_SUFFIX))
}
