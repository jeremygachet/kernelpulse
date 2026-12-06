//! Analyse IA d'un processus.
//!
//! 1. [`context::build`] assemble un dossier texte (identité, commande expurgée, historique,
//!    anomalies) — l'utilisateur le voit avant tout envoi.
//! 2. Un [`AiProvider`] l'envoie au modèle et renvoie un diagnostic en Markdown.

pub mod anthropic;
pub mod context;
pub mod redact;

use anyhow::Result;

pub trait AiProvider: Send + Sync {
    fn analyze(&self, system_prompt: &str, context: &str) -> Result<AiReport>;
}

#[derive(Debug, Clone)]
pub struct AiReport {
    pub text: String,
    pub model: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

pub const SYSTEM_PROMPT: &str = "\
Tu es un expert en administration système Linux et Windows, en performance et en sécurité.
On te fournit le dossier d'un processus observé par un gestionnaire de processus : identité,
ligne de commande (les secrets ont été masqués), arborescence, métriques historiques et anomalies
détectées par des heuristiques.

Rédige en français, en Markdown, un diagnostic concis avec ces sections :
1. **Identification** — ce qu'est probablement ce programme et son rôle (éditeur, paquet, service).
2. **Diagnostic** — le comportement observé est-il normal pour ce programme ? Explique les anomalies
   et leurs causes plausibles en t'appuyant sur les chiffres fournis.
3. **Risques** — stabilité, performance et sécurité (indices de logiciel indésirable : emplacement
   inhabituel, nom imitant un binaire système, parent inattendu, etc.). Dis clairement quand rien
   d'inquiétant n'apparaît.
4. **Actions recommandées** — par ordre de priorité, avec les commandes concrètes adaptées au
   système d'exploitation indiqué.

Distingue ce que les données montrent de ce que tu supposes. Si les données sont insuffisantes
pour conclure, dis-le et indique quelles informations supplémentaires collecter.";

/// Fournisseur configuré par défaut (clé lue dans l'environnement).
pub fn default_provider(model: &str, effort: &str) -> Result<Box<dyn AiProvider>> {
    Ok(Box::new(anthropic::AnthropicProvider::from_env(
        model, effort,
    )?))
}
