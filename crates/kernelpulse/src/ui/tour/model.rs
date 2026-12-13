//! Pure state model of the guided tour: which steps a tour has, where it stands, and what
//! finishing or skipping it records. No drawing, no I/O, no clock: it is driven by the overlay
//! (G2) and fed with the real step table by G3.

use kernelpulse_core::config::{Offer, TutorialState, UiMode};

/// Version of the tour content. Raise it when steps are added, and give the new steps that
/// number as their `since_version`: the "what's new" tour shows only steps newer than the
/// version the user has seen.
pub const TOUR_VERSION: u32 = 1;

/// The screen a step shows: the overlay switches to it (interface state only, never a system
/// action).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScreenId {
    /// The single view of Simple mode.
    Simple,
    Processes,
    Problems,
    History,
    Ai,
    Settings,
}

/// In which interface modes a step is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepModes {
    Both,
    Simple,
    Advanced,
}

impl StepModes {
    pub fn includes(self, mode: UiMode) -> bool {
        matches!(
            (self, mode),
            (Self::Both, _) | (Self::Simple, UiMode::Simple) | (Self::Advanced, UiMode::Advanced)
        )
    }
}

/// One step of the tour. Its text and its anchor come from the content table (G3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TourStep {
    /// Stable identifier (also the key of the step's texts).
    pub id: &'static str,
    /// The [`TOUR_VERSION`] that introduced the step.
    pub since_version: u32,
    pub screen: ScreenId,
    pub modes: StepModes,
}

/// How a tour ended, if it did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TourStatus {
    Active,
    Skipped,
    Finished,
}

/// A tour in progress: the steps selected for the mode (and version) and the current one.
#[derive(Debug, Clone)]
pub struct Tour {
    steps: Vec<TourStep>,
    index: usize,
    status: TourStatus,
}

impl Tour {
    fn select(table: &[TourStep], mode: UiMode, min_version: u32) -> Self {
        Self {
            steps: table
                .iter()
                .filter(|s| s.modes.includes(mode) && s.since_version >= min_version)
                .copied()
                .collect(),
            index: 0,
            status: TourStatus::Active,
        }
    }

    /// The whole tour for `mode`.
    pub fn full(table: &[TourStep], mode: UiMode) -> Self {
        Self::select(table, mode, 0)
    }

    /// Only the steps added after `version_seen`, for `mode`.
    pub fn whats_new(table: &[TourStep], mode: UiMode, version_seen: u32) -> Self {
        Self::select(table, mode, version_seen.saturating_add(1))
    }

    pub fn steps(&self) -> &[TourStep] {
        &self.steps
    }

    pub fn len(&self) -> usize {
        self.steps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// Zero-based position of the current step.
    pub fn index(&self) -> usize {
        self.index
    }

    pub fn current(&self) -> Option<&TourStep> {
        self.steps.get(self.index)
    }

    pub fn is_first(&self) -> bool {
        self.index == 0
    }

    pub fn is_last(&self) -> bool {
        self.index + 1 >= self.steps.len()
    }

    pub fn status(&self) -> TourStatus {
        self.status
    }

    /// Go to the next step; on the last one nothing happens (the card offers "finish").
    pub fn next(&mut self) {
        if self.status == TourStatus::Active && !self.is_last() {
            self.index += 1;
        }
    }

    /// Go to the previous step; on the first one nothing happens.
    pub fn back(&mut self) {
        if self.status == TourStatus::Active {
            self.index = self.index.saturating_sub(1);
        }
    }

    /// Leave the tour early. Remembers it so that it is not offered again: a pending offer
    /// becomes `Declined`; for someone who already completed the tour (a replay or a "what's
    /// new" tour) it only marks the current version as seen.
    pub fn skip(&mut self, state: &mut TutorialState) {
        if self.status != TourStatus::Active {
            return;
        }
        self.status = TourStatus::Skipped;
        match state.offer {
            Offer::Pending => state.offer = Offer::Declined,
            Offer::Done => state.version_seen = TOUR_VERSION,
            Offer::Declined => {}
        }
    }

    /// End the tour after its last step: it is done, at the current version.
    pub fn finish(&mut self, state: &mut TutorialState) {
        if self.status != TourStatus::Active {
            return;
        }
        self.status = TourStatus::Finished;
        state.offer = Offer::Done;
        state.version_seen = TOUR_VERSION;
    }
}

/// A "what's new" tour has something to show: the user completed the tour earlier and `table`
/// has steps for `mode` that are newer than what they saw. Declined or unanswered offers never
/// get one.
pub fn has_news(state: &TutorialState, table: &[TourStep], mode: UiMode) -> bool {
    state.offer == Offer::Done && !Tour::whats_new(table, mode, state.version_seen).is_empty()
}
