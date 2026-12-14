//! French catalog, domain `problems`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("problems.analyze", "Analyser (IA)"),
    ("problems.col.anomaly", "Anomalie"),
    ("problems.col.detail", "Détail"),
    ("problems.col.pid", "PID"),
    ("problems.col.program", "Programme"),
    ("problems.col.severity", "Gravité"),
    ("problems.col.since", "Depuis"),
    (
        "problems.detail.impersonation",
        "porte le nom de {name} mais ne s'exécute pas depuis son emplacement habituel ou n'est pas signé par son éditeur habituel",
    ),
    (
        "problems.detail.new_application",
        "première fois que ce programme est vu sur cet ordinateur",
    ),
    (
        "problems.detail.new_application_unsigned",
        "première fois que ce programme est vu sur cet ordinateur ; il ne porte aucune signature valide et aucun gestionnaire de paquets ne le fournit",
    ),
    ("problems.episodes.many", "{n} épisodes"),
    ("problems.episodes.one", "1 épisode"),
    (
        "problems.group.span",
        "Première détection {first}, dernière détection {last}",
    ),
    ("problems.ignore", "Ignorer…"),
    (
        "problems.ignore.all_kinds",
        "Ignorer toutes les anomalies de ce programme, sauf les alertes d'usurpation de nom",
    ),
    (
        "problems.ignore.failed",
        "Impossible d'ignorer ce programme : {error} Vérifiez que le fichier des réglages est accessible en écriture (espace disque, droits d'accès), puis réessayez.",
    ),
    (
        "problems.ignore.no_path",
        "Le chemin de ce programme est inconnu : il s'est peut-être terminé, ou les droits sont insuffisants.",
    ),
    (
        "problems.ignore.this_kind",
        "Ignorer ce type d'anomalie pour ce programme",
    ),
    (
        "problems.ignored.all_kinds",
        "toute anomalie sauf l'usurpation",
    ),
    ("problems.ignored.bound_publisher", "signé par {publisher}"),
    (
        "problems.ignored.bound_sha256",
        "ce fichier exact (SHA-256 {hash}…)",
    ),
    ("problems.ignored.remove", "Ne plus ignorer"),
    ("problems.ignored.title", "Programmes ignorés"),
    ("problems.info.hide", "Masquer les infos ({n})"),
    ("problems.info.show", "Afficher les infos ({n})"),
    ("problems.kind.crash_loop", "Boucle de crash / redémarrage"),
    ("problems.kind.fork_bomb", "Explosion de processus enfants"),
    (
        "problems.kind.impersonation",
        "Usurpation d'identité probable",
    ),
    ("problems.kind.io_storm", "Tempête d'I/O disque"),
    ("problems.kind.memory_hog", "Mémoire excessive"),
    ("problems.kind.memory_leak", "Fuite mémoire probable"),
    ("problems.kind.new_application", "Nouvelle application"),
    ("problems.kind.stuck_io", "Bloqué en I/O"),
    ("problems.kind.sustained_cpu", "CPU soutenu"),
    ("problems.kind.zombie", "Zombie"),
    ("problems.none", "Aucun problème détecté."),
    (
        "problems.none_reminder",
        "Cela ne veut pas dire que votre ordinateur est sûr : KernelPulse n'est pas un antivirus. Gardez le vôtre activé.",
    ),
    (
        "problems.none_serious",
        "Aucune alerte d'attention ou critique. Les alertes d'information sont masquées.",
    ),
    (
        "problems.rules",
        "Règles : CPU soutenu, mémoire excessive, fuite mémoire (régression linéaire), zombie, blocage I/O, tempête d'I/O, boucle de crash, explosion d'enfants. Seuils réglables dans Paramètres.",
    ),
    ("problems.severity.critical", "Critique"),
    ("problems.severity.info", "Info"),
    ("problems.severity.warning", "Attention"),
    (
        "problems.title",
        "Processus problématiques (détection en temps réel)",
    ),
    ("problems.view", "Voir"),
];
