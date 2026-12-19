//! French catalog, domain `history`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("history.close_program", "Fermer la courbe du programme"),
    ("history.col.anomaly", "Anomalie"),
    ("history.col.avg_cpu", "CPU moy."),
    ("history.col.avg_mem", "Mém. moy."),
    ("history.col.date", "Date"),
    ("history.col.detail", "Détail"),
    ("history.col.instances", "Instances"),
    ("history.col.lifetime", "Durée de vie"),
    ("history.col.max_cpu", "CPU max"),
    ("history.col.max_mem", "Mém. max"),
    ("history.col.pid", "PID"),
    ("history.col.program", "Programme"),
    ("history.col.samples", "Échantillons"),
    ("history.col.severity", "Gravité"),
    ("history.col.type", "Type"),
    ("history.database", "Base : {path}"),
    (
        "history.db_only",
        "Courbes issues de la base seule : les mesures que le collecteur n'a pas encore écrites n'y figurent pas.",
    ),
    (
        "history.empty.command",
        "Le collecteur l'enregistre. S'il n'est pas lancé, démarrez-le avec votre session : copiez cette commande et exécutez-la dans un terminal :",
    ),
    ("history.empty.copy", "Copier la commande"),
    (
        "history.empty.start",
        "Pour le lancer, le bouton « Démarrer le collecteur » est en haut de la fenêtre.",
    ),
    ("history.empty.title", "Pas encore d'historique."),
    ("history.event.end", "fin"),
    ("history.event.start", "début"),
    (
        "history.open_error",
        "Impossible d'ouvrir l'historique : {error}",
    ),
    (
        "history.pending_note",
        "Les {n} dernières minutes ne sont pas encore écrites dans la base : les courbes les montrent, les listes ci-dessous non.",
    ),
    (
        "history.program_title",
        "Programme « {name} » (CPU % / mémoire)",
    ),
    ("history.refresh", "Actualiser"),
    ("history.series.memory", "Mémoire"),
    ("history.sub.anomalies", "Anomalies passées ({n})"),
    ("history.sub.consumers", "Plus gros consommateurs"),
    ("history.sub.events", "Démarrages / arrêts ({n})"),
    ("history.system_plot", "Système"),
    ("history.title", "Historique"),
    (
        "history.write_failing",
        "Les mesures ne peuvent pas être écrites : {error}. {next}",
    ),
];
