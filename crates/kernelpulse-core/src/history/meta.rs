//! Generic access to the `meta` key/value table: small states of the collector that the
//! interface may read (notification state and statistics, N4).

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
