//! The worker path of the file cache of the simple mode: answers off the interface thread, a read
//! that hangs or panics, and the bound on abandoned workers. No window is opened.

use std::path::Path;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;
use kernelpulse::ui::simple::file_details::{FileCache, FileInfoProvider, FileState};
use kernelpulse_core::access::{AccessSources, Source};
use kernelpulse_core::identity::file_info::FileInfo;

/// Reads according to the name of the file: `hang*` sleeps, `panic*` panics.
struct Scripted {
    hang: Duration,
    reads: Mutex<Vec<String>>,
}

impl Scripted {
    fn new(hang: Duration) -> Arc<Self> {
        Arc::new(Self {
            hang,
            reads: Mutex::default(),
        })
    }
}

impl FileInfoProvider for Scripted {
    fn read(&self, exe: &Path) -> FileInfo {
        let name = exe.file_name().unwrap().to_string_lossy().into_owned();
        self.reads.lock().unwrap().push(name.clone());
        if name.starts_with("hang") {
            std::thread::sleep(self.hang);
        }
        if name.starts_with("panic") {
            panic!("scripted failure");
        }
        FileInfo {
            file_name: name,
            size: Some(1),
            ..FileInfo::default()
        }
    }

    fn access_sources(&self) -> AccessSources {
        let s = Source::Complete;
        AccessSources {
            connections: s,
            camera: s,
            microphone: s,
            location: s,
        }
    }

    fn open_location(&self, _: &Path) -> Option<Receiver<bool>> {
        None
    }

    fn show_properties(&self, _: &Path) -> Option<Receiver<bool>> {
        None
    }

    fn has_properties(&self) -> bool {
        false
    }
}

