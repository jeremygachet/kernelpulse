//! Owned by T02b; extended by T13, T17 and T22b.
//!
//! French catalog, domain `common`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    (
        "common.banner.collector_absent",
        "Collecteur absent : historique non enregistré.",
    ),
    (
        "common.banner.collector_rejected",
        "Collecteur refusé : programme inattendu. Mode local sans historique.",
    ),
    (
        "common.history_unavailable",
        "Historique indisponible : {error}",
    ),
    ("common.key.delete", "Suppr"),
    ("common.key.kill", "Tuer"),
    ("common.key.reverse_sort", "Inverser tri"),
    ("common.key.search", "Rechercher"),
    ("common.key.terminate", "Terminer"),
    ("common.key.tree", "Arbre"),
    ("common.lang.en", "EN"),
    ("common.lang.fr", "FR"),
    ("common.lang.tooltip", "Langue de l'interface"),
    ("common.pause", "Pause"),
    ("common.pause_tooltip", "Geler l'affichage (htop : Z)"),
    ("common.percent", "{n} %"),
    (
        "common.priority_tooltip",
        "Priorité (nice), lue seulement pour les lignes à l'écran. Les lignes pas encore lues sont triées en dernier.",
    ),
    ("common.resume", "Reprendre"),
    ("common.seconds", "{n} s"),
    ("common.tab.ai", "Analyse IA"),
    ("common.tab.history", "Historique"),
    ("common.tab.problems", "Problèmes"),
    ("common.tab.problems_count", "Problèmes ({n})"),
    ("common.tab.processes", "Processus"),
    ("common.tab.settings", "Paramètres"),
];
