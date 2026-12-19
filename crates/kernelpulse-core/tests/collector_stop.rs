//! Traces of the stops of the collector (E2): the reason of a requested stop, the "running" mark
//! of the history, its last record, and the start of a detached program.

use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};

use kernelpulse_core::history::store::Store;
use kernelpulse_core::model::SystemStats;
use kernelpulse_core::platform::detached::{spawn_detached, with_breakaway_fallback};
use kernelpulse_core::platform::shutdown::{StopReason, StopRecord};

/// A history in its own folder (an in-memory one needs a feature of the other crates).
fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("history.sqlite3")).unwrap();
    (dir, store)
}

fn system_row(ts: f64) -> SystemStats {
    SystemStats {
        ts,
        mem_total: 8 << 30,
        ..SystemStats::default()
    }
}

// ---------------------------------------------------------------------------------------------
// Reasons

#[test]
fn signals_tell_their_reason() {
    // SIGHUP, SIGINT, SIGTERM: the same numbers on every Unix.
    assert_eq!(StopReason::of_signal(1), StopReason::Closed);
    assert_eq!(StopReason::of_signal(2), StopReason::Interrupt);
    assert_eq!(StopReason::of_signal(15), StopReason::Request);
}

#[test]
fn console_events_tell_their_reason() {
    // CTRL_C, CTRL_BREAK, CTRL_CLOSE, CTRL_LOGOFF and CTRL_SHUTDOWN.
    for (event, reason) in [
        (0, Some(StopReason::Interrupt)),
        (1, Some(StopReason::Interrupt)),
        (2, Some(StopReason::Closed)),
        (3, None),
        (5, Some(StopReason::SessionEnd)),
        (6, Some(StopReason::SessionEnd)),
        (99, None),
    ] {
        assert_eq!(StopReason::of_console_event(event), reason, "event {event}");
    }
}

#[test]
fn the_first_stop_reason_is_kept() {
    let record = StopRecord::new();
    assert_eq!(record.get(), None);
    record.set(StopReason::SessionEnd);
    // The system repeats itself (several events for one end of session).
    record.set(StopReason::Interrupt);
    assert_eq!(record.get(), Some(StopReason::SessionEnd));
}

#[test]
fn every_reason_survives_the_record_and_has_its_own_words() {
    let all = [
        StopReason::Interrupt,
        StopReason::Closed,
        StopReason::SessionEnd,
        StopReason::Request,
    ];
    let mut words = std::collections::BTreeSet::new();
    for reason in all {
        let record = StopRecord::new();
        record.set(reason);
        assert_eq!(record.get(), Some(reason));
        assert!(words.insert(reason.to_string()), "{reason:?}");
    }
}

// ---------------------------------------------------------------------------------------------
// Marks of the history

#[test]
fn a_run_that_never_ended_is_seen_by_the_next_one() {
    let (_dir, store) = store();
    assert!(!store.begin_run(100.0).unwrap(), "the first run ever");
    assert!(store.begin_run(200.0).unwrap(), "the first one never ended");
    store.end_run().unwrap();
    assert!(!store.begin_run(300.0).unwrap(), "that one ended cleanly");
}

#[test]
fn last_record_is_the_newest_measure() {
    let (_dir, mut store) = store();
    assert_eq!(store.last_record_ts().unwrap(), None);
    store.record_system(&system_row(1_700_000_000.0)).unwrap();
    store.record_system(&system_row(1_700_000_060.0)).unwrap();
    assert_eq!(store.last_record_ts().unwrap(), Some(1_700_000_060.0));
}

#[test]
fn last_record_survives_the_purge_of_the_raw_measures() {
    let (dir, mut store) = store();
    let ts = 1_700_000_000.0;
    store.record_system(&system_row(ts)).unwrap();
    // Forty days later the raw row is gone, only a summary of it is left.
    let policy = kernelpulse_core::config::Settings::default().retention;
    for days in [1.0, 10.0, 40.0] {
        store.maintenance(ts + days * 86_400.0, &policy).unwrap();
    }
    let raw: i64 = rusqlite::Connection::open(dir.path().join("history.sqlite3"))
        .unwrap()
        .query_row("SELECT COUNT(*) FROM system_samples", [], |r| r.get(0))
        .unwrap();
    assert_eq!(raw, 0);
    let last = store.last_record_ts().unwrap().expect("a summary is left");
    assert!((ts - 3_600.0..=ts).contains(&last), "{last}");
}

