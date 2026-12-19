//! Schema v4: `process_events.parent` (the name of the parent program at the start and at the
//! stop of a process). The migration is one `ALTER TABLE ... ADD COLUMN` inside the existing
//! transaction: no row is copied, the old rows get an empty parent.
//!
//! The "v3 database" of these tests is a real one: the file is created by the current code, then
//! brought back to the v3 layout (the column dropped, `user_version` 3) and filled with rows.

use std::path::{Path, PathBuf};
use std::time::Duration;

use kernelpulse_core::history::buffer::{Batch, PendingRow};
use kernelpulse_core::history::schema::{self, SCHEMA_VERSION};
use kernelpulse_core::history::store::Store;
use kernelpulse_core::model::{ProcEvent, ProcEventKind};
use rusqlite::Connection;

fn db_path(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("history.sqlite3")
}

fn raw(path: &Path) -> Connection {
    let conn = Connection::open(path).unwrap();
    conn.busy_timeout(Duration::from_secs(5)).unwrap();
    conn
}

fn user_version(conn: &Connection) -> i64 {
    conn.pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

fn has_parent_column(conn: &Connection) -> bool {
    conn.query_row(
        "SELECT COUNT(*) FROM pragma_table_info('process_events') WHERE name = 'parent'",
        [],
        |r| r.get::<_, i64>(0),
    )
    .unwrap()
        == 1
}

fn count(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

/// A populated v3 database: events, anomalies, raw and rolled-up process measures.
fn v3_database(path: &Path) {
    drop(Store::open(path).unwrap());
    let c = raw(path);
    c.execute_batch("ALTER TABLE process_events DROP COLUMN parent;")
        .unwrap();
    for i in 0..3 {
        c.execute(
            "INSERT INTO process_events (ts, pid, name, kind, lifetime, cmd) VALUES (?1, ?2, 'svc.exe', ?3, ?4, 'svc --run')",
            rusqlite::params![
                1_700_000_000.0 + f64::from(i),
                100 + i,
                if i % 2 == 0 { "start" } else { "exit" },
                f64::from(i) * 10.0
            ],
        )
        .unwrap();
    }
    c.execute_batch(
        "INSERT INTO anomalies (ts, pid, name, kind, severity, message) VALUES (1700000001.0, 100, 'svc.exe', 'k', 's', 'm');
         INSERT INTO anomalies (ts, pid, name, kind, severity, message) VALUES (1700000002.0, 100, 'svc.exe', 'k', 's', 'm2');
         INSERT INTO process_samples (ts, pid, name, cpu, mem, read_bps, write_bps) VALUES (1700000000.0, 100, 'svc.exe', 1.0, 2048, 0.0, 0.0);
         INSERT INTO process_minute (ts, name, n, avg_cpu, max_cpu, avg_mem, max_mem, avg_read_bps, max_read_bps, avg_write_bps, max_write_bps, instances)
             VALUES (1699999980, 'svc.exe', 12, 1.0, 2.0, 2048.0, 4096, 0.0, 0.0, 0.0, 0.0, 1);
         PRAGMA user_version = 3;",
    )
    .unwrap();
    assert!(!has_parent_column(&c), "the fixture is a v3 database");
    assert_eq!(user_version(&c), 3);
}

fn event(ts: f64, parent: &str) -> ProcEvent {
    ProcEvent {
        ts,
        pid: 42,
        name: "tool.exe".into(),
        kind: ProcEventKind::Started,
        lifetime: 0.0,
        cmd: "tool".into(),
        parent: parent.into(),
    }
}

#[test]
fn the_current_schema_version_is_4() {
    assert_eq!(SCHEMA_VERSION, 4);
}

#[test]
fn a_new_database_has_the_parent_column() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    drop(Store::open(&path).unwrap());
    let c = raw(&path);
    assert_eq!(user_version(&c), 4);
    assert!(has_parent_column(&c));
}

#[test]
fn a_v3_database_gains_the_column_and_keeps_every_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    v3_database(&path);

    let store = Store::open(&path).unwrap();
    let c = raw(&path);
    assert_eq!(user_version(&c), 4);
    assert!(has_parent_column(&c));
    assert_eq!(count(&c, "process_events"), 3);
    assert_eq!(count(&c, "anomalies"), 2);
    assert_eq!(count(&c, "process_samples"), 1);
    assert_eq!(count(&c, "process_minute"), 1);
    let old_parents: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM process_events WHERE parent = ''",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(old_parents, 3, "old rows get an empty parent");

    let events = store.events_for("svc.exe", 0.0, 10).unwrap();
    assert_eq!(events.len(), 3);
    assert!(events.iter().all(|e| e.parent.is_empty()));
    assert!(events.iter().any(|e| (e.lifetime - 20.0).abs() < 1e-9));
}

#[test]
fn an_event_written_after_the_migration_keeps_its_parent() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    v3_database(&path);
    let mut store = Store::open(&path).unwrap();
    store
        .record_events(&[event(1_700_000_100.0, "services.exe")])
        .unwrap();
    let events = store.events_for("tool.exe", 0.0, 10).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].parent, "services.exe");
    let recent = store.recent_events((0.0, 2e9), 10).unwrap();
    assert_eq!(recent.len(), 4);
    assert_eq!(recent[0].parent, "services.exe", "newest first");
}

#[test]
fn a_batched_event_keeps_its_parent() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    let mut store = Store::open(&path).unwrap();
    let batch = Batch {
        rows: vec![PendingRow::Event(event(1_700_000_100.0, "explorer.exe"))],
    };
    store.write_batch(&batch).unwrap();
    let events = store.events_for("tool.exe", 0.0, 10).unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].parent, "explorer.exe");
}

#[test]
fn opening_twice_migrates_once_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    v3_database(&path);

    let mut conn = raw(&path);
    assert!(schema::migrate(&mut conn).unwrap(), "the first call migrates");
    assert!(!schema::migrate(&mut conn).unwrap(), "the second finds v4");
    drop(conn);

    drop(Store::open(&path).unwrap());
    drop(Store::open(&path).unwrap());
    let c = raw(&path);
    assert_eq!(user_version(&c), 4);
    assert_eq!(count(&c, "process_events"), 3);
    assert_eq!(count(&c, "anomalies"), 2);
}

#[test]
fn the_read_only_opening_migrates_a_v3_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    v3_database(&path);
    let store = Store::open_read_only(&path).unwrap();
    assert_eq!(store.events_for("svc.exe", 0.0, 10).unwrap().len(), 3);
    assert!(has_parent_column(&raw(&path)));
}

#[test]
fn a_reader_that_ignores_the_column_still_works_on_a_v4_database() {
    // What the code of lot 2 does: it names its columns, so the new one changes nothing for it.
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    drop(Store::open(&path).unwrap());
    let c = raw(&path);
    c.execute(
        "INSERT INTO process_events (ts, pid, name, kind, lifetime, cmd) VALUES (1.0, 1, 'a', 'start', 0.0, '')",
        [],
    )
    .unwrap();
    let (name, parent): (String, String) = c
        .query_row(
            "SELECT name, parent FROM process_events",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((name.as_str(), parent.as_str()), ("a", ""));
}
