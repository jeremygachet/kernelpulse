//! Atomic batched write of the collector's buffer (`Store::write_batch`, W2): all or nothing,
//! one transaction, secrets masked as for `record_*`, passive WAL checkpoint, error classes.
//!
//! The tests that read the commit counter or inject a checkpoint failure need the `test-util`
//! feature (enabled by the other crates' dev-dependencies, so by `cargo test --workspace`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::history::buffer::{Batch, PendingRow};
use kernelpulse_core::history::store::Store;
use kernelpulse_core::history::store::persist::{
    CheckpointOutcome, ErrorClass, ProcessRow, WriteError,
};
use kernelpulse_core::model::{ProcEvent, ProcEventKind, SystemStats};
use kernelpulse_core::redact::{MAX_PERSISTED_CMDLINE, redact_for_storage};
use rusqlite::Connection;

fn db_path(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("history.sqlite3")
}

fn raw(path: &Path) -> Connection {
    let conn = Connection::open(path).unwrap();
    conn.busy_timeout(Duration::from_secs(5)).unwrap();
    conn
}

fn sys(ts: f64) -> SystemStats {
    SystemStats {
        ts,
        cpu_total: 12.5,
        mem_used: 2_000,
        mem_total: 8_000,
        swap_used: 10,
        load: [0.5, 0.4, 0.3],
        ..Default::default()
    }
}

fn prow(pid: u32) -> ProcessRow {
    ProcessRow {
        pid,
        name: format!("proc{pid}"),
        cpu: 3.5,
        mem: 4_096,
        read_bps: 10.0,
        write_bps: 20.0,
    }
}

fn event(ts: f64, cmd: &str) -> ProcEvent {
    ProcEvent {
        ts,
        pid: 42,
        name: "tool".into(),
        kind: ProcEventKind::Started,
        lifetime: 0.0,
        cmd: cmd.into(),
        parent: String::new(),
    }
}

fn anomaly(since: f64) -> Anomaly {
    Anomaly {
        pid: 7,
        name: "firefox".into(),
        kind: AnomalyKind::SustainedCpu,
        severity: Severity::Warning,
        message: "busy".into(),
        since,
    }
}

/// A batch of every kind of row: 2 system rows, 5 process rows, 1 event, 1 anomaly.
fn mixed_batch() -> Batch {
    Batch {
        rows: vec![
            PendingRow::System(sys(100.0)),
            PendingRow::Processes {
                ts: 100.0,
                rows: vec![prow(1), prow(2), prow(3)],
            },
            PendingRow::Event(event(101.0, "deploy --password hunter2 --port 80")),
            PendingRow::Anomaly(anomaly(102.0)),
            PendingRow::System(sys(130.0)),
            PendingRow::Processes {
                ts: 130.0,
                rows: vec![prow(1), prow(2)],
            },
        ],
    }
}

const MIXED_ROWS: usize = 9;

/// Every row of the four history tables, as text, in table then row order.
fn dump(path: &Path) -> Vec<String> {
    let c = raw(path);
    let mut out = Vec::new();
    for (table, cols) in [
        (
            "system_samples",
            "ts || '|' || cpu || '|' || mem_used || '|' || mem_total || '|' || swap_used || '|' || load1",
        ),
        (
            "process_samples",
            "ts || '|' || pid || '|' || name || '|' || cpu || '|' || mem || '|' || read_bps || '|' || write_bps",
        ),
        (
            "process_events",
            "ts || '|' || pid || '|' || name || '|' || kind || '|' || lifetime || '|' || cmd",
        ),
        (
            "anomalies",
            "ts || '|' || pid || '|' || name || '|' || kind || '|' || severity || '|' || message",
        ),
    ] {
        let mut stmt = c
            .prepare(&format!("SELECT {cols} FROM {table} ORDER BY rowid"))
            .unwrap();
        out.extend(
            stmt.query_map([], |r| r.get::<_, String>(0))
                .unwrap()
                .map(Result::unwrap),
        );
        out.push(format!("-- end of {table}"));
    }
    out
}

fn total_rows(path: &Path) -> i64 {
    let c = raw(path);
    [
        "system_samples",
        "process_samples",
        "process_events",
        "anomalies",
    ]
    .iter()
    .map(|t| {
        c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap()
    })
    .sum()
}

fn file_contains(path: &Path, needle: &str) -> bool {
    std::fs::read(path)
        .map(|b| b.windows(needle.len()).any(|w| w == needle.as_bytes()))
        .unwrap_or(false)
}

#[test]
fn batch_is_all_or_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let mut batch = mixed_batch();
    // A NaN in the middle of the batch is bound as NULL, which violates NOT NULL.
    batch.rows.insert(
        3,
        PendingRow::System(SystemStats {
            cpu_total: f32::NAN,
            ..sys(110.0)
        }),
    );
    let err = store
        .write_batch(&batch)
        .expect_err("the NaN row is invalid");
    assert_eq!(err.class(), ErrorClass::Permanent);
    assert_eq!(total_rows(&path), 0, "no row of the batch was written");
    // The store stays usable: the same batch without the bad row goes through.
    batch.rows.remove(3);
    store.write_batch(&batch).unwrap();
    assert_eq!(total_rows(&path), MIXED_ROWS as i64);
}

