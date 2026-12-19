//! Putting an analysis off ("Send later"): the part of the AI page that schedules it.

use eframe::egui;
use kernelpulse_ai::subject::AiSubject;

/// Draws the scheduling controls of the AI page. Nothing yet: the scheduled analyses are the
/// business of lot 3, task P7.
pub(super) fn show(_ui: &mut egui::Ui, _subject: &AiSubject) {}
