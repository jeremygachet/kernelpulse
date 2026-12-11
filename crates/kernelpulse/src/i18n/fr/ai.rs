//! Owned by T02b; extended by T16.
//!
//! French catalog, domain `ai`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("ai.copy", "Copier le rapport"),
    ("ai.dossier", "Dossier transmis au modèle"),
    (
        "ai.error.cli_failed",
        "La commande Claude Code a échoué : {detail}",
    ),
    (
        "ai.error.invalid_key",
        "Le fournisseur a refusé la clé API. Vérifiez-la dans Paramètres, Analyse IA.",
    ),
    (
        "ai.error.malformed",
        "Le fournisseur a renvoyé une réponse inattendue : {detail}",
    ),
    ("ai.error.network", "Erreur réseau : {detail}"),
    (
        "ai.error.no_key",
        "Aucune clé API n'est disponible pour ce fournisseur. Ajoutez-en une dans Paramètres, Analyse IA.",
    ),
    (
        "ai.error.not_installed",
        "Claude Code n'est pas installé (la commande claude est introuvable).",
    ),
    (
        "ai.error.rate_limited",
        "La limite de requêtes du fournisseur est atteinte. Réessayez dans un instant.",
    ),
    (
        "ai.error.refused",
        "Le fournisseur a refusé la requête : {detail}",
    ),
    (
        "ai.error.timeout",
        "Le fournisseur n'a pas répondu à temps.",
    ),
    ("ai.failed", "Échec de l'analyse : {error}"),
    ("ai.gone", "Le processus {pid} n'existe plus."),
    (
        "ai.intro",
        "Fournisseur : {provider}. Rien n'est envoyé sans votre clic : le dossier transmis est affiché ci-dessous, secrets de la ligne de commande et noms d'utilisateur masqués.",
    ),
    ("ai.model_default", "par défaut"),
    (
        "ai.no_cli",
        "Claude Code n'est pas installé. Installez-le ou choisissez un autre fournisseur dans Paramètres, Analyse IA.",
    ),
    (
        "ai.no_key",
        "Aucune clé API n'est disponible pour ce fournisseur. Ajoutez-en une dans Paramètres, Analyse IA.",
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
    ("ai.send", "Envoyer pour analyse"),
    (
        "ai.send_disabled",
        "Préparez d'abord le dossier, et configurez le fournisseur dans Paramètres, Analyse IA.",
    ),
    ("ai.target", "Cible : {label}"),
    ("ai.thread_stopped", "le thread d'analyse s'est arrêté"),
    ("ai.title", "Analyse IA d'un processus"),
];
