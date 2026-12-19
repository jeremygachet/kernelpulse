//! Simple mode: the facts about the file of the selected program, read off the interface thread
//! (same mechanism as the identity lookups: one worker, answers polled each frame).

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui;

use kernelpulse_core::access::{self, AccessSources, Source};
use kernelpulse_core::identity::file_info::{FileInfo, read_file_info};
use kernelpulse_core::platform::shell;

/// A file is read again after this long (the signature and the history may have changed).
const FILE_TTL: Duration = Duration::from_secs(60);
/// A read that lasts longer than this is given up: the card says the file cannot be read.
const READ_TIMEOUT: Duration = Duration::from_secs(5);
/// Threads that read files, the current one and the ones still stuck in a read that was given up.
const MAX_WORKERS: usize = 3;
/// The access sources are looked at again after this long.
const SOURCES_TTL: Duration = Duration::from_secs(600);
/// A reading of the access sources that ended without an answer is tried again after this long.
const SOURCES_RETRY: Duration = Duration::from_secs(5);

/// Where the facts about a file come from, and what the card's buttons do with it: the system in
/// the real application, a scripted one in the tests. Reads may be slow: only a worker thread
/// calls [`FileInfoProvider::read`] and [`FileInfoProvider::access_sources`].
pub trait FileInfoProvider: Send + Sync {
    fn read(&self, exe: &Path) -> FileInfo;
    /// What this machine offers for camera, microphone and location records.
    fn access_sources(&self) -> AccessSources;
    /// Opens the folder of `exe` in the file manager, off the interface thread. `None`: nothing
    /// was started (one is already under way). The receiver says whether it worked.
    fn open_location(&self, exe: &Path) -> Option<Receiver<bool>>;
    /// Shows the properties window of the system for `exe`; same contract.
    fn show_properties(&self, exe: &Path) -> Option<Receiver<bool>>;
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

    fn access_sources(&self) -> AccessSources {
        access::sources()
    }

    fn open_location(&self, exe: &Path) -> Option<Receiver<bool>> {
        shell::open_location(exe)
    }

    fn show_properties(&self, exe: &Path) -> Option<Receiver<bool>> {
        shell::show_properties(exe)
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

    fn access_sources(&self) -> AccessSources {
        AccessSources {
            connections: Source::Complete,
            camera: Source::Complete,
            microphone: Source::Complete,
            location: Source::Complete,
        }
    }

    fn open_location(&self, _exe: &Path) -> Option<Receiver<bool>> {
        None
    }

    fn show_properties(&self, _exe: &Path) -> Option<Receiver<bool>> {
        None
    }

    fn has_properties(&self) -> bool {
        false
    }
}

/// What is known about the file of a program.
#[derive(Debug, Clone, PartialEq)]
pub enum FileState {
    /// Being read.
    Loading,
    Ready(FileInfo),
    /// The read failed, or took too long.
    Unreadable,
}

/// The files read so far.
pub struct FileCache {
    provider: Arc<dyn FileInfoProvider>,
    /// `None`: the read failed or was given up.
    entries: HashMap<String, (Instant, Option<FileInfo>)>,
    /// Files asked of the worker: `None` while they wait their turn, the start of the read once
    /// the worker has taken them. Only a started read is timed.
    in_flight: HashMap<String, Option<Instant>>,
    worker: Option<Worker>,
    /// Worker threads still running, the ones that were given up included.
    alive: Arc<AtomicUsize>,
    timeout: Duration,
    sources: SourcesCache,
    /// Pause before a failed reading of the access sources is tried again.
    sources_retry: Duration,
    /// The launch of Open location or System properties under way, and the program it is for.
    launch: Option<(String, Receiver<bool>)>,
    /// The last launch failed, and the program it was for.
    launch_failed: Option<String>,
}

struct Worker {
    requests: Sender<String>,
    results: Receiver<Answer>,
}

/// What the worker says: it has taken a file, or it is done with it (`None`: the read failed).
enum Answer {
    Started(String),
    Done(String, Option<FileInfo>),
}

/// Counts a worker thread as alive until it ends, however it ends.
struct Alive(Arc<AtomicUsize>);

impl Drop for Alive {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl FileCache {
    pub fn new(provider: Arc<dyn FileInfoProvider>) -> Self {
        Self::with_timeout(provider, READ_TIMEOUT)
    }

