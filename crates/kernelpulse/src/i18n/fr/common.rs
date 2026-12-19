//! French catalog, domain `common`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    (
        "common.banner.autostart_advice",
        "Pour lancer le collecteur avec votre session, exécutez kernelpulse-collector --install-autostart dans un terminal.",
    ),
    (
        "common.banner.collector_absent",
        "Collecteur absent : historique non enregistré.",
    ),
    (
        "common.banner.collector_rejected",
        "Collecteur refusé : programme inattendu. Mode local sans historique. Un autre programme répond à la place du collecteur : fermez-le, ou réinstallez KernelPulse depuis sa page officielle, puis relancez KernelPulse.",
    ),
    (
        "common.banner.last_record",
        "Dernier enregistrement : {time}.",
    ),
    (
        "common.banner.may_stop_with_parent",
        "Le collecteur peut s'arrêter quand le programme qui a ouvert KernelPulse (un terminal, par exemple) est fermé. Si l'historique s'arrête, cliquez de nouveau sur « Démarrer le collecteur ».",
    ),
    ("common.banner.start", "Démarrer le collecteur"),
    (
        "common.banner.start_exited",
        "Le collecteur a été lancé mais s'est arrêté aussitôt (code {code}).",
    ),
    (
        "common.banner.start_failed",
        "Le collecteur n'a pas pu être lancé : {detail}.",
    ),
    (
        "common.banner.start_missing",
        "Le collecteur est introuvable dans le dossier de KernelPulse.",
    ),
    (
        "common.banner.start_no_answer",
        "Le collecteur a été lancé mais ne répond pas.",
    ),
    ("common.banner.starting", "Démarrage du collecteur\u{2026}"),
    (
        "common.banner.version_mismatch",
        "Le collecteur en cours d'exécution est d'une autre version de KernelPulse : mode local, courbes d'historique issues de la base seule.",
    ),
    ("common.confirm.affected", "Processus concernés : {n}"),
    ("common.confirm.cancel", "Annuler"),
    (
        "common.confirm.title_group",
        "{verb} toutes les instances de {name} ?",
    ),
    (
        "common.confirm.title_group_tree",
        "{verb} {name} et ses {n} sous-processus ?",
    ),
    (
        "common.confirm.title_group_tree_one",
        "{verb} {name} et son sous-processus ?",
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
        "common.confirm.unsaved",
        "Les données non enregistrées seront perdues.",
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
        "Historique indisponible : {error}. Libérez de l'espace disque et vérifiez que le dossier de l'historique est accessible en écriture, puis relancez KernelPulse. La vue en direct continue de fonctionner.",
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
    (
        "common.next.collector_missing",
        "Réinstallez KernelPulse depuis sa page officielle : kernelpulse-collector doit être dans le même dossier que KernelPulse.",
    ),
    (
        "common.next.collector_start_failed",
        "Réessayez. Si l'échec persiste, le fichier collector.log, dans le dossier de l'historique, en donne la cause.",
    ),
    (
        "common.next.collector_version",
        "Redémarrez le collecteur pour que les deux soient de la même version : fermez votre session puis rouvrez-la, ou arrêtez kernelpulse-collector puis relancez-le.",
    ),
    (
        "common.next.disk_full",
        "Libérez de l'espace disque : les mesures attendent en mémoire et sont écrites dès qu'il y a de nouveau de la place.",
    ),
    (
        "common.next.flush_failed",
        "Les mesures restent en mémoire et le collecteur réessaie de lui-même. Si l'échec persiste, vérifiez que le dossier de l'historique est accessible en écriture.",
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
        "{failed} processus sur {total} n'ont pas pu être atteints : {error} Patientez un instant puis réessayez sur les programmes restants : certains se sont peut-être fermés ou appartiennent à un autre utilisateur.",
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
    ("common.tab.diagnostic", "Diagnostic"),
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