#[test]
fn batch_error_points_at_the_poisoned_entry() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&db_path(&dir)).unwrap();
    let mut batch = mixed_batch();
    batch.rows.insert(
        2,
        PendingRow::Processes {
            ts: 105.0,
            rows: vec![ProcessRow {
                cpu: f32::NAN,
                ..prow(9)
            }],
        },
    );
    let err = store.write_batch(&batch).unwrap_err();
    assert_eq!(err.class(), ErrorClass::Permanent);
    assert_eq!(err.entry_index(), Some(2));
}

#[test]
fn batch_matches_individual_writes() {
    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();
    let (path_a, path_b) = (db_path(&dir_a), db_path(&dir_b));

    let mut individual = Store::open(&path_a).unwrap();
    for row in &mixed_batch().rows {
        match row {
            PendingRow::System(s) => individual.record_system(s).unwrap(),
            PendingRow::Processes { ts, rows } => {
                individual.record_process_rows(*ts, rows).unwrap();
            }
            PendingRow::Event(e) => individual.record_events(std::slice::from_ref(e)).unwrap(),
            PendingRow::Anomaly(a) => individual
                .record_anomalies(std::slice::from_ref(a))
                .unwrap(),
        }
    }

    let mut batched = Store::open(&path_b).unwrap();
    batched.write_batch(&mixed_batch()).unwrap();

    let expected = dump(&path_a);
    assert!(expected.len() > 8, "the fixture writes rows");
    assert_eq!(dump(&path_b), expected);
}

#[cfg(feature = "test-util")]
#[test]
fn one_transaction_per_batch() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&db_path(&dir)).unwrap();
    let before = store.commit_count();
    store.write_batch(&mixed_batch()).unwrap();
    assert_eq!(store.commit_count() - before, 1);
}

#[cfg(feature = "test-util")]
#[test]
fn empty_batch_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let before = store.commit_count();
    let report = store.write_batch(&Batch::default()).unwrap();
    assert_eq!(report.rows_written, 0);
    assert_eq!(report.checkpoint, CheckpointOutcome::Skipped);
    assert_eq!(
        store.commit_count(),
        before,
        "no transaction for an empty batch"
    );
    // A batch whose process entries hold no row is empty as well.
    let hollow = Batch {
        rows: vec![PendingRow::Processes {
            ts: 1.0,
            rows: vec![],
        }],
    };
    let report = store.write_batch(&hollow).unwrap();
    assert_eq!(report.rows_written, 0);
    assert_eq!(store.commit_count(), before);
    assert_eq!(total_rows(&path), 0);
}

#[test]
fn checkpoint_runs_after_batch() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&db_path(&dir)).unwrap();
    let report = store.write_batch(&mixed_batch()).unwrap();
    match report.checkpoint {
        CheckpointOutcome::Completed {
            wal_frames,
            checkpointed_frames,
        } => {
            assert!(wal_frames > 0, "the batch went through the WAL");
            assert_eq!(
                checkpointed_frames, wal_frames,
                "nothing holds the WAL: it is folded back entirely"
            );
        }
        other => panic!("expected a completed checkpoint, got {other:?}"),
    }
}

#[test]
fn open_reader_does_not_block_batch() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    store.write_batch(&mixed_batch()).unwrap();
    let rows_before = total_rows(&path);

    // A reader (the interface) in the middle of a read transaction, pinning a WAL snapshot.
    let reader = Store::open_read_only(&path).unwrap();
    let probe = raw(&path);
    probe.execute_batch("BEGIN").unwrap();
    let seen: i64 = probe
        .query_row("SELECT COUNT(*) FROM system_samples", [], |r| r.get(0))
        .unwrap();
    assert_eq!(seen, 2);

    let started = Instant::now();
    let report = store.write_batch(&mixed_batch()).unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the write must not wait for the reader"
    );
    assert_eq!(report.rows_written, MIXED_ROWS);
    assert!(
        matches!(report.checkpoint, CheckpointOutcome::Completed { .. }),
        "a passive checkpoint is not an error when a reader holds the WAL: {:?}",
        report.checkpoint
    );
    // The reader keeps its snapshot, and sees the new rows once its transaction ends.
    let still: i64 = probe
        .query_row("SELECT COUNT(*) FROM system_samples", [], |r| r.get(0))
        .unwrap();
    assert_eq!(still, 2);
    probe.execute_batch("COMMIT").unwrap();
    assert_eq!(total_rows(&path), rows_before * 2);
    drop(reader);
}

