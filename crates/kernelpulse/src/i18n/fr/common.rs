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
    ("common.confirm.affected", "Processus concernés : {n}"),
    ("common.confirm.cancel", "Annuler"),
    (
        "common.confirm.title_group",
        "{verb} toutes les instances de {name} ?",
    ),
    ("common.confirm.title_single", "{verb} {name} ?"),
    (
        "common.confirm.title_tree",
        "{verb} {name} et ses enfants ?",
    ),
    (
        "common.confirm.type_name",
        "Saisissez le nom exact du processus pour confirmer :",
    ),
    (
        "common.confirm.windows_note",
        "Sous Windows, « Terminer » et « Tuer » arrêtent tous deux le processus immédiatement.",
    ),
    ("common.error.failed", "L'action a échoué : {detail}"),
    (
        "common.error.needs_name",
        "Saisissez le nom exact du processus pour confirmer.",
    ),
    (
        "common.error.permission_denied",
        "Permission refusée : processus d'un autre utilisateur.",
    ),
    (
        "common.error.pid_reused",
        "Le processus a changé depuis son affichage (son numéro appartient maintenant à un autre programme). Rien n'a été envoyé.",
    ),
    ("common.error.process_gone", "Le processus n'existe plus."),
    (
        "common.error.unsupported",
        "Cette action n'est pas disponible sur ce système.",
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
    (
        "common.menu.kill_group",
        "Tuer toutes les instances de {name}",
    ),
    ("common.menu.kill_tree", "Tuer le processus et ses enfants"),
    (
        "common.menu.terminate_group",
        "Terminer toutes les instances de {name}",
    ),
    (
        "common.menu.terminate_tree",
        "Terminer le processus et ses enfants",
    ),
    ("common.pause", "Pause"),
    ("common.pause_tooltip", "Geler l'affichage (htop : Z)"),
    ("common.percent", "{n} %"),
    (
        "common.priority_tooltip",
        "Priorité (nice), lue seulement pour les lignes à l'écran. Les lignes pas encore lues sont triées en dernier.",
    ),
    (
        "common.protection.reason.ancestor",
        "Ce programme a lancé KernelPulse (terminal ou session) : l'arrêter ferme aussi KernelPulse.",
    ),
    (
        "common.protection.reason.own",
        "KernelPulse lui-même : l'arrêter ferme cette fenêtre ou l'enregistrement de l'historique.",
    ),
    (
        "common.protection.reason.system",
        "Processus essentiel du système : l'arrêter peut geler ou éteindre la machine.",
    ),
    (
        "common.result.partial",
        "{failed} processus sur {total} n'ont pas pu être atteints : {error}",
    ),
    (
        "common.result.sent_many",
        "{verb} : demande envoyée à {n} processus.",
    ),
    (
        "common.result.sent_one",
        "{verb} : demande envoyée à {name}.",
    ),
    ("common.resume", "Reprendre"),
    ("common.seconds", "{n} s"),
    ("common.tab.ai", "Analyse IA"),
    ("common.tab.history", "Historique"),
    ("common.tab.problems", "Problèmes"),
    ("common.tab.problems_count", "Problèmes ({n})"),
    ("common.tab.processes", "Processus"),
    ("common.tab.settings", "Paramètres"),
    ("common.verb.hangup", "Recharger"),
    ("common.verb.interrupt", "Interrompre"),
    ("common.verb.kill", "Tuer"),
    ("common.verb.resume", "Reprendre"),
    ("common.verb.suspend", "Suspendre"),
    ("common.verb.terminate", "Terminer"),
];
