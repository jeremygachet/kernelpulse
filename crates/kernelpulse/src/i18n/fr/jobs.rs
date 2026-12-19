//! French catalog, domain `jobs`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    (
        "jobs.kind.baseline_refresh",
        "Mise à jour des plages habituelles",
    ),
    ("jobs.kind.history_scan", "Analyse de l'historique"),
    ("jobs.kind.scheduled_analysis", "Analyse IA planifiée"),
    ("jobs.state.cancelled", "Annulée"),
    ("jobs.state.done", "Terminée"),
    ("jobs.state.failed", "Échouée"),
    ("jobs.state.running", "En cours"),
    ("jobs.state.scheduled", "Planifiée"),
    ("jobs.state.suspended", "Suspendue"),
    ("jobs.state.waiting", "En attente"),
    ("jobs.wait.not_idle", "Le PC est utilisé"),
    ("jobs.wait.not_yet", "L'heure n'est pas encore venue"),
    ("jobs.wait.on_battery", "Le PC est sur batterie"),
];
