//! Owned by T31.
//!
//! About window (version, license, the not-an-antivirus notice) and the first-launch notice.
//!
//! The notice is shown once, at the first launch, in a dialog of its own; the About window
//! always carries the same text, so that it can be read again at any time.

use eframe::egui::{self, RichText};

use super::App;
use crate::tr;

/// Version of the application, as shown in the About window.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Shows the first-launch notice while it is open; closing it remembers that it was seen.
pub fn show_notice(app: &mut App, ctx: &egui::Context) {
    if !app.notice_open {
        return;
    }
    let mut close = false;
    let mut open = true;
    egui::Window::new(tr!("safety.notice.title"))
        .id(egui::Id::unique("not_antivirus_notice"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .max_width(460.0)
        .show(ctx, |ui| {
            ui.label(tr!("safety.notice.body"));
            ui.add_space(8.0);
            if ui.button(tr!("simple.notice.close")).clicked() {
                close = true;
            }
        });
    if close || !open {
        app.notice_open = false;
        app.mark_notice_seen();
    }
}

/// Shows the About window while it is open.
pub fn show_about(app: &mut App, ctx: &egui::Context) {
    if !app.about_open {
        return;
    }
    let mut open = true;
    egui::Window::new(tr!("simple.about.title"))
        .id(egui::Id::unique("about_window"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .max_width(460.0)
        .show(ctx, |ui| {
            ui.label(RichText::new(tr!("simple.about.version", version = VERSION)).strong());
            ui.label(tr!("simple.about.license"));
            ui.separator();
            ui.label(tr!("safety.notice.body"));
        });
    app.about_open = open;
}
