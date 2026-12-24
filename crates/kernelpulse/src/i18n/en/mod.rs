//! English catalogs, one file per domain.

use super::Domains;

pub mod ai;
pub mod ai_alert;
pub mod ai_history;
pub mod ai_history_ui;
pub mod ai_program;
pub mod ai_report;
pub mod common;
pub mod diagnostic;
pub mod help;
pub mod help_settings;
pub mod help_simple;
pub mod help_table;
pub mod history;
pub mod insights;
pub mod jobs;
pub mod period;
pub mod problems;
pub mod process;
pub mod retention;
pub mod safety;
pub mod settings;
pub mod simple;
pub mod timeline;
pub mod tour;

/// Every domain of this language: `(domain name, entries sorted by key)`.
pub const DOMAINS: Domains = &[
    ("ai", ai::ENTRIES),
    ("ai_alert", ai_alert::ENTRIES),
    ("ai_history", ai_history::ENTRIES),
    ("ai_history_ui", ai_history_ui::ENTRIES),
    ("ai_program", ai_program::ENTRIES),
    ("ai_report", ai_report::ENTRIES),
    ("common", common::ENTRIES),
    ("diagnostic", diagnostic::ENTRIES),
    ("help", help::ENTRIES),
    ("help_settings", help_settings::ENTRIES),
    ("help_simple", help_simple::ENTRIES),
    ("help_table", help_table::ENTRIES),
    ("history", history::ENTRIES),
    ("insights", insights::ENTRIES),
    ("jobs", jobs::ENTRIES),
    ("period", period::ENTRIES),
    ("problems", problems::ENTRIES),
    ("process", process::ENTRIES),
    ("retention", retention::ENTRIES),
    ("safety", safety::ENTRIES),
    ("settings", settings::ENTRIES),
    ("simple", simple::ENTRIES),
    ("timeline", timeline::ENTRIES),
    ("tour", tour::ENTRIES),
];
