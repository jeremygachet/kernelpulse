//! Owned by T02b.
//!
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
    ("history.event.end", "fin"),
    ("history.event.start", "début"),
    (
        "history.open_error",
        "Impossible d'ouvrir l'historique : {error}",
    ),
    ("history.period.day", "24 h"),
    ("history.period.hour", "1 h"),
    ("history.period.six_hours", "6 h"),
    ("history.period.week", "7 j"),
    (
        "history.program_title",
        "Programme « {name} » (CPU % / mémoire)",
    ),
    ("history.refresh", "Actualiser"),
    ("history.series.memory", "Mémoire"),
    ("history.sub.anomalies", "Anomalies passées ({n})"),
    ("history.sub.consumers", "Plus gros consommateurs"),
    ("history.sub.events", "Démarrages / arrêts ({n})"),
    ("history.system_plot", "Système (axe horizontal en minutes)"),
    ("history.title", "Historique"),
];
