//! Owned by T10.
//!
//! Builds the provider chosen in the settings.

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use kernelpulse_core::config::{ProviderKind, Settings};
    use kernelpulse_core::lang::Lang;

    use super::*;
    use crate::keys::{KeyError, MemoryStore, SecretStore};
    use crate::provider::AiError;

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn factory_builds_each_kind() {
        let store = MemoryStore::default();
        store.set(ProviderKind::ClaudeApi, "k1").unwrap();
        store.set(ProviderKind::GeminiApi, "k2").unwrap();
        for kind in ProviderKind::ALL {
            let settings = Settings {
                ai_provider: *kind,
                ..Settings::default()
            };
            let cli = Some(PathBuf::from("/fake/claude"));
            assert!(
                build_with_cli(&settings, &store, &no_env, Lang::En, cli).is_ok(),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn factory_reports_missing_key_and_missing_cli() {
        let store = MemoryStore::default();
        let settings = Settings::default();
        let err = build(&settings, &store, &no_env, Lang::En).err().unwrap();
        assert!(matches!(
            err.downcast_ref::<KeyError>(),
            Some(KeyError::Missing(ProviderKind::ClaudeApi))
        ));
        let settings = Settings {
            ai_provider: ProviderKind::ClaudeCodeCli,
            ..Settings::default()
        };
        let err = build_with_cli(&settings, &store, &no_env, Lang::En, None)
            .err()
            .unwrap();
        assert_eq!(err.downcast_ref::<AiError>(), Some(&AiError::NotInstalled));
    }

    #[test]
    fn factory_uses_the_environment_key() {
        let env = |n: &str| (n == "ANTHROPIC_API_KEY").then(|| "from-env".to_string());
        let store = MemoryStore::default();
        assert!(build(&Settings::default(), &store, &env, Lang::Fr).is_ok());
    }
}
