//! Owned by T02b.
//!
//! French catalog, domain `safety`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    (
        "safety.ai_warning",
        "L'IA peut se tromper — ne désactivez jamais une protection sur la seule foi de cette analyse.",
    ),
    (
        "safety.footer",
        "Outil de diagnostic — ne remplace pas un antivirus",
    ),
    (
        "safety.notice.body",
        "KernelPulse n'est pas un antivirus. Il observe l'activité de votre ordinateur et vous aide à la comprendre, mais il ne détecte pas, ne bloque pas et ne supprime pas les logiciels malveillants. Gardez votre antivirus activé.",
    ),
    ("safety.notice.title", "KernelPulse n'est pas un antivirus"),
    (
        "safety.scan_hint",
        "Un doute sur ce programme ? Analysez-le avec votre antivirus.",
    ),
    (
        "safety.verified_tooltip",
        "Signature valide de l'éditeur : cela ne garantit pas que le programme est sans danger.",
    ),
];
