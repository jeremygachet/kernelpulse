//! Fournisseur Claude (API Anthropic Messages, HTTP brut — pas de SDK Rust officiel).

use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};

use super::{AiProvider, AiReport};

const API_URL: &str = "https://api.anthropic.com/v1/messages";
const API_VERSION: &str = "2026-10-21";
/// Repli automatique côté serveur si le modèle principal décline la requête.
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

pub struct AnthropicProvider {
    api_key: String,
    model: String,
    effort: String,
    client: reqwest::blocking::Client,
}

impl AnthropicProvider {
    pub fn from_env(model: &str, effort: &str) -> Result<Self> {
        let api_key = std::env::var("ANTHROPIC_API_KEY")
            .ok()
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| anyhow!("variable d'environnement ANTHROPIC_API_KEY absente"))?;
        let client = reqwest::blocking::Client::builder()
            // Raisonnement adaptatif : une analyse peut prendre plusieurs minutes.
            .timeout(Duration::from_secs(600))
            .build()?;
        Ok(Self {
            api_key,
            model: model.to_string(),
            effort: effort.to_string(),
            client,
        })
    }

    fn request_body(&self, system_prompt: &str, context: &str) -> Value {
        json!({
            "model": self.model,
            "max_tokens": 16000,
            "thinking": { "type": "adaptive" },
            "output_config": { "effort": self.effort },
            "fallbacks": "default",
            "system": system_prompt,
            "messages": [{ "role": "user", "content": context }],
        })
    }
}

/// Extrait le texte et les métadonnées d'une réponse Messages.
pub fn parse_response(v: &Value) -> Result<AiReport> {
    if v.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
        let why = v
            .pointer("/stop_details/explanation")
            .and_then(Value::as_str)
            .unwrap_or("aucune explication fournie");
        bail!("le modèle a décliné la demande : {why}");
    }
    let text = v
        .get("content")
        .and_then(Value::as_array)
        .map(|blocks| {
            blocks
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default();
    if text.trim().is_empty() {
        bail!("réponse vide du modèle");
    }
    let mut out = AiReport {
        text,
        model: v
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        input_tokens: v
            .pointer("/usage/input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        output_tokens: v
            .pointer("/usage/output_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    };
    if v.get("stop_reason").and_then(Value::as_str) == Some("max_tokens") {
        out.text
            .push_str("\n\n_(réponse tronquée : limite de longueur atteinte)_");
    }
    Ok(out)
}

impl AiProvider for AnthropicProvider {
    fn analyze(&self, system_prompt: &str, context: &str) -> Result<AiReport> {
        let resp = self
            .client
            .post(API_URL)
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", API_VERSION)
            .header("anthropic-beta", FALLBACK_BETA)
            .header("content-type", "application/json")
            .json(&self.request_body(system_prompt, context))
            .send()
            .context("connexion à l'API Anthropic")?;
        let status = resp.status();
        let body: Value = resp.json().context("réponse JSON invalide")?;
        if !status.is_success() {
            let msg = body
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or("erreur inconnue");
            bail!("API Anthropic {status} : {msg}");
        }
        parse_response(&body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_text_blocks_and_usage() {
        let v = json!({
            "model": "claude-opus-5-5",
            "stop_reason": "end_turn",
            "content": [
                {"type": "thinking", "thinking": ""},
                {"type": "text", "text": "## Identification\n"},
                {"type": "text", "text": "Serveur web."}
            ],
            "usage": {"input_tokens": 1200, "output_tokens": 300}
        });
        let r = parse_response(&v).unwrap();
        assert_eq!(r.text, "## Identification\nServeur web.");
        assert_eq!((r.input_tokens, r.output_tokens), (1200, 300));
    }

    #[test]
    fn refusal_is_an_error() {
        let v = json!({
            "stop_reason": "refusal",
            "stop_details": {"type": "refusal", "category": "cyber", "explanation": "non"},
            "content": []
        });
        assert!(
            parse_response(&v)
                .unwrap_err()
                .to_string()
                .contains("décliné")
        );
    }

    #[test]
    fn request_uses_adaptive_thinking_and_fallbacks() {
        let p = AnthropicProvider {
            api_key: "x".into(),
            model: "claude-opus-5-5".into(),
            effort: "high".into(),
            client: reqwest::blocking::Client::new(),
        };
        let b = p.request_body("sys", "ctx");
        assert_eq!(b["thinking"]["type"], "adaptive");
        assert_eq!(b["output_config"]["effort"], "high");
        assert_eq!(b["fallbacks"], "default");
        assert_eq!(b["messages"][0]["content"], "ctx");
    }
}
