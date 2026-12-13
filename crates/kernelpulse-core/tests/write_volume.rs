//! Disk writes of the history on a populated database (W7): schema v3 (no redundant index on
//! `process_samples`), migration v2 to v3, pages written by one batched write, the
//! `known_executables` writes and the maintenance.
//!
//! "Pages written" is the number of WAL frames a write appends: every page a transaction
//! modifies goes to the WAL once (then once more to the database file at the checkpoint). The
//! WAL is checkpointed and truncated before each measured write, so the frames in the file are
//! the frames of that write.

use std::path::{Path, PathBuf};
use std::time::Duration;

use kernelpulse_core::history::buffer::{Batch, PendingRow};
use kernelpulse_core::history::schema::SCHEMA_VERSION;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::history::store::persist::{CheckpointOutcome, ProcessRow};
use kernelpulse_core::model::{ProcEvent, ProcEventKind, SystemStats};
use rusqlite::{Connection, params};

/// A round "now", far from zero, aligned on a day boundary.
const NOW: f64 = 1_700_000_000.0 - (1_700_000_000.0 % 86_400.0);
const HOUR: f64 = 3_600.0;
const DAY: f64 = 86_400.0;

fn db_path(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("history.sqlite3")
}

fn raw(path: &Path) -> Connection {
    let conn = Connection::open(path).unwrap();
    conn.busy_timeout(Duration::from_secs(5)).unwrap();
    conn
}

/// Deterministic pseudo-random numbers (xorshift): the populated database is the same at every
/// run, so the page counts are too.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

/// The 160 program names of the W6 measurement database.
fn names() -> Vec<String> {
    let mut names: Vec<String> = (0..150).map(|i| format!("proc{i:03}")).collect();
    names.extend(
        [
            "firefox",
            "chrome",
            "code",
            "cargo",
            "rustc",
            "python3",
            "gnome-shell",
            "Xwayland",
            "pipewire",
            "systemd",
        ]
        .map(String::from),
    );
    names
}

/// Fills the raw tiers the way the W6 measurement did (Standard retention): 24 h of system rows
/// every 10 s, 6 h of per-process windows every 30 s (30 rows each, names drawn among 160),
/// plus some events and anomalies. Written through a side connection, in one transaction.
fn populate(path: &Path, rng: &mut Rng) {
    let names = names();
    let mut c = raw(path);
    let tx = c.transaction().unwrap();
    {
        let mut system = tx
            .prepare(
                "INSERT INTO system_samples VALUES (?1, ?2, 8000000000, 31000000000, 1000, 0.5)",
            )
            .unwrap();
        for i in 0..8_640 {
            let ts = NOW - DAY + 10.0 * f64::from(i);
            system
                .execute(params![ts, rng.below(500) as f64 / 100.0])
                .unwrap();
        }
        let mut process = tx
            .prepare("INSERT INTO process_samples VALUES (?1, ?2, ?3, ?4, ?5, 10.0, 20.0)")
            .unwrap();
        for w in 0..720 {
            let ts = NOW - 6.0 * HOUR + 30.0 * f64::from(w);
            for k in 0..30 {
                let name = &names[rng.below(names.len() as u64) as usize];
                process
                    .execute(params![
                        ts,
                        1_000 + k,
                        name,
                        rng.below(500) as f64 / 100.0,
                        rng.below(1 << 30) as i64
                    ])
                    .unwrap();
            }
        }
        let mut event = tx
            .prepare("INSERT INTO process_events VALUES (?1, ?2, ?3, 'start', 0.0, ?4)")
            .unwrap();
        let mut anomaly = tx
            .prepare(
                "INSERT INTO anomalies VALUES (?1, ?2, ?3, 'cpu', 'warning', 'busy for a while')",
            )
            .unwrap();
        for i in 0..3_000 {
            let ts = NOW - rng.below(30 * 86_400) as f64;
            let name = &names[rng.below(names.len() as u64) as usize];
            event
                .execute(params![ts, i, name, format!("/usr/bin/{name} --flag")])
                .unwrap();
            anomaly.execute(params![ts, i, name]).unwrap();
        }
    }
    tx.commit().unwrap();
}

