//! Triage of the alerts: a warning that stays within the usual range of its program is lowered
//! to information, never hidden, and the screens say why.

use super::baseline::{MIN_RELIABLE_MINUTES, UsualRange};
use crate::analyzer::{AnomalyKind, Severity};

/// Whether an alert of this kind and severity is one the triage may lower. Only a warning of a
/// kind that a program's own habits can explain: never a critical alert, a impersonation, a new
/// application, a crash loop or any other kind.
pub fn can_lower(kind: AnomalyKind, severity: Severity) -> bool {
    severity == Severity::Warning && is_triaged_kind(kind)
}

/// Whether an alert of this kind and severity was lowered by the triage. The detection rules of
/// these two kinds never give an information alert, so the pair is the reason: it needs no
/// field on the alert, and it holds for the rows of the history as well.
pub fn is_lowered(kind: AnomalyKind, severity: Severity) -> bool {
    severity == Severity::Info && is_triaged_kind(kind)
}

/// [`is_lowered`] for an alert as the history stores it: the catalog keys of its kind and of its
/// severity. A key this version does not know is not a lowered alert.
pub fn is_lowered_stored(kind: &str, severity: &str) -> bool {
    super::incidents::kind_of(kind)
        .is_some_and(|k| is_lowered(k, super::incidents::severity_of(severity)))
}

fn is_triaged_kind(kind: AnomalyKind) -> bool {
    matches!(kind, AnomalyKind::MemoryLeak | AnomalyKind::SustainedCpu)
}

/// Whether the program is within its usual range for an alert of `kind`: its memory at most the
/// 95th percentile for a leak, its processor at most the 95th percentile for a sustained use.
/// A program with too little history has no usual range to be within.
pub fn within_usual(kind: AnomalyKind, range: &UsualRange, cpu: f32, mem: u64) -> bool {
    if range.minutes < MIN_RELIABLE_MINUTES {
        return false;
    }
    match kind {
        AnomalyKind::MemoryLeak => mem <= range.mem_p95,
        AnomalyKind::SustainedCpu => cpu <= range.cpu_p95,
        _ => false,
    }
}
