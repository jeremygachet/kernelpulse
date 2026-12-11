//! Owned by T30.
//!
//! French catalog, domain `timeline`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("timeline.caused_by", "causé par {app} ({pct})"),
    (
        "timeline.chart",
        "Ligne de temps (processeur, mémoire, disque, réseau)",
    ),
    ("timeline.idle_legend", "Hachuré : utilisateur absent"),
    (
        "timeline.idle_unavailable",
        "Les périodes d'absence ne sont pas détectées sur ce système",
    ),
    ("timeline.metric.cpu", "Processeur"),
    ("timeline.metric.disk", "Disque"),
    ("timeline.metric.memory", "Mémoire"),
    ("timeline.metric.network", "Réseau"),
    ("timeline.no_data", "Aucune donnée enregistrée"),
    ("timeline.reset_zoom", "Réinitialiser le zoom"),
    ("timeline.selected_instant", "Sélection : {time}"),
    ("timeline.selected_range", "Sélection : de {from} à {to}"),
    ("timeline.tooltip.value", "{metric} : {value}"),
];
