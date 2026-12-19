//! French catalog, domain `period`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("period.axis.days", "{n} j"),
    ("period.axis.hours", "{n} h"),
    ("period.back_to_now", "Revenir à maintenant"),
    ("period.custom", "Personnalisée"),
    ("period.day", "1 jour"),
    (
        "period.detail_hint",
        "Les mesures les plus anciennes de cette fenêtre sont gardées sous forme de moyennes : un pic bref peut y être aplati. Les réglages de rétention disent combien de temps chaque niveau de détail est gardé.",
    ),
    ("period.five_minutes", "5 min"),
    ("period.fourteen_days", "14 jours"),
    ("period.hour", "1 h"),
    ("period.list", "Période affichée"),
    ("period.now", "maintenant"),
    ("period.open_retention", "Ouvrir les réglages"),
    ("period.overview", "Fenêtre affichée : {window}"),
    (
        "period.overview_hint",
        "Faites glisser la fenêtre pour la déplacer, ou l'un de ses bords pour la redimensionner. Au clavier : gauche et droite la déplacent, Page précédente et Page suivante la déplacent de sa longueur, haut et bas la redimensionnent, Début va au début de l'historique affiché et Fin revient à maintenant.",
    ),
    ("period.per_hour", "moyennes par heure"),
    ("period.per_minute", "moyennes par minute"),
    (
        "period.programs_kept_one",
        "Les programmes ne sont conservés que 1 jour : la courbe du disque et tout ce qui concerne un programme sont vides avant.",
    ),
    (
        "period.programs_kept_other",
        "Les programmes ne sont conservés que {n} jours : la courbe du disque et tout ce qui concerne un programme sont vides avant.",
    ),
    (
        "period.read_error",
        "Impossible de lire l'historique : {error}",
    ),
    ("period.reading", "Lecture de l'historique…"),
    ("period.thirty_days", "30 jours"),
    ("period.three_days", "3 jours"),
    ("period.three_hours", "3 h"),
    (
        "period.too_long",
        "Plus longue que l'historique gardé ({n} j, voir Rétention dans les réglages).",
    ),
    ("period.window", "{from} à {to}"),
];
