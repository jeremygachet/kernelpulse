//! Owned by T02b; extended by T16.
//!
//! French catalog, domain `settings`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("settings.ai", "Analyse IA"),
    ("settings.ai_effort", "Effort de raisonnement"),
    (
        "settings.ai_key_note",
        "La clé API est lue dans la variable d'environnement ANTHROPIC_API_KEY (jamais enregistrée sur disque).",
    ),
    ("settings.ai_model", "Modèle Claude"),
    ("settings.appearance", "Apparence"),
    ("settings.collect", "Collecte et historique"),
    ("settings.cpu_pct", "CPU soutenu (% d'un cœur)"),
    (
        "settings.crash_count",
        "Boucle de crash : terminaisons rapides",
    ),
    ("settings.crash_window", "… dans une fenêtre de (s)"),
    ("settings.for_at_least", "… pendant au moins (s)"),
    ("settings.io_rate", "Tempête d'I/O : débit (Mio/s)"),
    ("settings.language", "Langue"),
    ("settings.language.auto", "Automatique (système)"),
    ("settings.language.en", "English"),
    ("settings.language.fr", "Français"),
    (
        "settings.leak_growth",
        "Fuite mémoire : croissance minimale (Mio/min)",
    ),
    (
        "settings.leak_window",
        "Fuite mémoire : fenêtre d'observation (s)",
    ),
    ("settings.max_children", "Enfants directs maximum"),
    ("settings.mem_crit", "Mémoire : critique (part de la RAM)"),
    (
        "settings.mem_warn",
        "Mémoire : avertissement (part de la RAM)",
    ),
    ("settings.memory_window", "Fenêtre en mémoire (graphes, s)"),
    (
        "settings.persist_every",
        "Écriture de l'historique toutes les (s)",
    ),
    (
        "settings.persist_top",
        "Processus enregistrés par échantillon (top CPU + top mémoire)",
    ),
    ("settings.refresh", "Rafraîchissement (ms)"),
    ("settings.reset", "Valeurs par défaut"),
    ("settings.retention", "Rétention (jours)"),
    ("settings.save", "Appliquer et enregistrer"),
    (
        "settings.save_failed",
        "Enregistrement impossible : {error}",
    ),
    ("settings.saved", "Paramètres enregistrés"),
    ("settings.stuck", "Zombie / bloqué I/O après (s)"),
    ("settings.text_size", "Taille du texte"),
    ("settings.theme", "Thème"),
    ("settings.theme.dark", "Sombre"),
    ("settings.theme.light", "Clair"),
    ("settings.theme.system", "Système"),
    ("settings.thresholds", "Seuils de détection"),
];