/// Checkpoints the WAL into the database file and truncates it to zero.
fn reset_wal(path: &Path) {
    raw(path)
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
        .unwrap();
}

/// Five minutes of the collector at the default settings, as measured by W6: ten per-process
/// windows of 45 processes (a process keeps its name), 30 system rows, and a few events and
/// anomalies.
fn five_minutes(rng: &mut Rng, start: f64) -> Batch {
    let names = names();
    let mut rows = Vec::new();
    for k in 0..30 {
        rows.push(PendingRow::System(SystemStats {
            ts: start + 10.0 * f64::from(k),
            cpu_total: 5.0,
            mem_used: 8_000_000_000,
            mem_total: 31_000_000_000,
            swap_used: 1_000,
            load: [0.5; 3],
            ..Default::default()
        }));
    }
    for w in 0..10 {
        let mut pids: Vec<u32> = (1_000..1_100).collect();
        for i in 0..45 {
            let j = i + rng.below((pids.len() - i) as u64) as usize;
            pids.swap(i, j);
        }
        let windows = pids[..45]
            .iter()
            .map(|&pid| ProcessRow {
                pid,
                name: names[pid as usize % names.len()].clone(),
                cpu: rng.below(500) as f32 / 100.0,
                mem: 100_000_000 + rng.below(1 << 20),
                read_bps: 10.0,
                write_bps: 20.0,
            })
            .collect();
        rows.push(PendingRow::Processes {
            ts: start + 30.0 * f64::from(w + 1),
            rows: windows,
        });
    }
    for k in 0..20 {
        rows.push(PendingRow::Event(ProcEvent {
            ts: start + 15.0 * f64::from(k),
            pid: 5_000 + k,
            name: names[rng.below(names.len() as u64) as usize].clone(),
            kind: ProcEventKind::Started,
            lifetime: 0.0,
            cmd: format!("/usr/bin/tool --flag {}", "x".repeat(200)),
        }));
    }
    Batch { rows }
}

fn index_names(conn: &Connection, table: &str) -> Vec<String> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT name FROM pragma_index_list('{table}') ORDER BY name"
        ))
        .unwrap();
    stmt.query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn user_version(conn: &Connection) -> i64 {
    conn.pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

// ------------------------------------------------------------------- schema v3

#[test]
fn schema_v3_has_no_redundant_process_index() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    drop(Store::open(&path).unwrap());
    let c = raw(&path);
    assert_eq!(SCHEMA_VERSION, 3);
    assert_eq!(user_version(&c), 3);
    // Every query of the raw process samples is driven by time (the per-program curve filters
    // the name over the raw tier, a few hours at most): the (name, ts) index, rewritten at
    // random places by every write and every roll-up, is gone.
    assert_eq!(index_names(&c, "process_samples"), vec!["idx_proc_ts"]);
}

/// Schema v2 as written by the previous version (raw tables, both process indexes, roll-up
/// tiers, `meta`), and the `known_executables` table it created on demand.
const V2_SCHEMA: &str = r#"
CREATE TABLE system_samples (ts REAL NOT NULL, cpu REAL NOT NULL, mem_used INTEGER NOT NULL,
    mem_total INTEGER NOT NULL, swap_used INTEGER NOT NULL, load1 REAL NOT NULL);
CREATE INDEX idx_system_ts ON system_samples(ts);
CREATE TABLE process_samples (ts REAL NOT NULL, pid INTEGER NOT NULL, name TEXT NOT NULL,
    cpu REAL NOT NULL, mem INTEGER NOT NULL, read_bps REAL NOT NULL, write_bps REAL NOT NULL);
CREATE INDEX idx_proc_ts ON process_samples(ts);
CREATE INDEX idx_proc_name ON process_samples(name, ts);
CREATE TABLE process_events (ts REAL NOT NULL, pid INTEGER NOT NULL, name TEXT NOT NULL,
    kind TEXT NOT NULL, lifetime REAL NOT NULL, cmd TEXT NOT NULL);
