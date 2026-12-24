//! Reading the model's request: one `kp-history` block in its answer. Placeholder until the
//! request is parsed: no answer asks for anything yet.

use super::{HistoryRequest, RequestError};

/// The reads the answer asks for, or `None` when it asks for none.
pub fn parse_request(
    _answer: &str,
    _anchor: Option<f64>,
    _now: f64,
) -> Result<Option<HistoryRequest>, RequestError> {
    Ok(None)
}
