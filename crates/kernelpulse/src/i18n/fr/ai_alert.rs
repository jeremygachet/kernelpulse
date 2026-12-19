//! French catalog, domain `ai_alert`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("ai_alert.explain", "Expliquer cette alerte"),
    (
        "ai_alert.explain_hint",
        "Explique cette alerte à partir de l'historique, même si le programme ne tourne plus. Rien n'est envoyé avant que vous ne le décidiez.",
    ),
    ("ai_alert.label", "Alerte : {kind} sur {name}"),
];
