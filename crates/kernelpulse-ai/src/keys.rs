//! Owned by T10.
//!
//! API keys in the OS keyring (service `kernelpulse`, account = provider name). A key is never
//! written to the settings file, the database or a log. The environment variables
//! `ANTHROPIC_API_KEY` / `GEMINI_API_KEY` are a read-only fallback.

use std::collections::HashMap;
use std::sync::Mutex;

use anyhow::{Context, Result};

use crate::provider::ProviderKind;

/// Keyring service name.
const SERVICE: &str = "kernelpulse";

/// No key is available for a provider that needs one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    #[error("no API key is configured for {0:?}")]
    Missing(ProviderKind),
}

/// Where API keys live.
pub trait SecretStore: Send + Sync {
    /// The stored key, or `None` when there is none.
    fn get(&self, kind: ProviderKind) -> Result<Option<String>>;
    fn set(&self, kind: ProviderKind, key: &str) -> Result<()>;
    /// Removes the key; removing an absent key is not an error.
    fn delete(&self, kind: ProviderKind) -> Result<()>;
}

/// Production store: the OS keyring through the native backend chosen in the crate manifest
/// (Secret Service on Linux, Credential Manager on Windows), never keyring's in-memory mock.
#[derive(Debug, Default, Clone, Copy)]
pub struct KeyringStore;

impl KeyringStore {
    /// Debug description of the credential the keyring really builds, probed at run time
    /// (lets tests tell the native store from keyring's in-memory mock). Fails when no OS
    /// keyring is available.
    pub fn backend_name() -> Result<String> {
        let entry = Self::entry(ProviderKind::ClaudeApi)?;
        Ok(format!("{:?}", entry.inner))
    }

    fn entry(kind: ProviderKind) -> Result<keyring::Entry> {
        keyring::Entry::new(SERVICE, kind.as_str()).context("the OS keyring is not available")
    }
}

impl SecretStore for KeyringStore {
    fn get(&self, kind: ProviderKind) -> Result<Option<String>> {
        match Self::entry(kind)?.get_password() {
            Ok(key) => Ok(Some(key)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e).context("could not read the API key from the OS keyring"),
        }
    }

    fn set(&self, kind: ProviderKind, key: &str) -> Result<()> {
        Self::entry(kind)?
            .set_password(key)
            .context("could not store the API key in the OS keyring")
    }

    fn delete(&self, kind: ProviderKind) -> Result<()> {
        match Self::entry(kind)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e).context("could not delete the API key from the OS keyring"),
        }
    }
}

/// In-memory store for tests (keyring's mock backend does not persist between two entries).
#[derive(Debug, Default)]
pub struct MemoryStore {
    keys: Mutex<HashMap<ProviderKind, String>>,
}

impl MemoryStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<ProviderKind, String>> {
        self.keys.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, kind: ProviderKind) -> Result<Option<String>> {
        Ok(self.lock().get(&kind).cloned())
    }

    fn set(&self, kind: ProviderKind, key: &str) -> Result<()> {
        self.lock().insert(kind, key.to_string());
        Ok(())
    }

    fn delete(&self, kind: ProviderKind) -> Result<()> {
        self.lock().remove(&kind);
        Ok(())
    }
}

/// Environment variable that supplies the key of a provider, if it has one.
fn env_var_name(kind: ProviderKind) -> Option<&'static str> {
    match kind {
        ProviderKind::ClaudeApi => Some("ANTHROPIC_API_KEY"),
        ProviderKind::GeminiApi => Some("GEMINI_API_KEY"),
        ProviderKind::ClaudeCodeCli => None,
    }
}

/// The stored key, else the environment variable (read only, injected for tests). Blank values
/// do not count.
pub fn get_key_or_env(
    store: &dyn SecretStore,
    kind: ProviderKind,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<String>> {
    match store.get(kind) {
        Ok(Some(key)) if !key.trim().is_empty() => return Ok(Some(key.trim().to_string())),
        Ok(_) => {}
        // Headless Linux without Secret Service, locked keyring...: the environment still
        // works. The error is logged without any key material.
        Err(e) => log::warn!("OS keyring unavailable, trying the environment: {e:#}"),
    }
    Ok(env_var_name(kind)
        .and_then(env)
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty()))
}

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