/// The interface reads the last record while no collector runs: it must leave the folder of the
/// history as it found it, whatever the name of that folder.
#[test]
fn last_record_is_read_without_touching_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Jérémy 100% #1");
    std::fs::create_dir(&folder).unwrap();
    let db = folder.join("history.sqlite3");
    let files = || {
        let mut names: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        names.sort();
        names
    };
    assert!(Store::last_record_in(&db).is_err(), "no history yet");
    assert!(files().is_empty(), "none is created");

    let mut store = Store::open(&db).unwrap();
    store.record_system(&system_row(1_700_000_000.0)).unwrap();
    // A collector that was killed leaves its last writes in the journal: they count.
    assert_eq!(
        Store::last_record_in(&db).unwrap(),
        Some(1_700_000_000.0),
        "read through the journal"
    );
    drop(store);

    let before = files();
    assert_eq!(Store::last_record_in(&db).unwrap(), Some(1_700_000_000.0));
    assert_eq!(files(), before, "no file is left behind");
}

#[test]
fn a_time_is_written_in_utc_for_the_log() {
    let (_dir, store) = store();
    assert_eq!(
        store.utc_text(1_700_000_000.7).unwrap(),
        "2023-11-14T22:13:20Z"
    );
}

// ---------------------------------------------------------------------------------------------
// Detached start

/// A program of the system that does nothing and ends at once when run without argument.
fn harmless_program() -> PathBuf {
    if cfg!(windows) {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        Path::new(&root).join(r"System32\whoami.exe")
    } else {
        ["/usr/bin/true", "/bin/true"]
            .into_iter()
            .map(PathBuf::from)
            .find(|p| p.exists())
            .expect("a `true` program")
    }
}

#[test]
fn detached_program_starts() {
    let mut started = spawn_detached(&harmless_program()).expect("it starts");
    assert!(started.child.wait().unwrap().success());
}

#[test]
fn missing_program_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let error = spawn_detached(&dir.path().join("nothing-here.exe")).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[test]
fn a_bare_name_is_never_searched_in_the_path() {
    let name = harmless_program();
    let error = spawn_detached(Path::new(name.file_name().unwrap())).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
}

thread_local! {
    static SAID: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Keeps the warnings of each thread, so of each test.
struct Warnings;

impl log::Log for Warnings {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            SAID.with(|s| s.borrow_mut().push(record.args().to_string()));
        }
    }

    fn flush(&self) {}
}

fn warnings() -> Vec<String> {
    SAID.with(|s| s.borrow().clone())
}

#[test]
fn a_job_that_forbids_breaking_away_gets_a_second_try() {
    let denied = || io::Error::from(io::ErrorKind::PermissionDenied);
    log::set_logger(&Warnings).expect("the only logger of this test program");
    log::set_max_level(log::LevelFilter::Warn);

    let mut tried = Vec::new();
    let result = with_breakaway_fallback(|breakaway| {
        tried.push(breakaway);
        if breakaway { Err(denied()) } else { Ok(7) }
    });
    assert_eq!(result.unwrap(), (7, true), "it stays in the job");
    assert_eq!(tried, [true, false]);
    let said = warnings();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("may stop together"), "{said:?}");

    let mut tried = Vec::new();
    let free = with_breakaway_fallback(|breakaway| {
        tried.push(breakaway);
        Ok(7)
    });
    assert_eq!(free.unwrap(), (7, false));
    assert_eq!(tried, [true], "no second try after a success");

    let mut tried = Vec::new();
    let error = with_breakaway_fallback(|breakaway| {
        tried.push(breakaway);
        Err::<(), _>(io::Error::from(io::ErrorKind::NotFound))
    })
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert_eq!(tried, [true], "another error is final");

    with_breakaway_fallback(|_| Err::<(), _>(denied())).unwrap_err();
    assert_eq!(warnings().len(), 1, "nothing started, nothing more to say");
}
