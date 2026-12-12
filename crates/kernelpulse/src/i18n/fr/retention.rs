//! Owned by T14.
//!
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
    ("retention.purge_failed", "Échec de la purge : {error}"),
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
        "Paramètres enregistrés, mais le processus qui écrit l'historique n'a pas pu être prévenu : {error}",
    ),
    ("retention.system", "Mesures du système"),
    ("retention.tier.hour", "Par heure (conservé)"),
    ("retention.tier.minute", "Par minute (conservé)"),
    ("retention.tier.raw", "Échantillons bruts (conservé)"),
    ("retention.title", "Conservation de l'historique"),
    ("retention.unit.days", " jours"),
    ("retention.unit.hours", " h"),
];
