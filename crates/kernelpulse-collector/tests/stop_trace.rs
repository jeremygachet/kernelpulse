//! Traces of the stops in the collector's log (E2): a requested stop says why, a panic is
//! written without process data, and a run that was killed is reported by the next one.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, Once, PoisonError};
use std::thread::ThreadId;

use kernelpulse_collector::DATA_DIR_ENV;
use kernelpulse_collector::cli::{OPTIONS, Parsed, parse};
use kernelpulse_collector::panic_log::{install_panic_hook, panic_text, short_file};
use kernelpulse_collector::run::{Collector, RunContext, SnapshotSource, run_with};
use kernelpulse_core::config::Settings;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::model::{Snapshot, SystemStats};

/// Keeps the log lines with the thread that wrote them: the tests run in parallel.
struct Capture;

static LINES: Mutex<Vec<(ThreadId, String)>> = Mutex::new(Vec::new());
static INIT: Once = Once::new();

impl log::Log for Capture {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        LINES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((std::thread::current().id(), record.args().to_string()));
    }

    fn flush(&self) {}
}

fn capture() {
    INIT.call_once(|| {
        log::set_logger(&Capture).expect("the only logger of this test program");
        log::set_max_level(log::LevelFilter::Info);
    });
}

fn lines_of(thread: ThreadId) -> Vec<String> {
    LINES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter(|(t, _)| *t == thread)
        .map(|(_, line)| line.clone())
        .collect()
}

/// The lines of the current thread that contain `needle`.
fn own_lines(needle: &str) -> Vec<String> {
    let mut lines = lines_of(std::thread::current().id());
    lines.retain(|l| l.contains(needle));
    lines
}

/// A quiet machine without any process, sampled every 5 s.
struct Quiet {
    ts: f64,
}

impl SnapshotSource for Quiet {
    fn sample(&mut self) -> Snapshot {
        self.ts += 5.0;
        Snapshot {
            system: SystemStats {
                ts: self.ts,
                mem_total: 8 << 30,
                ..SystemStats::default()
            },
            ..Snapshot::default()
        }
    }
}

fn collector(db: &Path, ts: f64) -> Collector {
    Collector::new(
        RunContext::new(Settings::default(), Vec::new()),
        db.to_path_buf(),
        Quiet { ts },
    )
}

const UNCLEAN: &str = "did not stop cleanly";

#[test]
fn a_killed_collector_is_reported_by_the_next_one() {
    capture();
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");

    // The first run writes one record, then is killed: it never reaches `finish`.
    let mut first = collector(&db, 1_700_000_000.0);
    first.track_run();
    drop(first);
    Store::open(&db)
        .unwrap()
        .record_system(&SystemStats {
            ts: 1_700_000_000.0,
            ..SystemStats::default()
        })
        .unwrap();
    assert!(
        own_lines(UNCLEAN).is_empty(),
        "nothing to say the first time"
    );

    let mut second = collector(&db, 1_700_010_000.0);
    second.track_run();
    let said = own_lines(UNCLEAN);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("last record") && said[0].contains("2023-11-14T22:13:20Z"),
        "the last record, not the time of the stop: {said:?}"
    );

    // That one ends properly: the third has nothing to report.
    second.cycle();
    second.finish();
    collector(&db, 1_700_020_000.0).track_run();
    assert_eq!(own_lines(UNCLEAN).len(), 1);
}

/// `--once` can run next to the real collector: it neither sets nor clears the mark.
#[test]
fn a_run_that_is_not_tracked_leaves_the_mark_alone() {
    capture();
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    collector(&db, 1_700_000_000.0).track_run();

    let mut once = collector(&db, 1_700_000_100.0);
    once.cycle();
    once.finish();
    assert!(own_lines(UNCLEAN).is_empty());

    collector(&db, 1_700_000_200.0).track_run();
    assert_eq!(own_lines(UNCLEAN).len(), 1, "the mark is still there");
}

#[test]
fn a_database_that_opens_later_is_marked_then() {
    capture();
    let dir = tempfile::tempdir().unwrap();
    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, b"not a directory").unwrap();
    let db = blocker.join("history.sqlite3");

    let mut late = collector(&db, 1_700_000_000.0);
    late.track_run();
    late.cycle();
    std::fs::remove_file(&blocker).unwrap();
    // The opening is tried again after a minute.
    for _ in 0..14 {
        late.cycle();
    }
    assert!(db.exists(), "the database opened at last");
    drop(late);

    collector(&db, 1_700_001_000.0).track_run();
    assert_eq!(own_lines(UNCLEAN).len(), 1);
}

#[test]
fn a_requested_stop_is_logged_and_clears_the_mark() {
    capture();
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    let ctx = RunContext::new(Settings::default(), Vec::new());
    ctx.shutdown.store(true, Ordering::Release);
    run_with(
        ctx,
        db.clone(),
        Quiet {
            ts: 1_700_000_000.0,
        },
    )
    .unwrap();
    let said = own_lines("stopping: ");
    assert_eq!(said, ["stopping: stop requested"]);

    collector(&db, 1_700_000_100.0).track_run();
    assert!(own_lines(UNCLEAN).is_empty(), "it stopped cleanly");
}

