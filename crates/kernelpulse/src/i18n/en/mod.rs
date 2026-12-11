//! Owned by T02b.
//!
//! English catalogs, one file per domain.

use super::Domains;

pub mod ai;
pub mod common;
pub mod diagnostic;
pub mod history;
pub mod problems;
pub mod process;
pub mod retention;
pub mod safety;
pub mod settings;
pub mod simple;
pub mod timeline;

/// Every domain of this language: `(domain name, entries sorted by key)`.
pub const DOMAINS: Domains = &[
    ("ai", ai::ENTRIES),
    ("common", common::ENTRIES),
    ("diagnostic", diagnostic::ENTRIES),
    ("history", history::ENTRIES),
    ("problems", problems::ENTRIES),
    ("process", process::ENTRIES),
    ("retention", retention::ENTRIES),
    ("safety", safety::ENTRIES),
    ("settings", settings::ENTRIES),
    ("simple", simple::ENTRIES),
    ("timeline", timeline::ENTRIES),
];
