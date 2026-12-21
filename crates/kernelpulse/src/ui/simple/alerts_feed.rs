//! Simple mode: feed of the alerts, in plain language. An alert about a program nobody can vouch
//! for (a new unsigned application, an impersonation) suggests having it scanned by the user's
//! antivirus and never gives a verdict.

use std::path::PathBuf;

use eframe::egui::{self, RichText};

use super::super::ai_view::explain_alert_button;
use super::super::help::{GeneralTopic, HelpTopic, help_icon};
use super::super::problems_view::{
    alert_ref, detail_text, episodes_text, group_by_program_and_kind, info_chip, lowered_note,
    span_text,
};
use super::super::theme::{self, Level};
use crate::tr;
use kernelpulse_ai::subject::AlertRef;
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};

/// An active anomaly with what the feed needs to know about its program.
#[derive(Debug, Clone)]
pub struct AlertItem {
    pub anomaly: Anomaly,
    /// Executable of the program, when known.
    pub exe: Option<PathBuf>,
    /// Whether the alert suggests scanning the program with an antivirus.
    pub scan_hint: bool,
}

/// What the user asked for in the feed.
#[derive(Debug, Clone, PartialEq)]
pub enum FeedAction {
    /// Stop reporting this kind of anomaly for the program at `exe` (a rule bound to its path and
    /// to its publisher or its hash, never to its name alone).
    Ignore { exe: PathBuf, kind: AnomalyKind },
    /// Open the AI dossier of this alert (nothing is sent until the user clicks there).
    Explain(AlertRef),
}

/// Whether an alert of `kind` about a program whose publisher is (or is not) verified suggests an
/// antivirus scan: an impersonation always, a new application when nobody vouches for it.
pub fn needs_scan_hint(kind: AnomalyKind, verified: bool) -> bool {
    match kind {
        AnomalyKind::Impersonation => true,
        AnomalyKind::NewApplication => !verified,
        _ => false,
    }
}

/// Draws the feed: one card per program and kind of alert, with the number of episodes behind
/// it. Information alerts are hidden by default, behind a chip that counts them. With
/// `triage_notes` (the local analysis is on), the alerts that the triage lowered to information
/// are counted above the cards and say why on theirs: they are within the usual range of their
/// program.
pub fn show(ui: &mut egui::Ui, items: &[AlertItem], triage_notes: bool) -> Option<FeedAction> {
    let t = theme::current(ui.ctx());
    let mut action = None;
    ui.heading(tr!("simple.alerts.title"));
    let info_count = items
        .iter()
        .filter(|i| i.anomaly.severity == Severity::Info)
        .count();
    let show_info = info_chip(ui, "simple_show_info", info_count);
    lowered_note(
        ui,
        if triage_notes {
            items
                .iter()
                .filter(|i| i.anomaly.is_lowered_by_triage())
                .count()
        } else {
            0
        },
    );
    let groups = group_by_program_and_kind(
        items
            .iter()
            .filter(|i| show_info || i.anomaly.severity != Severity::Info),
        |i| (i.anomaly.name.as_str(), i.exe.as_deref(), i.anomaly.kind),
        |i| &i.anomaly,
    );
    if groups.is_empty() {
        ui.label(
            RichText::new(format!(
                "{} {}",
                Level::Ok.icon(),
                tr!("simple.alerts.none")
            ))
            .color(t.ok),
        );
        // Nothing to report is not a clean bill of health.
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr!("help_simple.empty.alerts_reminder")).weak());
            help_icon(ui, HelpTopic::General(GeneralTopic::NotAntivirus));
        });
        return None;
    }
    for (item, span) in groups {
        let a = &item.anomaly;
        egui::Frame::new()
            .fill(t.surface)
            .stroke(egui::Stroke::new(1.0, t.border))
            .corner_radius(egui::CornerRadius::same(theme::RADIUS_CARD))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    theme::badge(ui, Level::from(a.severity), tr!(a.severity.label_key()));
                    ui.label(theme::semibold(&a.name));
                });
                // The count is text, never only a colour or an icon.
                ui.label(format!(
                    "{} - {}",
                    episodes_text(span.count),
                    detail_text(a)
                ));
                if span.count > 1 {
                    ui.label(RichText::new(span_text(&span)).weak());
                }
                if triage_notes && a.is_lowered_by_triage() {
                    ui.label(RichText::new(tr!("insights.within_usual")).weak());
                }
                if item.scan_hint {
                    ui.label(RichText::new(tr!("safety.scan_hint")).weak());
                }
                ui.horizontal(|ui| {
                    let alert = alert_ref(a);
                    if explain_alert_button(ui, &alert) {
                        action = Some(FeedAction::Explain(alert));
                    }
                    let button = ui.add_enabled(
                        item.exe.is_some(),
                        egui::Button::new(tr!("simple.alerts.ignore")).small(),
                    );
                    let button = if item.exe.is_none() {
                        button.on_disabled_hover_text(tr!("simple.alerts.ignore_no_path"))
                    } else {
                        button
                    };
                    if button.clicked()
                        && let Some(exe) = &item.exe
                    {
                        action = Some(FeedAction::Ignore {
                            exe: exe.clone(),
                            kind: a.kind,
                        });
                    }
                });
            });
        ui.add_space(4.0);
    }
    action
}
