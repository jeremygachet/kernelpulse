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
    (
        "insights.triage.header.many",
        "{n} alertes abaissées en information : dans la plage habituelle de leur programme",
    ),
    (
        "insights.triage.header.one",
        "1 alerte abaissée en information : dans la plage habituelle de son programme",
    ),
    ("insights.unknown", "Pas assez d'historique pour le dire"),
    ("insights.usual.days.many", "{n} jours"),
    ("insights.usual.days.one", "1 jour"),
    (
        "insights.usual.hint",
        "Calculé à partir de l'historique de ce PC seulement. L'historique garde les plus gros consommateurs de chaque période (par défaut les 30 du processeur et les 30 de la mémoire) : les minutes comptées ici sont celles où ce programme en faisait partie, donc la plage décrit le programme quand il est parmi les plus gourmands. Il faut au moins 240 de ces minutes.",
    ),
    (
        "insights.usual.line",
        "Habituel : processeur {cpu_from} à {cpu_to} % d'un cœur, mémoire {mem_from} à {mem_to}, sur {days}",
    ),
    (
        "insights.usual.unknown",
        "Habituel : pas assez d'historique",
    ),
    (
        "insights.within_usual",
        "Dans la plage habituelle du programme",
    ),
];
