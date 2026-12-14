//! The Help panel: a list of pages on the left, the text on the right, a search box on top.

use eframe::egui::{self, RichText, Role, WidgetInfo};

use super::shortcuts;
use super::topics::{GeneralTopic, HelpTopic, search_pages};
use super::{App, icons, take_request};
use crate::tr;

/// Shows the panel while it is open. Closed, this is a test of a boolean and one lookup of a
/// request left by a "?" icon; it draws nothing and asks for no repaint.
pub fn show(app: &mut App, ctx: &egui::Context) {
    if let Some(topic) = take_request(ctx) {
        app.help.open_topic(topic);
    }
    if !app.help.open {
        return;
    }
    let mut open = true;
    egui::Window::new(tr!("help.panel.title"))
        .id(egui::Id::unique("kernelpulse.help.panel"))
        .open(&mut open)
        .collapsible(false)
        .default_size([760.0, 480.0])
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| contents(app, ui));
    if !open {
        app.help.open = false;
    }
}

fn contents(app: &mut App, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.label(icons::MAGNIFYING_GLASS);
        let response = ui.add(
            egui::TextEdit::singleline(&mut app.help.search)
                .hint_text(tr!("help.search.hint"))
                .desired_width(f32::INFINITY),
        );
        response
            .widget_info(|| WidgetInfo::labeled(Role::TextInput, true, tr!("help.search.label")));
    });
    ui.separator();

    let pages = search_pages(&app.help.search);
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_min_width(190.0);
            ui.label(RichText::new(tr!("help.pages.heading")).weak());
            for page in &pages {
                let topic = HelpTopic::General(*page);
                if ui
                    .selectable_label(app.help.topic == topic, topic.title())
                    .clicked()
                {
                    app.help.topic = topic;
                }
            }
        });
        ui.separator();
        ui.vertical(|ui| {
            let shown = shown_topic(app.help.topic, &pages);
            match shown {
                Some(topic) => page(ui, topic),
                None => {
                    ui.label(RichText::new(tr!("help.search.none")).weak());
                }
            }
        });
    });
}

/// What the right-hand side shows: the chosen topic; when the search left it out of the list,
/// the first page that matches (`None` when none does).
fn shown_topic(chosen: HelpTopic, pages: &[GeneralTopic]) -> Option<HelpTopic> {
    match chosen {
        HelpTopic::General(page) if !pages.contains(&page) => {
            pages.first().copied().map(HelpTopic::General)
        }
        other => Some(other),
    }
}

fn page(ui: &mut egui::Ui, topic: HelpTopic) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.heading(topic.title());
            ui.add_space(4.0);
            for paragraph in topic.body().split("\n\n") {
                ui.label(paragraph);
                ui.add_space(4.0);
            }
            if topic == HelpTopic::General(GeneralTopic::Shortcuts) {
                shortcuts::sheet(ui);
            }
        });
}
