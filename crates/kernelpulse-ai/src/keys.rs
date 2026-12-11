//! Owned by T10.
//!
//! API keys in the OS keyring.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::ProviderKind;

    #[test]
    fn memory_store_works_through_a_trait_object() {
        let store = MemoryStore::default();
        let dynref: &dyn SecretStore = &store;
        dynref.set(ProviderKind::GeminiApi, "x").unwrap();
        assert_eq!(
            store.get(ProviderKind::GeminiApi).unwrap().as_deref(),
            Some("x")
        );
    }
}