    /// Like [`FileCache::new`], giving up a read after `timeout`.
    pub fn with_timeout(provider: Arc<dyn FileInfoProvider>, timeout: Duration) -> Self {
        Self {
            provider,
            entries: HashMap::new(),
            in_flight: HashMap::new(),
            worker: None,
            alive: Arc::new(AtomicUsize::new(0)),
            timeout,
            sources: SourcesCache::default(),
            sources_retry: SOURCES_RETRY,
            launch: None,
            launch_failed: None,
        }
    }

    /// Opens the folder of `exe` (or, with `properties`, its properties window) off the
    /// interface thread. A click while a launch is under way starts nothing more.
    pub fn launch(&mut self, exe: &str, properties: bool) {
        let path = Path::new(exe);
        let started = if properties {
            self.provider.show_properties(path)
        } else {
            self.provider.open_location(path)
        };
        if let Some(result) = started {
            self.launch_failed = None;
            self.launch = Some((exe.to_string(), result));
        }
    }

    /// The last launch for `exe` failed. Polls the one under way.
    pub fn launch_failed(&mut self, ctx: &egui::Context, exe: &str) -> bool {
        if let Some((for_exe, result)) = &self.launch {
            match result.try_recv() {
                Ok(true) => self.launch = None,
                Ok(false) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.launch_failed = Some(for_exe.clone());
                    self.launch = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(250));
                }
            }
        }
        self.launch_failed.as_deref() == Some(exe)
    }

    /// Replaces the provider; what was read with the previous one is forgotten.
    pub fn set_provider(&mut self, provider: Arc<dyn FileInfoProvider>) {
        self.provider = provider;
        self.entries.clear();
        self.in_flight.clear();
        self.worker = None;
        self.sources = SourcesCache::default();
    }

    /// Waits `delay` before a failed reading of the access sources is tried again (tests only: it
    /// keeps them short).
    pub fn set_sources_retry(&mut self, delay: Duration) {
        self.sources_retry = delay;
    }

    pub fn provider(&self) -> &Arc<dyn FileInfoProvider> {
        &self.provider
    }

    fn poll(&mut self) {
        let Some(worker) = &self.worker else { return };
        while let Ok(answer) = worker.results.try_recv() {
            match answer {
                Answer::Started(key) => {
                    if let Some(since) = self.in_flight.get_mut(&key) {
                        *since = Some(Instant::now());
                    }
                }
                Answer::Done(key, info) => {
                    self.in_flight.remove(&key);
                    self.entries.insert(key, (Instant::now(), info));
                }
            }
        }
    }

    fn request(&mut self, ctx: &egui::Context, exe: &str) {
        if self.in_flight.contains_key(exe) {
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
            self.in_flight.insert(exe.to_string(), None);
        } else {
            // No worker could be had (too many are stuck, or the thread is gone): the file is
            // reported unreadable until the next try.
            self.worker = None;
            self.entries.insert(exe.to_string(), (Instant::now(), None));
        }
    }

