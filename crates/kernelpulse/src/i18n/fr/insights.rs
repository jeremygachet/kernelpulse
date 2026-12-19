//! French catalog, domain `insights`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    (
        "insights.above",
        "Au-dessus de la plage habituelle du programme",
    ),
    (
        "insights.far_above",
        "Très au-dessus de la plage habituelle du programme",
    ),
    ("insights.incident.alerts.many", "{n} alertes"),
    ("insights.incident.alerts.one", "1 alerte"),
    (
        "insights.incident.cause",
        "probablement relancé par {parent}",
    ),
    (
        "insights.incident.not_listed",
        "{n} autres alertes de cet incident ne sont pas listées ici",
    ),
    ("insights.incidents.by_incident", "Par incident"),
    ("insights.incidents.by_program", "Par programme"),
    (
        "insights.incidents.count",
        "{alerts} alertes en {incidents} incidents",
    ),
    ("insights.incidents.count.one", "1 alerte en 1 incident"),
    (
        "insights.incidents.count.one_incident",
        "{alerts} alertes en 1 incident",
    ),
    (
        "insights.incidents.error",
        "L'historique n'a pas pu être lu : {error}",
    ),
    ("insights.incidents.loading", "Lecture de l'historique..."),
    (
        "insights.incidents.none",
        "Aucune alerte dans les dernières 24 heures.",
    ),
    (
        "insights.incidents.period",
        "Dernières 24 heures. Les alertes d'un même programme, ou de programmes lancés par le même parent, espacées de moins de 10 minutes forment un incident. La cause est une piste tirée de l'historique, pas un verdict.",
    ),
    (
        "insights.incidents.truncated",
        "Seuls les {n} incidents les plus récents sont listés.",
    ),
    ("insights.unknown", "Pas assez d'historique pour le dire"),
    (
        "insights.within_usual",
        "Dans la plage habituelle du programme",
    ),
];
