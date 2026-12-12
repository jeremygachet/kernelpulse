//! Owned by T31.
//!
//! French catalog, domain `simple`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("simple.about.button", "À propos"),
    (
        "simple.about.license",
        "Logiciel libre distribué sous licence Apache-2.0.",
    ),
    ("simple.about.title", "À propos de KernelPulse"),
    ("simple.about.version", "Version {version}"),
    ("simple.alerts.ignore", "Ignorer à l'avenir"),
    (
        "simple.alerts.ignore_failed",
        "Impossible d'ignorer ce programme : {error}",
    ),
    (
        "simple.alerts.ignore_no_path",
        "L'emplacement de ce programme est inconnu",
    ),
    ("simple.alerts.none", "Rien ne demande votre attention"),
    ("simple.alerts.title", "Alertes"),
    ("simple.apps.instances_one", "1 processus"),
    ("simple.apps.instances_other", "{n} processus"),
    ("simple.apps.title", "Applications"),
    ("simple.apps.unknown_publisher", "Éditeur inconnu"),
    ("simple.badge.packaged", "Via paquet"),
    ("simple.badge.unknown", "Inconnu"),
    ("simple.badge.unsigned", "Non signé"),
    ("simple.badge.verified", "Vérifié"),
    ("simple.card.close", "Fermer"),
    ("simple.card.cpu", "Processeur : {pct}"),
    ("simple.card.dismiss", "Fermer les détails"),
    ("simple.card.explain", "Expliquer avec l'IA"),
    ("simple.card.memory", "Mémoire : {size}"),
    (
        "simple.card.mixed_files",
        "Ces processus s'exécutent depuis des fichiers différents : aucun éditeur n'est affiché.",
    ),
    ("simple.card.path", "Emplacement : {path}"),
    ("simple.card.publisher", "Éditeur : {publisher}"),
    ("simple.impact.high", "Élevé"),
    ("simple.impact.low", "Faible"),
    ("simple.impact.medium", "Moyen"),
    ("simple.mode.advanced", "Avancé"),
    ("simple.mode.simple", "Simple"),
    (
        "simple.mode.tooltip",
        "Passer de la vue simple à la vue avancée",
    ),
    ("simple.notice.close", "Compris"),
    ("simple.tab.home", "Accueil"),
];
