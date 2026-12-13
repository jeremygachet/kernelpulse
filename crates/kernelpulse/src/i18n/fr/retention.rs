//! French catalog, domain `retention`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("retention.anomalies", "Anomalies (jours)"),
    ("retention.confirm.cancel", "Annuler"),
    ("retention.confirm.ok", "Purger"),
    (
        "retention.confirm.text",
        "Les données plus anciennes que les durées de conservation vont être supprimées maintenant, ainsi que les plus anciennes si l'historique dépasse son plafond. Cette action est irréversible.",
    ),
    ("retention.confirm.title", "Purger l'historique ?"),
    ("retention.current", "Taille actuelle : {size}"),
    (
        "retention.current_unknown",
        "Taille actuelle : pas encore de fichier d'historique",
    ),
    (
        "retention.estimate",
        "Taille estimée une fois plein : {size}",
    ),
    (
        "retention.estimate_capped",
        "Au-dessus du plafond : les données les plus anciennes seront supprimées en premier.",
    ),
    ("retention.events", "Événements (jours)"),
    ("retention.flush.copy_path", "Copier le chemin du dossier"),
    (
        "retention.flush.estimate",
        "Écritures estimées : ~{size}/jour",
    ),
    (
        "retention.flush.failed",
        "Écriture impossible : {error}. Nouvel essai automatique. Vous pouvez aussi utiliser Écrire maintenant. Si cela continue, libérez de l'espace disque. {dropped} mesures abandonnées.",
    ),
    (
        "retention.flush.help",
        "Les mesures sont gardées en mémoire puis écrites d'un coup toutes les {delay}. Plus le délai est long, moins le disque travaille. En cas de plantage, jusqu'à {delay} d'historique peuvent être perdues.",
    ),
    (
        "retention.flush.intro",
        "Fréquence d'écriture de l'historique sur le disque.",
    ),
    (
        "retention.flush.link",
        "Régler la fréquence d'écriture sur disque",
    ),
    ("retention.flush.minutes", "Délai d'écriture (minutes)"),
    (
        "retention.flush.no_collector",
        "Le collecteur n'est pas lancé : rien n'est enregistré",
    ),
    ("retention.flush.nothing", "Rien à écrire"),
    ("retention.flush.path_copied", "Chemin copié"),
    (
        "retention.flush.pending",
        "{count} mesures en attente, prochaine écriture vers {time}",
    ),
    ("retention.flush.preset.balanced", "Équilibré"),
    ("retention.flush.preset.custom", "Personnalisé"),
    ("retention.flush.preset.realtime", "Temps réel"),
    ("retention.flush.preset.saver", "Économe disque"),
    ("retention.flush.title", "Écriture sur disque"),
    ("retention.flush.unit.min", " min"),
    (
        "retention.flush.write_error",
        "Écriture impossible : {error}",
    ),
    ("retention.flush.write_now", "Écrire maintenant"),
    ("retention.flush.writing", "Écriture…"),
    (
        "retention.flush.written",
        "Écrit à {time} ({count} mesures)",
    ),
    (
        "retention.intro",
        "Durée de conservation de l'historique. Des durées courtes gardent le fichier petit et l'outil léger.",
    ),
    ("retention.max_db", "Plafond de taille (Mo)"),
    ("retention.preset", "Préréglage"),
    ("retention.preset.custom", "Personnalisé"),
    ("retention.preset.light", "Léger"),
    ("retention.preset.long_term", "Long terme"),
    ("retention.preset.standard", "Standard"),
    ("retention.process", "Mesures par processus"),
    ("retention.purge", "Purger maintenant"),
    (
        "retention.purge_failed",
        "Échec de la purge : {error} Vérifiez que le fichier d'historique n'est pas utilisé par un autre programme et que le disque n'est pas plein, puis réessayez.",
    ),
    (
        "retention.purge_hint",
        "Applique tout de suite les durées enregistrées et le plafond de taille.",
    ),
    (
        "retention.purged",
        "Purge terminée : {rows} lignes supprimées, l'historique fait maintenant {size}",
    ),
    ("retention.purging", "Purge en cours…"),
    (
        "retention.reload_failed",
        "Paramètres enregistrés, mais le processus qui écrit l'historique n'a pas pu être prévenu : {error} Relancez le collecteur pour qu'il prenne en compte les nouveaux réglages.",
    ),
    ("retention.system", "Mesures du système"),
    ("retention.tier.hour", "Par heure (conservé)"),
    ("retention.tier.minute", "Par minute (conservé)"),
    ("retention.tier.raw", "Échantillons bruts (conservé)"),
    ("retention.title", "Conservation de l'historique"),
    ("retention.unit.days", " jours"),
    ("retention.unit.hours", " h"),
];
