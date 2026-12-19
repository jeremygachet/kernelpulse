//! Builds the provider chosen in the settings.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use kernelpulse_core::config::{DEFAULT_CLAUDE_MODEL, ProviderKind, Settings};
use kernelpulse_core::lang::Lang;

use crate::anthropic::AnthropicProvider;
use crate::claude_cli::ClaudeCliProvider;
use crate::gemini::{self, GeminiProvider};
use crate::keys::{KeyError, SecretStore, get_key_or_env};
use crate::provider::{AiError, AiProvider, Timeouts};
use crate::subject::{AnalysisKind, effective_effort};

/// Gemini model used when the settings name none.
pub const DEFAULT_GEMINI_MODEL: &str = "gemini-2.5-pro";
/// Same limits as the Claude API provider (an analysis with adaptive reasoning can be long).
const CLAUDE_TIMEOUTS: Timeouts = Timeouts {
    connect: Duration::from_secs(10),
    global: Duration::from_secs(600),
};
const CLI_TIMEOUT: Duration = Duration::from_secs(600);

/// Longest time a request of `kind` may run. `None`: it stops as soon as it is abandoned
/// (Claude Code); an HTTP request cannot be interrupted and runs until it ends or times out.
pub fn request_limit(kind: ProviderKind) -> Option<Duration> {
    match kind {
        ProviderKind::ClaudeApi => Some(CLAUDE_TIMEOUTS.global),
        ProviderKind::GeminiApi => Some(gemini::PRODUCTION_TIMEOUTS.global),
        ProviderKind::ClaudeCodeCli => None,
    }
}

/// The settings as they apply to a request of `kind`: the model chosen for that kind, when there
/// is one, replaces the model of the selected provider.
pub fn for_kind(settings: &Settings, kind: AnalysisKind) -> Settings {
    let mut settings = settings.clone();
    let own = settings
        .ai_kind_models
        .get(kind.key())
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty());
    if let Some(model) = own {
        settings.ai_models.insert(settings.ai_provider, model);
    }
    settings
}

/// What a request of one kind will use, as the page tells it before anything is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallPlan {
    /// `None`: Claude Code chooses its own model.
    pub model: Option<String>,
    /// `None`: this provider has no effort the program can set.
    pub effort: Option<&'static str>,
}

/// The model and effort a request of `kind` uses with `settings`.
pub fn call_plan(settings: &Settings, kind: AnalysisKind) -> CallPlan {
    let settings = for_kind(settings, kind);
    let model = settings.ai_models.get(&settings.ai_provider).cloned();
    match settings.ai_provider {
        ProviderKind::ClaudeApi => CallPlan {
            model: Some(model.unwrap_or_else(|| DEFAULT_CLAUDE_MODEL.into())),
            effort: Some(effective_effort(&settings.ai_effort, kind)),
        },
        ProviderKind::GeminiApi => CallPlan {
            model: Some(model.unwrap_or_else(|| DEFAULT_GEMINI_MODEL.into())),
            effort: None,
        },
        ProviderKind::ClaudeCodeCli => CallPlan {
            model: None,
            effort: None,
        },
    }
}

/// Builds the provider selected by `settings.ai_provider`. Keys come from `store`, then from
/// `env`. `lang` is accepted for the callers' convenience; the answer language is carried by
/// the system prompt they pass to `converse`.
pub fn build(
    settings: &Settings,
    store: &dyn SecretStore,
    env: &dyn Fn(&str) -> Option<String>,
    lang: Lang,
) -> Result<Box<dyn AiProvider>> {
    let cli = (settings.ai_provider == ProviderKind::ClaudeCodeCli)
        .then(ClaudeCliProvider::detect)
        .flatten();
    build_with_cli(settings, store, env, lang, cli)
}

/// [`build`] with the Claude Code executable already located (injected by tests).
fn build_with_cli(
    settings: &Settings,
    store: &dyn SecretStore,
    env: &dyn Fn(&str) -> Option<String>,
    _lang: Lang,
    cli: Option<PathBuf>,
) -> Result<Box<dyn AiProvider>> {
    let kind = settings.ai_provider;
    let model = settings.ai_models.get(&kind).cloned();
    match kind {
        ProviderKind::ClaudeApi => {
            let key = require_key(store, kind, env)?;
            Ok(Box::new(AnthropicProvider::new(
                key,
                model.unwrap_or_else(|| DEFAULT_CLAUDE_MODEL.into()),
                settings.ai_effort.clone(),
                None,
                CLAUDE_TIMEOUTS,
            )))
        }
        ProviderKind::GeminiApi => {
            let key = require_key(store, kind, env)?;
            Ok(Box::new(GeminiProvider::new(
                key,
                model.unwrap_or_else(|| DEFAULT_GEMINI_MODEL.into()),
                None,
                gemini::PRODUCTION_TIMEOUTS,
            )))
        }
        ProviderKind::ClaudeCodeCli => {
            let bin = cli.ok_or(AiError::NotInstalled)?;
            Ok(Box::new(ClaudeCliProvider::new(bin, CLI_TIMEOUT)))
        }
    }
}

fn require_key(
    store: &dyn SecretStore,
    kind: ProviderKind,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<String> {
    get_key_or_env(store, kind, env)?.ok_or_else(|| KeyError::Missing(kind).into())
}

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

    /// The page tells how long an abandoned request may still run.
    #[test]
    fn request_limits_follow_the_provider() {
        assert_eq!(
            request_limit(ProviderKind::ClaudeApi),
            Some(Duration::from_secs(600))
        );
        assert_eq!(
            request_limit(ProviderKind::GeminiApi),
            Some(Duration::from_secs(120))
        );
        // Claude Code is stopped at once.
        assert_eq!(request_limit(ProviderKind::ClaudeCodeCli), None);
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
