//! French catalog, domain `timeline`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("timeline.caused_by", "causé par {app} ({pct})"),
    (
        "timeline.chart",
        "Ligne de temps (processeur, mémoire, disque ; réseau pas encore enregistré)",
    ),
    (
        "timeline.empty.command",
        "Pour le lancer avec votre session, copiez cette commande et exécutez-la dans un terminal :",
    ),
    ("timeline.empty.copy", "Copier la commande"),
    (
        "timeline.empty.start",
        "Pour le lancer, le bouton « Démarrer le collecteur » est en haut de la fenêtre.",
    ),
    (
        "timeline.empty.title",
        "Pas encore d'historique : le collecteur n'est pas lancé.",
    ),
    (
        "timeline.idle_legend",
        "Bandes d'absence : pas encore enregistrées",
    ),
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
    ("timeline.simple_title", "Ligne de temps"),
    ("timeline.tooltip.value", "{metric} : {value}"),
];