fn wait_for(
    cache: &mut FileCache,
    ctx: &egui::Context,
    exe: &str,
    done: impl Fn(&FileState) -> bool,
) -> FileState {
    let start = Instant::now();
    loop {
        let state = cache.info(ctx, false, exe);
        if done(&state) || start.elapsed() > Duration::from_secs(10) {
            return state;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_read_lands_from_the_worker() {
    let ctx = egui::Context::default();
    let mut cache = FileCache::new(Scripted::new(Duration::ZERO));
    assert_eq!(cache.info(&ctx, false, "/x/ok"), FileState::Loading);
    let state = wait_for(&mut cache, &ctx, "/x/ok", |s| *s != FileState::Loading);
    assert!(
        matches!(state, FileState::Ready(ref i) if i.file_name == "ok"),
        "{state:?}"
    );
}

#[test]
fn a_hung_read_is_given_up_and_the_next_file_still_reads() {
    let ctx = egui::Context::default();
    let provider = Scripted::new(Duration::from_secs(6));
    let mut cache = FileCache::with_timeout(provider, Duration::from_millis(1000));
    cache.info(&ctx, false, "/x/hang1");
    let state = wait_for(&mut cache, &ctx, "/x/hang1", |s| {
        *s == FileState::Unreadable
    });
    assert_eq!(state, FileState::Unreadable);
    // A new worker takes over although the first one is still stuck.
    cache.info(&ctx, false, "/x/ok");
    let state = wait_for(&mut cache, &ctx, "/x/ok", |s| {
        matches!(s, FileState::Ready(_))
    });
    assert!(matches!(state, FileState::Ready(_)), "{state:?}");
}

#[test]
fn a_panicking_read_is_unreadable_and_the_cache_goes_on() {
    let ctx = egui::Context::default();
    let mut cache = FileCache::new(Scripted::new(Duration::ZERO));
    cache.info(&ctx, false, "/x/panic1");
    let state = wait_for(&mut cache, &ctx, "/x/panic1", |s| *s != FileState::Loading);
    assert_eq!(state, FileState::Unreadable);
    cache.info(&ctx, false, "/x/ok");
    let state = wait_for(&mut cache, &ctx, "/x/ok", |s| {
        matches!(s, FileState::Ready(_))
    });
    assert!(matches!(state, FileState::Ready(_)), "{state:?}");
}

#[test]
fn abandoned_workers_are_bounded() {
    let ctx = egui::Context::default();
    let provider = Scripted::new(Duration::from_secs(6));
    let mut cache = FileCache::with_timeout(provider.clone(), Duration::from_millis(400));
    for i in 0..5 {
        let exe = format!("/x/hang{i}");
        cache.info(&ctx, false, &exe);
        wait_for(&mut cache, &ctx, &exe, |s| *s == FileState::Unreadable);
    }
    // Three threads at most were ever started for the five hung reads.
    let started = provider.reads.lock().unwrap().len();
    assert!(started <= 3, "{started} reads were started");
}

#[test]
fn a_file_waiting_behind_a_hung_one_is_not_blamed_for_it() {
    let ctx = egui::Context::default();
    let provider = Scripted::new(Duration::from_secs(6));
    // Generous: the machine may be loaded by other builds.
    let mut cache = FileCache::with_timeout(provider.clone(), Duration::from_millis(1500));
    cache.info(&ctx, false, "/x/hang1");
    // The worker has taken the hung file.
    let start = Instant::now();
    while !provider.reads.lock().unwrap().iter().any(|r| r == "hang1") {
        assert!(start.elapsed() < Duration::from_secs(10), "never started");
        std::thread::sleep(Duration::from_millis(5));
    }
    // The second file is selected while the first still hangs.
    assert_eq!(cache.info(&ctx, false, "/x/ok"), FileState::Loading);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        cache.info(&ctx, false, "/x/ok"),
        FileState::Loading,
        "waiting is not unreadable"
    );
    // Once the hung file is given up the waiting one is read by a new worker.
    let state = wait_for(&mut cache, &ctx, "/x/ok", |s| *s != FileState::Loading);
    assert!(matches!(state, FileState::Ready(_)), "{state:?}");
    assert_eq!(cache.info(&ctx, false, "/x/hang1"), FileState::Unreadable);
}

#[test]
fn a_given_up_file_is_tried_again_well_before_a_minute() {
    let ctx = egui::Context::default();
    let provider = Scripted::new(Duration::ZERO);
    let mut cache = FileCache::with_timeout(provider.clone(), Duration::from_millis(300));
    cache.info(&ctx, false, "/x/panic1");
    wait_for(&mut cache, &ctx, "/x/panic1", |s| {
        *s == FileState::Unreadable
    });
    let start = Instant::now();
    while provider
        .reads
        .lock()
        .unwrap()
        .iter()
        .filter(|r| *r == "panic1")
        .count()
        < 2
    {
        cache.info(&ctx, false, "/x/panic1");
        assert!(start.elapsed() < Duration::from_secs(20), "never retried");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The machine's access sources: counts the readings, and panics (or not).
struct Sources {
    reads: std::sync::atomic::AtomicUsize,
    panics: bool,
}

impl FileInfoProvider for Sources {
    fn read(&self, _: &Path) -> FileInfo {
        FileInfo::default()
    }

    fn access_sources(&self) -> AccessSources {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if self.panics {
            panic!("scripted failure");
        }
        let s = Source::Complete;
        AccessSources {
            connections: s,
            camera: s,
            microphone: s,
            location: s,
        }
    }

    fn open_location(&self, _: &Path) -> Option<Receiver<bool>> {
        None
    }

    fn show_properties(&self, _: &Path) -> Option<Receiver<bool>> {
        None
    }

    fn has_properties(&self) -> bool {
        false
    }
}

/// Asks for the sources on every frame for `span`; the number of readings the provider did.
fn frames_asking_sources(cache: &mut FileCache, provider: &Sources, span: Duration) -> usize {
    let ctx = egui::Context::default();
    let start = Instant::now();
    while start.elapsed() < span {
        cache.access_sources(&ctx, false);
        std::thread::sleep(Duration::from_millis(5));
    }
    provider.reads.load(std::sync::atomic::Ordering::SeqCst)
}

#[test]
fn a_failing_sources_reading_is_not_retried_on_every_frame() {
    let provider = Arc::new(Sources {
        reads: Default::default(),
        panics: true,
    });
    let mut cache = FileCache::new(provider.clone());
    let reads = frames_asking_sources(&mut cache, &provider, Duration::from_millis(500));
    assert_eq!(reads, 1, "one reading, then a pause before the next");
}

#[test]
fn a_failing_sources_reading_is_tried_again_after_the_pause() {
    let provider = Arc::new(Sources {
        reads: Default::default(),
        panics: true,
    });
    let mut cache = FileCache::new(provider.clone());
    cache.set_sources_retry(Duration::from_millis(100));
    let reads = frames_asking_sources(&mut cache, &provider, Duration::from_millis(600));
    assert!(
        (2..=7).contains(&reads),
        "{reads} readings in 600 ms with a pause of 100 ms"
    );
}
