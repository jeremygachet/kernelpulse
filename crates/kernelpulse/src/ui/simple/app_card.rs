//! Simple mode: one application card (signature badge, details, Close and Explain with AI).

use eframe::egui::{self, RichText};

use super::super::confirm::destructive_button;
use super::super::help::{HelpTopic, SimpleTopic, help_icon};
use super::super::theme::{self, Level};
use super::super::widgets::fmt_bytes;
use super::super::{app_icon, icons};
use super::app_list::{AppRow, instances_text, percent_text};
use crate::tr;
use kernelpulse_core::identity::{AppIdentity, Signature};
use kernelpulse_core::lang::Lang;

/// Level and word of the badge of what is known about the publisher.
pub fn signature_badge(signature: &Signature) -> (Level, &'static str) {
    match signature {
        Signature::Verified { .. } => (Level::Ok, tr!("simple.badge.verified")),
        Signature::Unsigned => (Level::Warn, tr!("simple.badge.unsigned")),
        Signature::Packaged { .. } => (Level::Info, tr!("simple.badge.packaged")),
        Signature::Unknown => (Level::Info, tr!("simple.badge.unknown")),
    }
}

/// The badge of what is known about the publisher: icon and word, never the colour alone. A valid
/// signature says who published the program, not that it is safe: the badge says so in its
/// tooltip (the product is not an antivirus).
pub fn verified_badge(ui: &mut egui::Ui, signature: &Signature) -> egui::Response {
    let (level, word) = signature_badge(signature);
    let badge = theme::badge(ui, level, word);
    match signature {
        Signature::Verified { .. } => badge.on_hover_text(tr!("safety.verified_tooltip")),
        _ => badge,
    }
}

/// What the user asked for on the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardAction {
    /// Close every instance of the application (after a confirmation).
    Close,
    /// Ask the AI to explain the application.
    Explain,
    /// Hide the card.
    Dismiss,
}

/// Draws the card of `row`.
pub fn show(
    ui: &mut egui::Ui,
    row: &AppRow,
    identity: &AppIdentity,
    lang: Lang,
) -> Option<CardAction> {
    let mut action = None;
    ui.horizontal(|ui| {
        app_icon::show(
            ui,
            identity.icon_key.as_deref(),
            &identity.display_name,
            40.0,
        );
        ui.heading(&identity.display_name);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::icon_button(ui, icons::X, tr!("simple.card.dismiss")).clicked() {
                action = Some(CardAction::Dismiss);
            }
        });
    });
    ui.horizontal(|ui| {
        verified_badge(ui, &identity.signature);
        theme::badge(ui, row.impact.level(), tr!(row.impact.label_key()));
        ui.label(instances_text(row.instances));
        help_icon(ui, HelpTopic::Simple(SimpleTopic::Badges));
    });
    if let Some(description) = &identity.description {
        ui.label(description.get(lang));
    }
    if let Some(publisher) = &identity.publisher {
        ui.label(tr!("simple.card.publisher", publisher = publisher));
    }
    if let Some(exe) = &row.exe {
        ui.label(RichText::new(tr!("simple.card.path", path = exe)).weak());
    } else if row.mixed_exe {
        ui.label(RichText::new(tr!("simple.card.mixed_files")).weak());
    }
    ui.label(tr!("simple.card.cpu", pct = percent_text(row.cpu_pct)));
    ui.label(tr!("simple.card.memory", size = fmt_bytes(row.mem_bytes)));
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if destructive_button(ui, tr!("simple.card.close"), true).clicked() {
            action = Some(CardAction::Close);
        }
        if ui.button(tr!("simple.card.explain")).clicked() {
            action = Some(CardAction::Explain);
        }
    });
    action
}
