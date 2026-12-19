//! Alerts that belong together: one incident groups the alerts of the same program (or of
//! programs started by the same parent) that follow each other closely.

use crate::analyzer::{AnomalyKind, Severity};

/// A group of alerts close in time, with what they have in common.
#[derive(Debug, Clone, PartialEq)]
pub struct Incident {
    /// First and last alert (Unix seconds).
    pub from: f64,
    pub to: f64,
    /// Programs concerned, without duplicates.
    pub programs: Vec<String>,
    /// Kinds of alert met, without duplicates.
    pub kinds: Vec<AnomalyKind>,
    pub max_severity: Severity,
    /// Number of alerts grouped.
    pub alerts: usize,
    /// Probable cause when the history gives one ("restarted by X"), never a verdict.
    pub cause: Option<String>,
}
