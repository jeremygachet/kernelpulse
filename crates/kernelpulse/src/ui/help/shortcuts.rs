//! The single table of keyboard shortcuts.
//!
//! [`ALL`] drives the input loop of the application (`App::shortcuts`), generates the shortcut
//! hints of the status bar and feeds the shortcut sheet of the Help panel: the three cannot
//! drift apart. The keys of the guided tour are listed with their own scope; the tour itself
//! gives them their behaviour.

use eframe::egui::{self, InputState, Key, RichText};

use crate::i18n;
use crate::tr;

/// Where a shortcut is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutScope {
    /// Everywhere, in both interface modes.
    Always,
    /// In the advanced mode only (the simple mode has no keyboard shortcuts of the table).
    Advanced,
    /// In the advanced mode, on the Processes tab.
    Processes,
    /// While the Help panel is open.
    HelpOpen,
    /// While the guided tour runs.
    TourActive,
}

impl ShortcutScope {
    fn label(self) -> &'static str {
        match self {
            ShortcutScope::Always => "help.scope.always",
            ShortcutScope::Advanced => "help.scope.advanced",
            ShortcutScope::Processes => "help.scope.processes",
            ShortcutScope::HelpOpen => "help.scope.help",
            ShortcutScope::TourActive => "help.scope.tour",
        }
    }
}

/// What a shortcut does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutAction {
    OpenHelp,
    CloseHelp,
    FocusSearch,
    ToggleTree,
    ReverseSort,
    Terminate,
    Kill,
    TourNext,
    TourPrevious,
    TourSkip,
}

/// One row of the table.
#[derive(Debug, Clone, Copy)]
pub struct Shortcut {
    pub key: Key,
    /// Needs the platform's command modifier (Ctrl on Windows and Linux).
    pub command: bool,
    pub scope: ShortcutScope,
    pub action: ShortcutAction,
    /// Catalog key of the label of the action.
    pub label: &'static str,
    /// Shown in the status bar.
    pub in_status_bar: bool,
    /// Ignored while a text field has the keyboard focus (the key edits the text then).
    pub blocked_while_typing: bool,
}

impl Shortcut {
    const fn new(
        key: Key,
        scope: ShortcutScope,
        action: ShortcutAction,
        label: &'static str,
    ) -> Self {
        Self {
            key,
            command: false,
            scope,
            action,
            label,
            in_status_bar: false,
            blocked_while_typing: false,
        }
    }

    const fn command(mut self) -> Self {
        self.command = true;
        self
    }

    const fn status_bar(mut self) -> Self {
        self.in_status_bar = true;
        self
    }

    const fn not_while_typing(mut self) -> Self {
        self.blocked_while_typing = true;
        self
    }

    /// Whether the key of this shortcut was pressed this frame.
    pub fn pressed(&self, input: &InputState) -> bool {
        input.key_pressed(self.key) && (!self.command || input.modifiers.command)
    }

    /// The key as the user reads it, in the current language.
    pub fn key_text(&self) -> String {
        let name = match self.key {
            Key::Delete => i18n::tr_key("common.key.delete").to_string(),
            Key::Enter => i18n::tr_key("help.key.enter").to_string(),
            Key::Escape => i18n::tr_key("help.key.escape").to_string(),
            Key::ArrowLeft => i18n::tr_key("help.key.left").to_string(),
            Key::ArrowRight => i18n::tr_key("help.key.right").to_string(),
            other => other.name().to_string(),
        };
        if self.command {
            format!("Ctrl+{name}")
        } else {
            name
        }
    }
}

/// Every keyboard shortcut of the application.
pub const ALL: &[Shortcut] = &[
    Shortcut::new(
        Key::F1,
        ShortcutScope::Always,
        ShortcutAction::OpenHelp,
        "help.shortcut.help",
    )
    .status_bar(),
    Shortcut::new(
        Key::Escape,
        ShortcutScope::HelpOpen,
        ShortcutAction::CloseHelp,
        "help.shortcut.close_help",
    ),
    Shortcut::new(
        Key::F3,
        ShortcutScope::Advanced,
        ShortcutAction::FocusSearch,
        "common.key.search",
    )
    .status_bar(),
    Shortcut::new(
        Key::F,
        ShortcutScope::Advanced,
        ShortcutAction::FocusSearch,
        "common.key.search",
    )
    .command(),
    Shortcut::new(
        Key::F5,
        ShortcutScope::Advanced,
        ShortcutAction::ToggleTree,
        "common.key.tree",
    )
    .status_bar(),
    Shortcut::new(
        Key::F6,
        ShortcutScope::Advanced,
        ShortcutAction::ReverseSort,
        "common.key.reverse_sort",
    )
    .status_bar(),
    Shortcut::new(
        Key::Delete,
        ShortcutScope::Processes,
        ShortcutAction::Terminate,
        "common.key.terminate",
    )
    .status_bar()
    .not_while_typing(),
    Shortcut::new(
        Key::F9,
        ShortcutScope::Processes,
        ShortcutAction::Kill,
        "common.key.kill",
    )
    .status_bar()
    .not_while_typing(),
    Shortcut::new(
        Key::Enter,
        ShortcutScope::TourActive,
        ShortcutAction::TourNext,
        "help.shortcut.tour_next",
    ),
    Shortcut::new(
        Key::ArrowRight,
        ShortcutScope::TourActive,
        ShortcutAction::TourNext,
        "help.shortcut.tour_next",
    ),
    Shortcut::new(
        Key::ArrowLeft,
        ShortcutScope::TourActive,
        ShortcutAction::TourPrevious,
        "help.shortcut.tour_previous",
    ),
    Shortcut::new(
        Key::Escape,
        ShortcutScope::TourActive,
        ShortcutAction::TourSkip,
        "help.shortcut.tour_skip",
    ),
];

/// One row of the shortcut sheet, as text in the current language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetRow {
    pub key: String,
    pub action: String,
    pub scope: String,
}

/// The rows of the shortcut sheet: one per entry of [`ALL`], in the same order.
pub fn sheet_rows() -> Vec<SheetRow> {
    ALL.iter()
        .map(|s| SheetRow {
            key: s.key_text(),
            action: i18n::tr_key(s.label).to_string(),
            scope: i18n::tr_key(s.scope.label()).to_string(),
        })
        .collect()
}

/// Draws the shortcut sheet.
pub fn sheet(ui: &mut egui::Ui) {
    egui::Grid::new("help_shortcut_sheet")
        .num_columns(3)
        .spacing([16.0, 6.0])
        .striped(true)
        .show(ui, |ui| {
            ui.label(RichText::new(tr!("help.sheet.key")).strong());
            ui.label(RichText::new(tr!("help.sheet.action")).strong());
            ui.label(RichText::new(tr!("help.sheet.scope")).strong());
            ui.end_row();
            for row in sheet_rows() {
                ui.label(RichText::new(row.key).monospace());
                ui.label(row.action);
                ui.label(row.scope);
                ui.end_row();
            }
        });
}
