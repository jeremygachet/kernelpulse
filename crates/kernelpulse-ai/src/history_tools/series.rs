//! Reads of series: curves, the whole machine, instances, top consumers, daily maxima and the
//! usual range of a program.

use kernelpulse_core::history::store::Store;

use super::{HistoryQuery, QueryOutcome, ReadCx};

/// Whether a series read answers `q` (the others are the event reads of [`super::events`]).
pub fn handles(q: &HistoryQuery) -> bool {
    matches!(
        q,
        HistoryQuery::Curve { .. }
            | HistoryQuery::System { .. }
            | HistoryQuery::TopConsumers { .. }
            | HistoryQuery::Instances { .. }
            | HistoryQuery::DailyMaxima { .. }
            | HistoryQuery::Usual { .. }
    )
}

/// Placeholder until the series reads are written: says so, and reads nothing.
pub fn run(_store: &Store, _q: &HistoryQuery, _cx: &ReadCx<'_>) -> QueryOutcome {
    QueryOutcome {
        text: "This history read is not available yet.".into(),
        rows: 0,
        truncated: false,
        took_ms: 0,
    }
}