CREATE INDEX idx_events_ts ON process_events(ts);
CREATE TABLE anomalies (ts REAL NOT NULL, pid INTEGER NOT NULL, name TEXT NOT NULL,
    kind TEXT NOT NULL, severity TEXT NOT NULL, message TEXT NOT NULL);
CREATE INDEX idx_anomalies_ts ON anomalies(ts);
CREATE TABLE system_minute (ts INTEGER PRIMARY KEY, n INTEGER NOT NULL, avg_cpu REAL NOT NULL,
    max_cpu REAL NOT NULL, avg_mem_used REAL NOT NULL, max_mem_used INTEGER NOT NULL,
    mem_total INTEGER NOT NULL, avg_swap_used REAL NOT NULL, max_swap_used INTEGER NOT NULL,
    avg_load1 REAL NOT NULL, max_load1 REAL NOT NULL);
CREATE TABLE system_hour (ts INTEGER PRIMARY KEY, n INTEGER NOT NULL, avg_cpu REAL NOT NULL,
    max_cpu REAL NOT NULL, avg_mem_used REAL NOT NULL, max_mem_used INTEGER NOT NULL,
    mem_total INTEGER NOT NULL, avg_swap_used REAL NOT NULL, max_swap_used INTEGER NOT NULL,
    avg_load1 REAL NOT NULL, max_load1 REAL NOT NULL);
CREATE TABLE process_minute (ts INTEGER NOT NULL, name TEXT NOT NULL, n INTEGER NOT NULL,
    avg_cpu REAL NOT NULL, max_cpu REAL NOT NULL, avg_mem REAL NOT NULL, max_mem INTEGER NOT NULL,
    avg_read_bps REAL NOT NULL, max_read_bps REAL NOT NULL, avg_write_bps REAL NOT NULL,
    max_write_bps REAL NOT NULL, instances INTEGER NOT NULL, PRIMARY KEY (ts, name)) WITHOUT ROWID;
CREATE TABLE process_hour (ts INTEGER NOT NULL, name TEXT NOT NULL, n INTEGER NOT NULL,
    avg_cpu REAL NOT NULL, max_cpu REAL NOT NULL, avg_mem REAL NOT NULL, max_mem INTEGER NOT NULL,
    avg_read_bps REAL NOT NULL, max_read_bps REAL NOT NULL, avg_write_bps REAL NOT NULL,
    max_write_bps REAL NOT NULL, instances INTEGER NOT NULL, PRIMARY KEY (ts, name)) WITHOUT ROWID;
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
CREATE TABLE known_executables (path TEXT PRIMARY KEY, name TEXT NOT NULL, size INTEGER NOT NULL,
    mtime REAL NOT NULL, sha256 TEXT, first_seen REAL NOT NULL, publisher TEXT,
    prev_sha256 TEXT) WITHOUT ROWID;
"#;

const ALL_TABLES: [&str; 10] = [
    "system_samples",
    "process_samples",
    "process_events",
    "anomalies",
    "system_minute",
    "system_hour",
    "process_minute",
    "process_hour",
    "meta",
    "known_executables",
];

/// Every row of every table, as text, in a stable order (duplicates kept).
fn dump(conn: &Connection) -> Vec<(String, Vec<String>)> {
    ALL_TABLES
        .iter()
        .map(|table| {
            let mut stmt = conn.prepare(&format!("SELECT * FROM {table}")).unwrap();
            let width = stmt.column_count();
            let mut rows: Vec<String> = stmt
                .query_map([], |r| {
                    let mut cols = Vec::with_capacity(width);
                    for i in 0..width {
                        cols.push(format!("{:?}", r.get_ref(i)?));
                    }
                    Ok(cols.join("|"))
                })
                .unwrap()
                .map(Result::unwrap)
                .collect();
            rows.sort();
            (table.to_string(), rows)
        })
        .collect()
}

