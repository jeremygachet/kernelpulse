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