    fn spawn_worker(&self, ctx: egui::Context) -> Option<Worker> {
        if self.alive.load(Ordering::SeqCst) >= MAX_WORKERS {
            return None;
        }
        let (requests, requested) = channel::<String>();
        let (answer, results) = channel::<Answer>();
        let provider = self.provider.clone();
        let alive = Alive(self.alive.clone());
        self.alive.fetch_add(1, Ordering::SeqCst);
        let spawned = std::thread::Builder::new()
            .name("file-info".into())
            .spawn(move || {
                let _alive = alive;
                while let Ok(exe) = requested.recv() {
                    if answer.send(Answer::Started(exe.clone())).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                    // A provider that panics only loses this file, not the thread's answers.
                    let info = catch_unwind(AssertUnwindSafe(|| provider.read(Path::new(&exe))));
                    if answer.send(Answer::Done(exe, info.ok())).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
        match spawned {
            Ok(_) => Some(Worker { requests, results }),
            Err(e) => {
                // `alive` was moved into the closure that did not run: dropped with it.
                log::warn!("cannot start the file-info thread: {e}");
                None
            }
        }
    }

    /// The facts about the file at `exe`: the last answer (a stale one is shown while the worker
    /// reads again). A read that takes too long is given up: the file is `Unreadable` and a new
    /// worker takes over. `inline` reads on the spot (tests only).
    pub fn info(&mut self, ctx: &egui::Context, inline: bool, exe: &str) -> FileState {
        self.poll();
        let hung = self
            .in_flight
            .iter()
            .find(|(_, since)| since.is_some_and(|s| s.elapsed() > self.timeout))
            .map(|(key, _)| key.clone());
        if let Some(hung) = hung {
            // The worker stays with its stuck read until it ends: it is left behind. The files
            // that were waiting behind it are sent again to a new worker.
            let waiting: Vec<String> = self
                .in_flight
                .keys()
                .filter(|key| **key != hung)
                .cloned()
                .collect();
            self.in_flight.clear();
            self.worker = None;
            self.entries.insert(hung, (Instant::now(), None));
            for key in waiting {
                self.request(ctx, &key);
            }
        }
        let retry = self.timeout * 2;
        let fresh = self
            .entries
            .get(exe)
            .is_some_and(|(at, info)| at.elapsed() < if info.is_some() { FILE_TTL } else { retry });
        if !fresh {
            if inline {
                let info = self.provider.read(Path::new(exe));
                self.entries
                    .insert(exe.to_string(), (Instant::now(), Some(info)));
            } else {
                self.request(ctx, exe);
            }
        }
        match self.entries.get(exe) {
            Some((_, Some(info))) => FileState::Ready(info.clone()),
            Some((_, None)) => FileState::Unreadable,
            None => FileState::Loading,
        }
    }

    /// What the machine offers for the access records: read once on a worker thread, looked at
    /// again rarely. `None` until the first answer.
    pub fn access_sources(&mut self, ctx: &egui::Context, inline: bool) -> Option<AccessSources> {
        let provider = self.provider.clone();
        self.sources.get(ctx, inline, &provider, self.sources_retry)
    }
}

/// The access sources of the machine, read off the interface thread.
#[derive(Default)]
struct SourcesCache {
    value: Option<(Instant, AccessSources)>,
    pending: Option<Receiver<AccessSources>>,
    /// When the last reading failed: it is not tried again at once, every frame.
    failed_at: Option<Instant>,
}

impl SourcesCache {
    fn get(
        &mut self,
        ctx: &egui::Context,
        inline: bool,
        provider: &Arc<dyn FileInfoProvider>,
        retry: Duration,
    ) -> Option<AccessSources> {
        if let Some(pending) = &self.pending {
            match pending.try_recv() {
                Ok(sources) => {
                    self.value = Some((Instant::now(), sources));
                    self.pending = None;
                    self.failed_at = None;
                }
                // The thread ended without an answer: ask again, but not at once.
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.failed_at = Some(Instant::now());
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        let stale = self.value.is_none_or(|(at, _)| at.elapsed() >= SOURCES_TTL);
        let waiting = self.failed_at.is_some_and(|at| at.elapsed() < retry);
        if stale && self.pending.is_none() && !waiting {
            if inline {
                self.value = Some((Instant::now(), provider.access_sources()));
            } else {
                let (answer, pending) = channel();
                let provider = provider.clone();
                let ctx = ctx.clone();
                let spawned = std::thread::Builder::new()
                    .name("access-sources".into())
                    .spawn(move || {
                        let _ = answer.send(provider.access_sources());
                        ctx.request_repaint();
                    });
                match spawned {
                    Ok(_) => self.pending = Some(pending),
                    Err(_) => self.failed_at = Some(Instant::now()),
                }
            }
        }
        self.value.map(|(_, sources)| sources)
    }
}
