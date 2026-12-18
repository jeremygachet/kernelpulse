//! Simple mode: the facts about the file of the selected program, read off the interface thread
//! (same mechanism as the identity lookups: one worker, answers polled each frame).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui;

use kernelpulse_core::identity::file_info::{FileInfo, read_file_info};
use kernelpulse_core::platform::shell;

/// A file is read again after this long (the signature and the history may have changed).
const FILE_TTL: Duration = Duration::from_secs(60);

/// Where the facts about a file come from, and what the card's buttons do with it: the system in
/// the real application, a scripted one in the tests. Reads may be slow: only the worker calls
/// [`FileInfoProvider::read`].
pub trait FileInfoProvider: Send + Sync {
    fn read(&self, exe: &Path) -> FileInfo;
    /// Opens the folder of `exe` in the file manager.
    fn open_location(&self, exe: &Path);
    /// Shows the properties window of the system for `exe`.
    fn show_properties(&self, exe: &Path);
    /// The system has such a window (Windows).
    fn has_properties(&self) -> bool;
}

/// The files of the machine; first sightings come from the history at `history`.
pub struct SystemFiles {
    history: PathBuf,
}

impl SystemFiles {
    pub fn new(history: PathBuf) -> Self {
        Self { history }
    }
}

impl FileInfoProvider for SystemFiles {
    fn read(&self, exe: &Path) -> FileInfo {
        read_file_info(exe, Some(&self.history))
    }

    fn open_location(&self, exe: &Path) {
        if !shell::open_location(exe) {
            log::warn!("cannot open the folder of {}", exe.display());
        }
    }

    fn show_properties(&self, exe: &Path) {
        if !shell::show_properties(exe) {
            log::warn!("cannot show the properties of {}", exe.display());
        }
    }

    fn has_properties(&self) -> bool {
        cfg!(windows)
    }
}

/// Reads nothing: the provider of an app that was not given another one (tests).
pub struct NoFiles;

impl FileInfoProvider for NoFiles {
    fn read(&self, exe: &Path) -> FileInfo {
        FileInfo {
            file_name: exe
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            ..FileInfo::default()
        }
    }

    fn open_location(&self, _exe: &Path) {}

    fn show_properties(&self, _exe: &Path) {}

    fn has_properties(&self) -> bool {
        false
    }
}

/// The files read so far.
pub struct FileCache {
    provider: Arc<dyn FileInfoProvider>,
    entries: HashMap<String, (Instant, FileInfo)>,
    in_flight: HashSet<String>,
    worker: Option<Worker>,
}

struct Worker {
    requests: Sender<String>,
    results: Receiver<(String, FileInfo)>,
}

impl FileCache {
    pub fn new(provider: Arc<dyn FileInfoProvider>) -> Self {
        Self {
            provider,
            entries: HashMap::new(),
            in_flight: HashSet::new(),
            worker: None,
        }
    }

    /// Replaces the provider; what was read with the previous one is forgotten.
    pub fn set_provider(&mut self, provider: Arc<dyn FileInfoProvider>) {
        self.provider = provider;
        self.entries.clear();
        self.in_flight.clear();
        self.worker = None;
    }

    pub fn provider(&self) -> &Arc<dyn FileInfoProvider> {
        &self.provider
    }

    fn poll(&mut self) {
        let Some(worker) = &self.worker else { return };
        while let Ok((key, info)) = worker.results.try_recv() {
            self.in_flight.remove(&key);
            self.entries.insert(key, (Instant::now(), info));
        }
    }

    fn request(&mut self, ctx: &egui::Context, exe: &str) {
        if self.in_flight.contains(exe) {
            return;
        }
        if self.worker.is_none() {
            self.worker = self.spawn_worker(ctx.clone());
        }
        let sent = self
            .worker
            .as_ref()
            .is_some_and(|w| w.requests.send(exe.to_string()).is_ok());
        if sent {
            self.in_flight.insert(exe.to_string());
        } else {
            // The worker is gone (its provider panicked): the next request starts a new one.
            self.worker = None;
        }
    }

    fn spawn_worker(&self, ctx: egui::Context) -> Option<Worker> {
        let (requests, requested) = channel::<String>();
        let (answer, results) = channel();
        let provider = self.provider.clone();
        let spawned = std::thread::Builder::new()
            .name("file-info".into())
            .spawn(move || {
                while let Ok(exe) = requested.recv() {
                    let info = provider.read(Path::new(&exe));
                    if answer.send((exe, info)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
        match spawned {
            Ok(_) => Some(Worker { requests, results }),
            Err(e) => {
                log::warn!("cannot start the file-info thread: {e}");
                None
            }
        }
    }

    /// The facts about the file at `exe`: the last answer (a stale one is shown while the
    /// worker reads again), `None` before the first. `inline` reads on the spot (tests only).
    pub fn info(&mut self, ctx: &egui::Context, inline: bool, exe: &str) -> Option<FileInfo> {
        self.poll();
        let fresh = self
            .entries
            .get(exe)
            .is_some_and(|(at, _)| at.elapsed() < FILE_TTL);
        if !fresh {
            if inline {
                let info = self.provider.read(Path::new(exe));
                self.entries.insert(exe.to_string(), (Instant::now(), info));
            } else {
                self.request(ctx, exe);
            }
        }
        self.entries.get(exe).map(|(_, info)| info.clone())
    }
}
