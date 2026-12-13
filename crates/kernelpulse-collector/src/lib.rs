//! KernelPulse collector: the only writer of the history database.
//!
//! It samples at a slow rate, runs the analyzer, persists, notifies, and serves snapshots,
//! anomalies and events to the interface over local IPC.

#![forbid(unsafe_code)]

pub mod autostart;
pub mod flush;
pub mod lock;
pub mod notify;
pub mod run;

use std::fs::{File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub use run::{Collector, RunContext, SnapshotSource, run, run_once, run_with};

/// Text printed for an unknown argument.
pub const USAGE: &str = "\
Usage: kernelpulse-collector [--foreground] [--once]
       kernelpulse-collector --install-autostart | --uninstall-autostart | --autostart-status

  --foreground          Stay attached to the terminal (Linux: log to stderr; Windows has no
                        console, the log always goes to collector.log in the data directory).
  --once                Take one sample, write it to the history and exit.
  --install-autostart   Start the collector with your session (refused from a temporary or
                        downloads folder), then exit.
  --uninstall-autostart Remove the automatic start, then exit.
  --autostart-status    Tell whether the automatic start is installed and the binary unchanged.";

/// Command line of the collector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cli {
    pub foreground: bool,
    pub once: bool,
}

/// Parses the arguments that follow the program name. Unknown arguments are an error.
pub fn parse_args(args: &[String]) -> Result<Cli, String> {
    let mut cli = Cli::default();
    for arg in args {
        match arg.as_str() {
            "--foreground" => cli.foreground = true,
            "--once" => cli.once = true,
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    Ok(cli)
}

/// Environment variable that moves the data directory (database, log). Used by tests, which
/// must never touch the data of the real user.
pub const DATA_DIR_ENV: &str = "KERNELPULSE_DATA_DIR";

/// The data directory, honouring [`DATA_DIR_ENV`] from the injected environment.
pub fn data_dir_with_env(env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
    match env(DATA_DIR_ENV) {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => kernelpulse_core::config::data_dir(),
    }
}

/// Startup warning key: the data folder chosen through [`DATA_DIR_ENV`] can be written to by
/// other users, who could replace the history database. Translated by the interface.
pub const WARN_DATA_DIR_EXPOSED: &str = "data_dir_exposed";

/// Startup warnings about the data folder. The folder of the application itself is tightened
/// when the database is opened; one moved by [`DATA_DIR_ENV`] belongs to the user, so it is
/// only reported.
pub fn data_dir_warnings(env: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    match env(DATA_DIR_ENV) {
        Some(dir)
            if !dir.is_empty()
                && kernelpulse_core::platform::fs_perms::is_writable_by_others(Path::new(&dir)) =>
        {
            vec![WARN_DATA_DIR_EXPOSED.to_string()]
        }
        _ => Vec::new(),
    }
}

/// Size above which the log file is emptied: 1 MiB.
pub const LOG_CAP_BYTES: u64 = 1024 * 1024;

/// A log file that never grows beyond a cap: once a write would pass it, the file is emptied
/// and restarted. Crude on purpose (no rotation, no second file): the log of a windowless
/// process only has to help with the last problem.
///
/// Several processes can hold the same file (a second launch, `--once` next to a running
/// collector), so no position or size is cached: each write looks at the real length and goes to
/// the real end. (`O_APPEND` is not used: on Windows it would forbid emptying the file.)
pub struct CappedLog {
    file: File,
    cap: u64,
}

impl CappedLog {
    /// Opens (creating it) the log at `path`, appending. A file already above the cap is emptied.
    pub fn open(path: &Path, cap: u64) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        if file.metadata()?.len() > cap {
            file.set_len(0)?;
        }
        Ok(Self { file, cap })
    }
}

impl Write for CappedLog {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.file.metadata()?.len() + buf.len() as u64 > self.cap {
            self.file.set_len(0)?;
        }
        self.file.seek(SeekFrom::End(0))?;
        self.file.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}
