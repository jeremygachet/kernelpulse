//! Generic access to the `meta` key/value table: small states of the collector that the
//! interface may read (notification state and statistics, N4), and the mark that tells a collector
//! that the previous one was killed (E2).

use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use super::store::{Store, sidecar};

fn newest_measure(conn: &Connection) -> Result<Option<f64>> {
    Ok(conn.query_row(
        "SELECT CAST(COALESCE((SELECT MAX(ts) FROM system_samples),
                              (SELECT MAX(ts) FROM system_minute),
                              (SELECT MAX(ts) FROM system_hour)) AS REAL)",
        [],
        |r| r.get(0),
    )?)
}

/// The SQLite URI of a file that nobody writes. `None` when the path is not Unicode.
fn immutable_uri(path: &Path) -> Option<String> {
    let mut path = path
        .to_str()?
        .replace('%', "%25")
        .replace('?', "%3f")
        .replace('#', "%23");
    if cfg!(windows) {
        path = path.replace('\\', "/");
    }
    // `C:/...` needs a slash after the empty host name; a Unix or a network path has its own.
    let slash = if path.starts_with('/') { "" } else { "/" };
    Some(format!("file://{slash}{path}?immutable=1"))
}

/// Present while a collector runs, with the time it started: one that is killed cannot remove it.
const META_RUNNING: &str = "collector_running";

impl Store {
    /// The value stored under `key` in `meta`, if any.
    pub fn meta_get(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()?)
    }

    /// Stores `value` under `key` in `meta`, replacing the previous one. One statement, one
    /// transaction: the caller decides how often it writes.
    pub fn meta_set(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Marks the history as being written by a collector started at `now`. Returns true when the
    /// mark of a previous one is still there: it did not stop cleanly.
    pub fn begin_run(&self, now: f64) -> Result<bool> {
        let unclean = self.meta_get(META_RUNNING)?.is_some();
        self.meta_set(META_RUNNING, &now.to_string())?;
        Ok(unclean)
    }

    /// Removes the mark of [`Store::begin_run`]: the collector stops cleanly.
    pub fn end_run(&self) -> Result<()> {
        self.conn
            .execute("DELETE FROM meta WHERE key = ?1", [META_RUNNING])?;
        Ok(())
    }

    /// Time (epoch seconds) of the newest measure written, if any. The collector keeps its
    /// measures in memory for some minutes: this is not the time at which it stopped. Once the
    /// raw measures are purged, it is the start of the newest summary (minute, then hour).
    pub fn last_record_ts(&self) -> Result<Option<f64>> {
        newest_measure(&self.conn)
    }

    /// [`Store::last_record_ts`] of the database at `path`, for an interface without collector:
    /// nothing is migrated nor created. Opening a database in WAL mode, even read-only, leaves
    /// two files next to it; `immutable` avoids them, and is only right while there is no journal
    /// to read (a collector that runs, or was killed, has one).
    pub fn last_record_in(path: &Path) -> Result<Option<f64>> {
        let conn = if sidecar(path, "-wal").exists() {
            Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?
        } else {
            let uri = immutable_uri(path).context("the path of the history is not Unicode")?;
            Connection::open_with_flags(
                uri,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
            )?
        };
        newest_measure(&conn)
    }

    /// `ts` (epoch seconds) in UTC, in the form of the times of the log.
    pub fn utc_text(&self, ts: f64) -> Result<String> {
        Ok(self.conn.query_row(
            "SELECT strftime('%Y-%m-%dT%H:%M:%SZ', ?1, 'unixepoch')",
            [ts.floor()],
            |r| r.get(0),
        )?)
    }
}

#[cfg(test)]
mod tests {
    use crate::history::store::Store;

    #[test]
    fn meta_get_returns_none_for_a_missing_key() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(store.meta_get("nothing").unwrap(), None);
    }

    #[test]
    fn meta_set_then_get_roundtrips_and_overwrites() {
        let store = Store::open_in_memory().unwrap();
        store.meta_set("k", "one").unwrap();
        assert_eq!(store.meta_get("k").unwrap().as_deref(), Some("one"));
        store.meta_set("k", "two").unwrap();
        assert_eq!(store.meta_get("k").unwrap().as_deref(), Some("two"));
        assert_eq!(store.meta_get("other").unwrap(), None);
    }
}
