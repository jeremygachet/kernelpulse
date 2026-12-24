//! Reads of events: process starts and exits, alerts, executable changes and the timeline around
//! a time.

use kernelpulse_core::history::store::Store;

use super::{HistoryQuery, QueryOutcome, ReadCx};

/// Whether an event read answers `q` (the others are the series reads of [`super::series`]).
pub fn handles(q: &HistoryQuery) -> bool {
    matches!(
        q,
        HistoryQuery::Events { .. }
            | HistoryQuery::Alerts { .. }
            | HistoryQuery::ExecutableChanges { .. }
            | HistoryQuery::TimelineAround { .. }
    )
}

/// Placeholder until the event reads are written: says so, and reads nothing.
pub fn run(_store: &Store, _q: &HistoryQuery, _cx: &ReadCx<'_>) -> QueryOutcome {
    QueryOutcome {
        text: "This history read is not available yet.".into(),
        rows: 0,
        truncated: false,
        took_ms: 0,
    }
}
