//! In-application help: the catalog of topics, the contextual "?" icon, the Help panel (F1), the
//! single table of keyboard shortcuts and the Help menu.
//!
//! The help is **inert**: it reads no file, opens no connection, starts no program and shows
//! only static texts (never built from process data). The only thing that leaves the
//! application is the documentation URL, opened by an explicit click on its menu entry.
//! Closed, it costs one boolean test per frame (plus one lookup of a pending request from a
//! "?" icon) and never asks for a repaint.

use eframe::egui::{self, Id, Response};

use super::{App, icons, theme};
use crate::tr;

pub mod next_step;
mod panel;
pub mod shortcuts;
mod topics;
mod topics_settings;
mod topics_simple;
mod topics_table;

pub use panel::show;
pub use topics::{GeneralTopic, HelpTopic, TopicKeys, search_pages};
pub use topics_settings::SettingsTopic;
pub use topics_simple::SimpleTopic;
pub use topics_table::TableTopic;

/// Page of the project documentation, opened by the "Open the documentation" menu entry only.
/// A constant: https, no query, no fragment, nothing of the user in it.
pub const DOC_URL: &str = "https://github.com/jeremygachet/kernelpulse";

/// State of the Help panel.
#[derive(Debug, Clone, Default)]
pub struct HelpUi {
    pub open: bool,
    /// The subject shown.
    pub topic: HelpTopic,
    /// Text of the search box.
    pub search: String,
    /// "Replay the guided tour" was chosen in the menu; the tour (G3) takes the request.
    pub replay_tour_requested: bool,
}

impl HelpUi {
    /// Opens the panel on `topic`.
    pub fn open_topic(&mut self, topic: HelpTopic) {
        self.open = true;
        self.topic = topic;
        self.search.clear();
    }
}

/// Where a click on a "?" icon leaves its request for the panel.
fn request_id() -> Id {
    Id::unique("kernelpulse.help.request")
}

/// A small "?" icon that explains `topic`: tooltip on hover **and** on keyboard focus, a click
/// opens the Help panel on the topic.
pub fn help_icon(ui: &mut egui::Ui, topic: HelpTopic) -> Response {
    let tip = tr!("help.icon.tooltip", topic = topic.title());
    let response = theme::icon_button(ui, icons::QUESTION, &tip);
    if response.has_focus() && !response.hovered() {
        response.show_tooltip_text(tip);
    }
    if response.clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(request_id(), topic));
        // Looking at the panel is the next thing the user does: the tooltip must not linger.
        response.surrender_focus();
        ui.ctx().request_repaint();
    }
    response
}

/// Takes the request a "?" icon left, if any.
fn take_request(ctx: &egui::Context) -> Option<HelpTopic> {
    ctx.data_mut(|d| d.remove_temp::<HelpTopic>(request_id()))
}

/// The Help menu of the top bar.
pub fn menu(app: &mut App, ui: &mut egui::Ui) {
    let f1 = shortcuts::ALL
        .iter()
        .find(|s| s.action == shortcuts::ShortcutAction::OpenHelp)
        .map(shortcuts::Shortcut::key_text)
        .unwrap_or_default();
    ui.menu_button(
        format!("{} {}", icons::QUESTION, tr!("help.menu.title")),
        |ui| {
            if ui
                .add(egui::Button::new(tr!("help.menu.panel")).shortcut_text(f1))
                .clicked()
            {
                app.help.open = true;
                ui.close();
            }
            if ui.button(tr!("help.menu.shortcuts")).clicked() {
                app.help
                    .open_topic(HelpTopic::General(GeneralTopic::Shortcuts));
                ui.close();
            }
            if ui.button(tr!("help.menu.tour")).clicked() {
                // Wired by G3: the tour reads this request.
                app.help.replay_tour_requested = true;
                ui.close();
            }
            if ui.button(tr!("help.menu.about")).clicked() {
                app.about_open = true;
                ui.close();
            }
            ui.separator();
            let docs = format!("{} {}", icons::ARROW_SQUARE_OUT, tr!("help.menu.docs"));
            if ui
                .button(docs)
                .on_hover_text(tr!("help.menu.docs_hint"))
                .clicked()
            {
                // The only place in the application that opens an address, on an explicit click.
                ui.ctx().open_url(egui::OpenUrl::new_tab(DOC_URL));
                ui.close();
            }
        },
    );
}