/// A populated v2 database, built the way the previous version left it (WAL, incremental
/// auto-vacuum, `user_version` 2), with duplicate rows where a table allows them.
fn make_v2_db(path: &Path) {
    {
        let c = raw(path);
        c.pragma_update(None, "auto_vacuum", 2).unwrap();
        c.pragma_update(None, "journal_mode", "WAL").unwrap();
        c.execute_batch(V2_SCHEMA).unwrap();
        c.pragma_update(None, "user_version", 2).unwrap();
    }
    populate(path, &mut Rng(0x2545_F491_4F6C_DD1D));
    let c = raw(path);
    // Same (ts, pid) twice: a v2 table accepts it, the migration must keep both.
    c.execute_batch(
        "INSERT INTO process_samples VALUES (1000.0, 7, 'twin', 1.0, 1, 0.0, 0.0);
         INSERT INTO process_samples VALUES (1000.0, 7, 'twin', 1.0, 1, 0.0, 0.0);
         INSERT INTO system_minute VALUES (60, 6, 1, 2, 3, 4, 5, 6, 7, 8, 9);
         INSERT INTO system_hour VALUES (3600, 60, 1, 2, 3, 4, 5, 6, 7, 8, 9);
         INSERT INTO process_minute VALUES (60, 'a', 2, 1, 2, 3, 4, 5, 6, 7, 8, 1);
         INSERT INTO process_hour VALUES (3600, 'a', 120, 1, 2, 3, 4, 5, 6, 7, 8, 2);
         INSERT INTO meta VALUES ('baseline_done', '1000');
         INSERT INTO known_executables VALUES ('/usr/bin/a', 'a', 10, 1.5, 'h', 900.0, NULL, NULL);",
    )
    .unwrap();
}

#[test]
fn migration_v2_to_v3_keeps_every_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    make_v2_db(&path);
    let before = dump(&raw(&path));
    assert!(before.iter().all(|(_, rows)| !rows.is_empty()));

    drop(Store::open(&path).unwrap());
    let c = raw(&path);
    assert_eq!(user_version(&c), 3);
    assert_eq!(index_names(&c, "process_samples"), vec!["idx_proc_ts"]);
    assert_eq!(dump(&c), before, "no row lost, changed or duplicated");
    drop(c);

    // Idempotent: opening again (and the read-only opening of the interface) changes nothing.
    drop(Store::open(&path).unwrap());
    drop(Store::open_read_only(&path).unwrap());
    let c = raw(&path);
    assert_eq!(user_version(&c), 3);
    assert_eq!(dump(&c), before);
}

#[test]
fn read_only_opening_migrates_a_v2_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    make_v2_db(&path);
    let before = dump(&raw(&path));
    let ro = Store::open_read_only(&path).unwrap();
    assert!(!ro.top_consumers(0.0, 10).unwrap().is_empty());
    let c = raw(&path);
    assert_eq!(user_version(&c), 3);
    assert_eq!(index_names(&c, "process_samples"), vec!["idx_proc_ts"]);
    assert_eq!(dump(&c), before);
}

// ------------------------------------------------------------- page budget

/// Pages one five-minute batch may write on the populated database. Measured on this fixture:
/// 137 to 140 pages with schema v2 (the (name, ts) index takes a random leaf page per program),
/// 27 to 29 with schema v3; the bound leaves room for SQLite page splits without letting the
/// index come back.
const BATCH_PAGE_BUDGET: i64 = 45;

#[test]
fn batch_write_on_populated_db_stays_under_page_budget() {
    let dir = tempfile::tempdir().unwrap();
    let path = db_path(&dir);
    drop(Store::open(&path).unwrap());
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    populate(&path, &mut rng);
    let mut store = Store::open(&path).unwrap();
    let mut pages = Vec::new();
    for i in 0..4 {
        reset_wal(&path);
        let report = store
            .write_batch(&five_minutes(&mut rng, NOW + 300.0 * f64::from(i)))
            .unwrap();
        match report.checkpoint {
            CheckpointOutcome::Completed { wal_frames, .. } => pages.push(wal_frames),
            other => panic!("the checkpoint must run: {other:?}"),
        }
    }
    assert!(
        pages.iter().all(|&p| p > 0 && p <= BATCH_PAGE_BUDGET),
        "pages written per five-minute batch: {pages:?}, budget {BATCH_PAGE_BUDGET}"
    );
}
