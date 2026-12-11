//! Secret storage: in-memory store contract, environment fallback, and the production store.

use kernelpulse_ai::keys::{KeyringStore, MemoryStore, SecretStore, get_key_or_env};
use kernelpulse_ai::provider::ProviderKind;
use kernelpulse_core::config::Settings;

const KEY: &str = "sk-test-SECRET-1234567890";

fn no_env(_: &str) -> Option<String> {
    None
}

#[test]
fn set_get_delete_roundtrip() {
    let store = MemoryStore::default();
    assert_eq!(store.get(ProviderKind::ClaudeApi).unwrap(), None);
    store.set(ProviderKind::ClaudeApi, KEY).unwrap();
    assert_eq!(
        store.get(ProviderKind::ClaudeApi).unwrap().as_deref(),
        Some(KEY)
    );
    // Keys are per provider.
    assert_eq!(store.get(ProviderKind::GeminiApi).unwrap(), None);
    store.delete(ProviderKind::ClaudeApi).unwrap();
    assert_eq!(store.get(ProviderKind::ClaudeApi).unwrap(), None);
    // Deleting an absent key is not an error.
    store.delete(ProviderKind::ClaudeApi).unwrap();
}

#[test]
fn env_var_fallback_when_no_keyring_entry() {
    let store = MemoryStore::default();
    let env = |name: &str| match name {
        "ANTHROPIC_API_KEY" => Some("from-env-claude".to_string()),
        "GEMINI_API_KEY" => Some("from-env-gemini".to_string()),
        _ => None,
    };
    assert_eq!(
        get_key_or_env(&store, ProviderKind::ClaudeApi, &env)
            .unwrap()
            .as_deref(),
        Some("from-env-claude")
    );
    assert_eq!(
        get_key_or_env(&store, ProviderKind::GeminiApi, &env)
            .unwrap()
            .as_deref(),
        Some("from-env-gemini")
    );
    // The CLI has no key at all.
    assert_eq!(
        get_key_or_env(&store, ProviderKind::ClaudeCodeCli, &env).unwrap(),
        None
    );
    // A stored key wins over the environment.
    store.set(ProviderKind::ClaudeApi, KEY).unwrap();
    assert_eq!(
        get_key_or_env(&store, ProviderKind::ClaudeApi, &env)
            .unwrap()
            .as_deref(),
        Some(KEY)
    );
    // A blank environment variable does not count.
    let blank = |_: &str| Some("  ".to_string());
    let empty = MemoryStore::default();
    assert_eq!(
        get_key_or_env(&empty, ProviderKind::GeminiApi, &blank).unwrap(),
        None
    );
    assert_eq!(
        get_key_or_env(&empty, ProviderKind::GeminiApi, &no_env).unwrap(),
        None
    );
}

#[test]
fn settings_json_never_contains_key() {
    let store = MemoryStore::default();
    store.set(ProviderKind::ClaudeApi, KEY).unwrap();
    let json = serde_json::to_string(&Settings::default()).unwrap();
    assert!(!json.contains(KEY));
    assert!(!json.contains("SECRET"));
}

#[test]
fn production_store_is_not_the_mock_backend() {
    let name = KeyringStore::backend_name();
    assert!(
        ["secret-service", "wincred"].contains(&name),
        "unexpected backend {name}"
    );
    assert_ne!(name, "mock");
}

/// Real round trip against the OS keyring; run by hand on a desktop session (T26).
#[test]
#[ignore = "needs a real OS keyring (Secret Service / Credential Manager)"]
fn real_keyring_roundtrip() {
    let store = KeyringStore::default();
    store.set(ProviderKind::GeminiApi, KEY).unwrap();
    assert_eq!(
        store.get(ProviderKind::GeminiApi).unwrap().as_deref(),
        Some(KEY)
    );
    store.delete(ProviderKind::GeminiApi).unwrap();
    assert_eq!(store.get(ProviderKind::GeminiApi).unwrap(), None);
}