/// The options that do one thing and exit never become a run, which alone opens the history and
/// leaves the mark.
#[test]
fn only_a_real_run_can_leave_the_mark() {
    for opt in OPTIONS {
        let line = match opt.flag {
            "--purge-data" => vec!["--uninstall".to_string(), opt.flag.to_string()],
            flag => vec![flag.to_string()],
        };
        let runs = matches!(parse(&line), Ok(Parsed::Run(_)));
        assert_eq!(
            runs,
            ["--foreground", "--once"].contains(&opt.flag),
            "{}",
            opt.flag
        );
    }

    // The program itself, for the ones that touch neither the automatic start nor the files.
    let dir = tempfile::tempdir().unwrap();
    for flag in ["--version", "--help", "--delete-api-keys"] {
        Command::new(env!("CARGO_BIN_EXE_kernelpulse-collector"))
            .arg(flag)
            .env(DATA_DIR_ENV, dir.path())
            .output()
            .unwrap();
        let left = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(left, 0, "{flag} leaves neither a log nor a history");
    }
}

// ---------------------------------------------------------------------------------------------
// Panics

/// What the log would say of a panic raised by `f`.
fn text_of(f: impl FnOnce()) -> String {
    let payload = catch_unwind(AssertUnwindSafe(f)).expect_err("it panics");
    panic_text(payload.as_ref())
}

#[test]
fn a_panic_text_never_quotes_data() {
    assert_eq!(
        text_of(|| panic!("plain message")),
        "plain message",
        "a literal is kept whole"
    );

    let name = String::from("é secret-process");
    let cut = text_of(|| {
        let _ = std::hint::black_box(&name[..1]);
    });
    assert!(!cut.contains("secret"), "{cut}");
    assert!(cut.contains("byte index 1"), "the cause is kept: {cut}");

    let failed: Result<(), String> = Err("secret-process".into());
    let unwrapped = text_of(|| failed.clone().unwrap());
    assert!(!unwrapped.contains("secret"), "{unwrapped}");
    assert!(unwrapped.contains("Result::unwrap()"), "{unwrapped}");
    let expected = text_of(|| failed.clone().expect("the settings lock"));
    assert!(!expected.contains("secret"), "{expected}");
    assert!(expected.contains("the settings lock"), "{expected}");

    let lines = text_of(|| panic!("{}", format!("first\nsecond {}", 3)));
    assert!(
        !lines.contains('\n') && !lines.contains("second"),
        "{lines}"
    );

    let odd = catch_unwind(|| std::panic::panic_any(42_u8)).expect_err("it panics");
    assert!(!panic_text(odd.as_ref()).is_empty(), "not a text at all");
}

/// A dependency is compiled from an absolute path of the build machine, user name included.
#[test]
fn a_panic_place_never_names_the_user() {
    for (file, short) in [
        (
            r"C:\Users\Jane Doe\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\rusqlite-0.37.0\src\row.rs",
            "rusqlite-0.37.0/src/row.rs",
        ),
        (
            "/home/jane/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/rusqlite-0.37.0/src/row.rs",
            "rusqlite-0.37.0/src/row.rs",
        ),
        // Rust mixes both on Windows.
        (
            r"C:\Users\jane\.cargo\registry/src/index-1/log-0.4.0\src/lib.rs",
            "log-0.4.0/src/lib.rs",
        ),
        (
            "/home/jane/.cargo/git/checkouts/tool-12ab/34cd/src/lib.rs",
            "src/lib.rs",
        ),
        (r"C:\Users\jane\tool\main.rs", "tool/main.rs"),
        // The files of this workspace are relative: kept as they are.
        (
            r"crates\kernelpulse-core\src\sampler.rs",
            r"crates\kernelpulse-core\src\sampler.rs",
        ),
        (
            "crates/kernelpulse-core/src/sampler.rs",
            "crates/kernelpulse-core/src/sampler.rs",
        ),
    ] {
        assert_eq!(short_file(file), short, "{file}");
    }
}

#[test]
fn the_hook_logs_the_message_and_the_place() {
    capture();
    let previous = std::panic::take_hook();
    install_panic_hook();
    let worker = std::thread::Builder::new()
        .name("worker".into())
        .spawn(|| panic!("boom"))
        .unwrap();
    let id = worker.thread().id();
    assert!(worker.join().is_err());
    std::panic::set_hook(previous);

    let said = lines_of(id);
    assert_eq!(said.len(), 1, "{said:?}");
    for part in ["boom", "worker", "stop_trace.rs:"] {
        assert!(said[0].contains(part), "{part}: {said:?}");
    }
}
