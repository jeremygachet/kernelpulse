//! Confirmation window of an action on a process (terminate, kill, suspend...).

use eframe::egui::{self, Key, RichText};

use super::App;

/// Shows the confirmation window while an action is pending, and runs the action once
/// confirmed.
pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(p) = &app.pending else { return };
    let mut close = false;
    let mut run = None;
    egui::Window::new("Confirmer l'action")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.label(format!(
                "Envoyer « {} » au processus {} (PID {}) ?",
                p.action.label(),
                p.name,
                p.pid
            ));
            ui.horizontal(|ui| {
                if ui.button(RichText::new("Confirmer").strong()).clicked()
                    || ui.input(|i| i.key_pressed(Key::Enter))
                {
                    run = Some((p.pid, p.action));
                    close = true;
                }
                if ui.button("Annuler").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                    close = true;
                }
            });
        });
    if let Some((pid, action)) = run {
        match kernelpulse_core::actions::send(pid, action) {
            Ok(()) => app.notify(format!("{} envoyé à {pid}", action.label()), false),
            Err(e) => app.notify(format!("{pid} : {e:#}"), true),
        }
    }
    if close {
        app.pending = None;
    }
}
