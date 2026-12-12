//! Owned by T02b.
//!
//! English catalog, domain `safety`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    (
        "safety.ai_warning",
        "AI can be wrong — never disable a protection based only on this analysis",
    ),
    (
        "safety.footer",
        "Diagnostic tool — not a replacement for an antivirus",
    ),
    (
        "safety.notice.body",
        "KernelPulse is not an antivirus. It watches your computer's activity and helps you understand it, but it does not detect, block or remove malware. Keep your antivirus turned on.",
    ),
    ("safety.notice.title", "KernelPulse is not an antivirus"),
    (
        "safety.scan_hint",
        "Not sure about this program? Scan it with your antivirus.",
    ),
    (
        "safety.verified_tooltip",
        "Valid publisher signature: this does not guarantee the program is safe.",
    ),
];