#[test]
fn batch_redacts_secrets_like_record_events() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let batch = Batch {
        rows: vec![PendingRow::Event(event(
            1.0,
            "deploy --password hunter2 TOKEN=abc123 --port 80",
        ))],
    };
    store.write_batch(&batch).unwrap();
    let cmd: String = raw(&path)
        .query_row("SELECT cmd FROM process_events", [], |r| r.get(0))
        .unwrap();
    assert!(!cmd.contains("hunter2") && !cmd.contains("abc123"), "{cmd}");
    assert!(cmd.contains("--port"), "{cmd}");
    for suffix in ["", "-wal"] {
        let f = PathBuf::from(format!("{}{suffix}", path.display()));
        assert!(!file_contains(&f, "hunter2"), "{f:?}");
        assert!(!file_contains(&f, "abc123"), "{f:?}");
    }
}

#[test]
fn batch_caps_command_lines_at_4_kib() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let long = format!("tool {}", "é-argument ".repeat(1_000)); // ~12 KiB, multi-byte
    assert!(long.len() > 10 * 1024);
    let batch = Batch {
        rows: vec![PendingRow::Event(event(1.0, &long))],
    };
    store.write_batch(&batch).unwrap();
    let cmd: String = raw(&path)
        .query_row("SELECT cmd FROM process_events", [], |r| r.get(0))
        .unwrap();
    assert!(cmd.len() <= MAX_PERSISTED_CMDLINE, "{} bytes", cmd.len());
    assert!(cmd.ends_with("[truncated]"));
}

#[cfg(feature = "test-util")]
#[test]
fn checkpoint_failure_does_not_fail_the_batch() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    store.fail_next_checkpoint();
    let report = store
        .write_batch(&mixed_batch())
        .expect("a failed checkpoint is only reported");
    assert!(
        matches!(report.checkpoint, CheckpointOutcome::Failed(_)),
        "{:?}",
        report.checkpoint
    );
    assert_eq!(report.rows_written, MIXED_ROWS);
    assert_eq!(total_rows(&path), MIXED_ROWS as i64, "the batch is written");
    // The injection is one-shot.
    let report = store.write_batch(&mixed_batch()).unwrap();
    assert!(matches!(
        report.checkpoint,
        CheckpointOutcome::Completed { .. }
    ));
}

#[test]
fn constraint_violation_is_permanent_and_busy_is_transient() {
    use rusqlite::ffi;
    let err = |code: i32| rusqlite::Error::SqliteFailure(ffi::Error::new(code), None);
    // A constraint violation or an oversized row: the row is invalid, retrying never helps.
    for code in [
        ffi::SQLITE_CONSTRAINT,
        ffi::SQLITE_CONSTRAINT_NOTNULL,
        ffi::SQLITE_TOOBIG,
    ] {
        assert_eq!(ErrorClass::of(&err(code)), ErrorClass::Permanent, "{code}");
    }
    // Busy database, locked, full disk, I/O trouble: the write may succeed later.
    for code in [
        ffi::SQLITE_BUSY,
        ffi::SQLITE_LOCKED,
        ffi::SQLITE_FULL,
        ffi::SQLITE_IOERR,
        ffi::SQLITE_READONLY,
    ] {
        assert_eq!(ErrorClass::of(&err(code)), ErrorClass::Transient, "{code}");
    }
    assert_eq!(
        ErrorClass::of(&rusqlite::Error::QueryReturnedNoRows),
        ErrorClass::Transient
    );

    // End to end: a real failure carries its class.
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&db_path(&dir)).unwrap();
    let bad = Batch {
        rows: vec![PendingRow::System(SystemStats {
            cpu_total: f32::NAN,
            ..sys(1.0)
        })],
    };
    let e: WriteError = store.write_batch(&bad).unwrap_err();
    assert_eq!(e.class(), ErrorClass::Permanent);
    // The error converts into `anyhow::Error` like any other.
    let _: anyhow::Error = e.into();
}

#[test]
fn already_redacted_rows_are_stable() {
    // The buffer masks a command line on entry, the batch masks it again on writing: masking
    // twice must give what masking once gives.
    let long = format!("tool {}", "é-argument ".repeat(1_000));
    let cmds = [
        "deploy --password hunter2 TOKEN=abc123 --port 80",
        r#"curl -H "Authorization: Bearer abc123" https://x"#,
        r#"app --name "open quote sekr1tvalue"#,
        "mysql -pS3cretPw -e 'select 1'",
        &long,
    ];
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let mut expected = Vec::new();
    let mut rows = Vec::new();
    for (i, cmd) in cmds.iter().enumerate() {
        let once = redact_for_storage(cmd);
        assert_eq!(redact_for_storage(&once), once, "not idempotent: {cmd}");
        expected.push(once.clone());
        rows.push(PendingRow::Event(event(1.0 + i as f64, &once)));
    }
    store.write_batch(&Batch { rows }).unwrap();
    let c = raw(&path);
    let mut stmt = c
        .prepare("SELECT cmd FROM process_events ORDER BY rowid")
        .unwrap();
    let stored: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(stored, expected);
}

#[test]
fn write_report_counts_rows_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let batch = mixed_batch();
    let report = store.write_batch(&batch).unwrap();
    // One internal row per system sample, per process of a process set, per event, per anomaly.
    assert_eq!(report.rows_written, 2 + 5 + 1 + 1);
    assert_eq!(report.rows_written, batch.row_count());
    assert_eq!(report.rows_written as i64, total_rows(&path));
}
