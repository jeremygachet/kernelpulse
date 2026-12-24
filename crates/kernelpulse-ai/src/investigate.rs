//! An investigation: the model answers, may ask for reads of the history, and the answer that
//! follows either ends it or asks again, within a number of rounds.

use kernelpulse_core::config::{MAX_HISTORY_ROUNDS, MIN_HISTORY_ROUNDS};

use crate::history_tools::{HistoryRequest, RequestError, parse_request};

/// What the investigation does with one answer of the model.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// The answer is the final sheet.
    Final(String),
    /// The model asks for reads; they run only once the user allows them.
    NeedsApproval(HistoryRequest),
    /// The request is malformed or unknown; the reason goes back to the model.
    Refused(RequestError),
}

/// One question's investigation, in memory only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Investigation {
    max_rounds: u8,
    rounds_used: u8,
}

impl Investigation {
    /// `max_rounds` is brought into 1 to 5, as the setting is.
    pub fn new(max_rounds: u8) -> Self {
        Self {
            max_rounds: max_rounds.clamp(MIN_HISTORY_ROUNDS, MAX_HISTORY_ROUNDS),
            rounds_used: 0,
        }
    }

    /// Reads one answer of the model. Once the rounds are used up, a request is not granted and
    /// the answer is final.
    pub fn step(&mut self, answer: &str, anchor: Option<f64>, now: f64) -> Step {
        self.rounds_used = self.rounds_used.saturating_add(1);
        match parse_request(answer, anchor, now) {
            Ok(None) => Step::Final(answer.to_string()),
            Ok(Some(_)) if self.rounds_used > self.max_rounds => Step::Final(answer.to_string()),
            Ok(Some(request)) => Step::NeedsApproval(request),
            Err(error) => Step::Refused(error),
        }
    }
}
