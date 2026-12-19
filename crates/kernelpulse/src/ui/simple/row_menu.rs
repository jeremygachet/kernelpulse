//! Menu of a row of the application list: the same one under the "..." button and under a right
//! click. An entry that cannot be used is greyed out and says why.

use eframe::egui::{self, RichText};

use super::super::{icons, theme};
use super::app_list::AppRow;
use crate::tr;

/// What the user asked for on a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowAction {
    /// Select the application: its card opens.
    Select,
    /// Kill it with everything it started (a confirmation follows).
    Kill,
    Priority(PriorityLevel),
    /// Show what was recorded about it: starts, stops, alerts.
    Events,
    /// Open the folder of its file.
    OpenLocation,
}

/// The priorities offered, in plain words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriorityLevel {
    Higher,
    Normal,
    Lower,
}

impl PriorityLevel {
    const ALL: [PriorityLevel; 3] = [
        PriorityLevel::Higher,
        PriorityLevel::Normal,
        PriorityLevel::Lower,
    ];

    /// The Unix `nice` value; Windows gets the matching class (above normal, normal, below
    /// normal). The extremes are left to the advanced view: they can starve the rest.
    pub fn nice(self) -> i32 {
        match self {
            PriorityLevel::Higher => -5,
            PriorityLevel::Normal => 0,
            PriorityLevel::Lower => 10,
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            PriorityLevel::Higher => "simple.menu.priority_higher",
            PriorityLevel::Normal => "simple.menu.priority_normal",
            PriorityLevel::Lower => "simple.menu.priority_lower",
        }
    }
}

/// Why the program cannot be killed from here: only KernelPulse itself is left out of a stop.
pub fn kill_unavailable(row: &AppRow) -> Option<&'static str> {
    (row.total == 0).then(|| tr!("common.protection.reason.own"))
}

/// Why the program cannot be closed from the card: Close stops the instances by name
/// (`Scope::Group`), and KernelPulse's own are left out, with what they started: a program made of
/// them only has nothing to close, even when a process of another program runs under it.
pub fn close_unavailable(row: &AppRow) -> Option<&'static str> {
    (row.closable == 0).then(|| tr!("common.protection.reason.own"))
}

/// Why the folder of the program cannot be opened.
fn location_unavailable(row: &AppRow) -> Option<&'static str> {
    if row.exe.is_some() {
        None
    } else if row.mixed_exe {
        Some(tr!("simple.menu.location_mixed"))
    } else {
        Some(tr!("simple.alerts.ignore_no_path"))
    }
}

/// Draws the entries. `name` is the name the row shows.
pub fn show(ui: &mut egui::Ui, row: &AppRow, name: &str) -> Option<RowAction> {
    let mut action = None;
    ui.label(theme::semibold(name));
    ui.separator();
    let crit = theme::current(ui.ctx()).crit;
    let kill = RichText::new(format!("{} {}", icons::SKULL, tr!("common.verb.kill"))).color(crit);
    if entry(ui, kill, kill_unavailable(row)) {
        action = Some(RowAction::Kill);
    }
    ui.menu_button(
        format!("{} {}", icons::CHART_LINE, tr!("simple.menu.priority")),
        |ui| {
            for level in PriorityLevel::ALL {
                if ui.button(tr!(level.label_key())).clicked() {
                    action = Some(RowAction::Priority(level));
                    ui.close();
                }
            }
        },
    );
    ui.separator();
    for (icon, text, unavailable, chosen) in [
        (
            icons::CLOCK_COUNTER_CLOCKWISE,
            tr!("simple.menu.events"),
            None,
            RowAction::Events,
        ),
        (
            icons::INFO,
            tr!("simple.menu.details"),
            None,
            RowAction::Select,
        ),
        (
            icons::FOLDER_OPEN,
            tr!("simple.menu.open_location"),
            location_unavailable(row),
            RowAction::OpenLocation,
        ),
    ] {
        if entry(ui, RichText::new(format!("{icon} {text}")), unavailable) {
            action = Some(chosen);
        }
    }
    action
}

/// One entry, greyed out when it is `unavailable` for the given reason (tooltip and screen
/// reader). True when it was chosen.
fn entry(ui: &mut egui::Ui, text: RichText, unavailable: Option<&str>) -> bool {
    let button = ui.add_enabled(unavailable.is_none(), egui::Button::new(text));
    let clicked = button.clicked();
    if clicked {
        ui.close();
    }
    if let Some(reason) = unavailable {
        ui.ctx().accesskit_node_builder(button.id, |node| {
            node.set_description(reason);
        });
        button.on_disabled_hover_text(reason);
    }
    clicked
}
