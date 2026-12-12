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

fn collect_field_names(value: &serde_json::Value, out: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (name, inner) in map {
                out.push(name.to_lowercase());
                collect_field_names(inner, out);
            }
        }
        serde_json::Value::Array(items) => {
            for inner in items {
                collect_field_names(inner, out);
            }
        }
        _ => {}
    }
}

#[test]
fn settings_json_never_contains_key() {
    // The settings schema has no field meant to hold a secret, whatever the values are.
    let mut settings = Settings::default();
    settings
        .ai_models
        .insert(ProviderKind::GeminiApi, "gemini-model".into());
    let value = serde_json::to_value(&settings).unwrap();
    let mut names = Vec::new();
    collect_field_names(&value, &mut names);
    for name in &names {
        for word in ["key", "secret", "token", "password", "credential"] {
            assert!(
                !name.contains(word),
                "settings field `{name}` looks like a secret"
            );
        }
    }
    // And a stored key never reaches the serialized settings.
    let store = MemoryStore::default();
    store.set(ProviderKind::ClaudeApi, KEY).unwrap();
    let json = serde_json::to_string(&settings).unwrap();
    assert!(!json.contains(KEY));
}

#[test]
fn production_store_is_not_the_mock_backend() {
    // Probed at run time from the credential the keyring really builds: the in-memory mock
    // store of keyring would show up here. No store at all (headless) is not a mock either.
    if let Ok(name) = KeyringStore::backend_name() {
        assert!(
            !name.to_lowercase().contains("mock"),
            "mock keyring backend in use: {name}"
        );
    }
}

#[test]
fn keys_are_returned_trimmed() {
    // CR61: a trailing newline or space would make the HTTP header invalid.
    let env = |name: &str| (name == "ANTHROPIC_API_KEY").then(|| "  sk-from-env\n".to_string());
    let store = MemoryStore::default();
    assert_eq!(
        get_key_or_env(&store, ProviderKind::ClaudeApi, &env)
            .unwrap()
            .as_deref(),
        Some("sk-from-env")
    );
    store
        .set(ProviderKind::ClaudeApi, " sk-stored \r\n")
        .unwrap();
    assert_eq!(
        get_key_or_env(&store, ProviderKind::ClaudeApi, &env)
            .unwrap()
            .as_deref(),
        Some("sk-stored")
    );
}

struct FailingStore;

impl SecretStore for FailingStore {
    fn get(&self, _: ProviderKind) -> anyhow::Result<Option<String>> {
        Err(anyhow::anyhow!("no Secret Service"))
    }
    fn set(&self, _: ProviderKind, _: &str) -> anyhow::Result<()> {
        Err(anyhow::anyhow!("no Secret Service"))
    }
    fn delete(&self, _: ProviderKind) -> anyhow::Result<()> {
        Err(anyhow::anyhow!("no Secret Service"))
    }
}

#[test]
fn env_fallback_when_the_keyring_is_unavailable() {
    let env = |name: &str| (name == "ANTHROPIC_API_KEY").then(|| "from-env".to_string());
    assert_eq!(
        get_key_or_env(&FailingStore, ProviderKind::ClaudeApi, &env)
            .unwrap()
            .as_deref(),
        Some("from-env")
    );
    // No environment variable either: no key, not an error (the caller reports it missing).
    assert_eq!(
        get_key_or_env(&FailingStore, ProviderKind::ClaudeApi, &no_env).unwrap(),
        None
    );
}

/// Real round trip against the OS keyring; run by hand on a desktop session (T26).
#[test]
#[ignore = "needs a real OS keyring (Secret Service / Credential Manager)"]
fn real_keyring_roundtrip() {
    let store = KeyringStore;
    store.set(ProviderKind::GeminiApi, KEY).unwrap();
    assert_eq!(
        store.get(ProviderKind::GeminiApi).unwrap().as_deref(),
        Some(KEY)
    );
    store.delete(ProviderKind::GeminiApi).unwrap();
    assert_eq!(store.get(ProviderKind::GeminiApi).unwrap(), None);
}
