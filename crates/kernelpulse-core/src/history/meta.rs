//! Generic access to the `meta` key/value table: small states of the collector that the
//! interface may read (notification state and statistics, N4).

use anyhow::Result;
use rusqlite::{OptionalExtension, params};

use super::store::Store;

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
