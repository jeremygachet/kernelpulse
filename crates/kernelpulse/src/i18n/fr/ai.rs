//! Owned by T02b; extended by T16.
//!
//! French catalog, domain `ai`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("ai.copy", "Copier le rapport"),
    ("ai.dossier", "Dossier transmis au modèle"),
    ("ai.failed", "Échec de l'analyse : {error}"),
    ("ai.gone", "Le processus {pid} n'existe plus."),
    (
        "ai.intro",
        "Modèle : {model} (effort {effort}). Rien n'est envoyé sans votre clic : le dossier transmis est affiché ci-dessous, secrets de la ligne de commande et noms d'utilisateur masqués.",
    ),
    (
        "ai.no_key",
        "Définissez la variable d'environnement ANTHROPIC_API_KEY puis relancez l'application pour activer l'analyse.",
    ),
    (
        "ai.pick",
        "Choisissez un processus : clic droit dans la table puis « Analyser avec l'IA », ou bouton du panneau de détail.",
    ),
    ("ai.prepare", "Préparer / rafraîchir le dossier"),
    ("ai.question", "Question (facultatif) :"),
    (
        "ai.question_hint",
        "ex. Pourquoi consomme-t-il autant de mémoire depuis ce matin ?",
    ),
    (
        "ai.report",
        "Rapport pour {who} — {model} — {input} jetons en entrée / {output} en sortie",
    ),
    ("ai.running", "Analyse en cours… {n} s"),
    ("ai.send", "Envoyer à Claude"),
    (
        "ai.send_disabled",
        "Préparez d'abord le dossier (et configurez la clé API).",
    ),
    ("ai.target", "Cible : {label}"),
    ("ai.thread_stopped", "le thread d'analyse s'est arrêté"),
    ("ai.title", "Analyse IA d'un processus"),
];
