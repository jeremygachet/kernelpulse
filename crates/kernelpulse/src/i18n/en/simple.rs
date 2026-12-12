//! Owned by T31.
//!
//! English catalog, domain `simple`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("simple.about.button", "About"),
    (
        "simple.about.license",
        "Free software released under the Apache-2.0 license.",
    ),
    ("simple.about.title", "About KernelPulse"),
    ("simple.about.version", "Version {version}"),
    ("simple.alerts.ignore", "Ignore in future"),
    (
        "simple.alerts.ignore_failed",
        "Could not ignore this program: {error}",
    ),
    (
        "simple.alerts.ignore_no_path",
        "The location of this program is unknown",
    ),
    ("simple.alerts.none", "Nothing needs your attention"),
    ("simple.alerts.title", "Alerts"),
    ("simple.apps.instances_one", "1 process"),
    ("simple.apps.instances_other", "{n} processes"),
    ("simple.apps.title", "Applications"),
    ("simple.apps.unknown_publisher", "Unknown publisher"),
    ("simple.badge.packaged", "Packaged"),
    ("simple.badge.unknown", "Unknown"),
    ("simple.badge.unsigned", "Unsigned"),
    ("simple.badge.verified", "Verified"),
    ("simple.card.close", "Close"),
    ("simple.card.cpu", "CPU: {pct}"),
    ("simple.card.dismiss", "Close the details"),
    ("simple.card.explain", "Explain with AI"),
    ("simple.card.memory", "Memory: {size}"),
    (
        "simple.card.mixed_files",
        "These processes run from different files, so no publisher is shown.",
    ),
    ("simple.card.path", "Location: {path}"),
    ("simple.card.publisher", "Publisher: {publisher}"),
    ("simple.impact.high", "High"),
    ("simple.impact.low", "Low"),
    ("simple.impact.medium", "Medium"),
    ("simple.mode.advanced", "Advanced"),
    ("simple.mode.simple", "Simple"),
    (
        "simple.mode.tooltip",
        "Switch between the simple and the advanced view",
    ),
    ("simple.notice.close", "Got it"),
    ("simple.tab.home", "Home"),
];
