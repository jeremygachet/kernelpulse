//! "Settings" tab: the list of the parts on the left, one card per part on the right.
//!
//! A control edits the draft of the settings (`App::settings_draft`). [`settle`] applies and
//! saves it as soon as the edit is over: at once for a click, when the pointer is released for a
//! slider, when the field is left for a text. Only an edit that deletes history (a shorter
//! retention) waits for a confirmation. No control has to ask for it, so none can forget it.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::time::Duration;

use eframe::egui::{self, Id, RichText};
use serde::{Deserialize, Serialize};

use super::ai_view::{KeyState, Notice, error_text, provider_name};
use super::help::{HelpTopic, SettingsTopic, help_icon};
use super::local_time::format_local;
use super::settings_save::Outcome;
use super::theme::{self, Level, SCALE_MAX, SCALE_MIN};
use super::{App, Tab, icons, retention_view};
use crate::i18n::{self, tr_key};
use crate::tr;
use kernelpulse_ai::subject::AnalysisKind;
use kernelpulse_core::analyzer::AnomalyKind;
use kernelpulse_core::config::{
    DEFAULT_CLAUDE_MODEL, NotifyPreset, ProviderKind, Responsiveness, Sensitivity, Settings,
    SettingsFault, SettingsRead, ThemePref, UiMode, is_valid_model_name, threshold_range as range,
};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::now_ts;

const MIB: f64 = 1024.0 * 1024.0;
/// Width of the list of parts.
const PARTS_WIDTH: f32 = 190.0;
/// Below this width the list of parts goes above the cards.
const NARROW_WIDTH: f32 = 760.0;
/// Longer lines than this are hard to read.
const CARD_MAX_WIDTH: f32 = 900.0;
/// A card counts as "on screen" for the list of parts once this much of it shows.
const CARD_SHOWN_HEIGHT: f32 = 40.0;
/// How long after a scroll the list of parts shows the card that is now on screen.
const HIGHLIGHT_DELAY: Duration = Duration::from_millis(50);
/// Where the open or folded state of the "Advanced settings" is remembered.
const STORAGE_KEY: &str = "kernelpulse.settings_advanced";

/// A part of the settings: one entry of the list, one card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsPart {
    Appearance,
    Collection,
    History,
    Alerts,
    Notifications,
    Ai,
}

impl SettingsPart {
    /// Every part, in display order.
    pub const ALL: [SettingsPart; 6] = [
        Self::Appearance,
        Self::Collection,
        Self::History,
        Self::Alerts,
        Self::Notifications,
        Self::Ai,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Appearance => tr!("settings.appearance"),
            Self::Collection => tr!("settings.collect"),
            Self::History => tr!("retention.title"),
            Self::Alerts => tr!("settings.alerts"),
            Self::Notifications => tr!("settings.notify"),
            Self::Ai => tr!("settings.ai"),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Appearance => icons::CIRCLE_HALF,
            Self::Collection => icons::TIMER,
            Self::History => icons::CLOCK_COUNTER_CLOCKWISE,
            Self::Alerts => icons::WARNING,
            Self::Notifications => icons::BELL,
            Self::Ai => icons::ROBOT,
        }
    }

    /// The help page of the part; the alerts are explained by the pages of the problems.
    fn topic(self) -> Option<SettingsTopic> {
        match self {
            Self::Appearance => Some(SettingsTopic::Appearance),
            Self::Collection => Some(SettingsTopic::Collector),
            Self::History => Some(SettingsTopic::Retention),
            Self::Alerts => None,
            Self::Notifications => Some(SettingsTopic::Notifications),
            Self::Ai => Some(SettingsTopic::Ai),
        }
    }

    /// Puts the settings this part edits back to their defaults, and nothing else. Two choices
    /// stay because they are not tuning to undo: the language, and a pause in progress.
    fn reset(self, s: &mut Settings) {
        let d = Settings::default();
        match self {
            Self::Appearance => {
                s.theme = d.theme;
                s.text_scale = d.text_scale;
            }
            Self::Collection => {
                s.refresh_ms = d.refresh_ms;
                s.memory_window_secs = d.memory_window_secs;
                s.persist_every_secs = d.persist_every_secs;
                s.persist_top_n = d.persist_top_n;
            }
            Self::History => {
                s.retention = d.retention;
                s.flush_interval_secs = d.flush_interval_secs;
            }
            Self::Alerts => {
                s.thresholds = d.thresholds;
                s.insights = d.insights;
            }
            Self::Notifications => {
                s.notifications = d.notifications;
                s.notification_policy = d.notification_policy;
            }
            Self::Ai => {
                s.ai_provider = d.ai_provider;
                s.ai_models = d.ai_models;
                s.ai_kind_models = d.ai_kind_models;
                s.ai_effort = d.ai_effort;
            }
        }
    }
}

/// State of the settings tab.
#[derive(Default)]
pub struct SettingsUi {
    /// "Advanced settings" opened or folded by the user; a part that is not listed follows the
    /// interface mode.
    advanced: BTreeMap<SettingsPart, bool>,
    /// The part whose card must be brought into view.
    scroll_to: Option<SettingsPart>,
    /// The part highlighted in the list.
    current: Option<SettingsPart>,
    /// The page is still scrolling to the part that was picked: it is not on screen yet.
    reaching: bool,
    /// The draft holds an edit that is not applied yet.
    dirty: bool,
    /// The text field this edit is being typed in: it is over when the field loses the focus.
    edited_field: Option<Id>,
    /// The edit shortens the retention and waits for the answer of the user.
    confirm_shrink: bool,
}

impl SettingsUi {
    fn is_open(&self, part: SettingsPart, mode: UiMode) -> bool {
        self.advanced
            .get(&part)
            .copied()
            .unwrap_or(mode == UiMode::Advanced)
    }

    /// Opens the advanced settings of `part` (its "Custom" choice leads to the values).
    pub(super) fn open_advanced(&mut self, part: SettingsPart) {
        self.advanced.insert(part, true);
    }

    pub(super) fn save(&self, storage: &mut dyn eframe::Storage) {
        match serde_json::to_string(&self.advanced) {
            Ok(text) => storage.set_string(STORAGE_KEY, text),
            Err(e) => log::warn!("cannot save the state of the settings tab: {e}"),
        }
    }

    /// Reads what [`SettingsUi::save`] wrote; anything missing or damaged follows the mode.
    pub(super) fn restore(&mut self, storage: &dyn eframe::Storage) {
        self.advanced = storage
            .get_string(STORAGE_KEY)
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
    }
}

/// A section heading followed by the "?" icon of its help topic. Returns the heading's response.
pub(super) fn heading_with_help(
    ui: &mut egui::Ui,
    text: &str,
    topic: SettingsTopic,
) -> egui::Response {
    ui.horizontal(|ui| {
        let heading = ui.heading(text);
        help_icon(ui, HelpTopic::Settings(topic));
        heading
    })
    .inner
}

/// The permanent helper of a section: a short static text under its heading.
pub(super) fn helper(ui: &mut egui::Ui, topic: SettingsTopic) {
    ui.label(RichText::new(tr_key(topic.helper_key())).weak());
}

/// One row of a settings grid: a label and its control, linked for screen readers.
fn row(ui: &mut egui::Ui, label: &str, control: impl FnOnce(&mut egui::Ui) -> egui::Response) {
    let l = ui.label(label);
    control(ui).labelled_by(l.id);
    ui.end_row();
}

/// A slider that leaves an out-of-range value of the settings file alone until it is moved:
/// opening the page must not change a setting.
fn slider_widget<N: egui::emath::Numeric>(
    value: &mut N,
    range: RangeInclusive<N>,
) -> egui::Slider<'_> {
    egui::Slider::new(value, range).clamping(egui::SliderClamping::Edits)
}

/// Adds a [`slider_widget`] through [`number`].
fn slider<N: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    value: &mut N,
    range: RangeInclusive<N>,
    logarithmic: bool,
) -> egui::Response {
    number(ui, value, |ui, v| {
        ui.add(slider_widget(v, range).logarithmic(logarithmic))
    })
}

/// Adds a number control and writes its value back only when the user changed it. When a
/// field loses the focus, egui reads its rounded text again and clamps it to the range: going
/// through the page with Tab must not change a value of the file. A frame that edits the text
/// as well (the last key and the Enter that ends the edit, in one slow frame) is a real
/// change.
pub(super) fn number<N: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    value: &mut N,
    add: impl FnOnce(&mut egui::Ui, &mut N) -> egui::Response,
) -> egui::Response {
    let mut shown = *value;
    let r = add(ui, &mut shown);
    if shown != *value && (!r.lost_focus() || ui.input(|i| i.events.iter().any(edits_text))) {
        *value = shown;
    }
    r
}

/// Whether the event types, pastes, cuts or deletes text.
fn edits_text(event: &egui::Event) -> bool {
    match event {
        egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Cut => true,
        egui::Event::Key { key, pressed, .. } => {
            *pressed && matches!(key, egui::Key::Backspace | egui::Key::Delete)
        }
        _ => false,
    }
}

/// A grid of [`row`]s.
fn grid(ui: &mut egui::Ui, id: &str, rows: impl FnOnce(&mut egui::Ui)) {
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([16.0, 6.0])
        .show(ui, rows);
}

/// A labelled line of choices (the keys of their texts). Returns the one that was clicked, and
/// where the line is.
pub(super) fn pills<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    label: &str,
    choices: &[(T, &'static str)],
    selected: T,
) -> (Option<T>, egui::Rect) {
    let mut picked = None;
    let line = ui.horizontal_wrapped(|ui| {
        ui.label(label);
        for &(choice, key) in choices {
            if ui
                .selectable_label(selected == choice, tr_key(key))
                .clicked()
            {
                picked = Some(choice);
            }
        }
    });
    (picked, line.response.rect)
}

/// Drops blank model names (the provider default applies) and keeps the Claude API entry the
/// settings promise to have.
pub(super) fn normalize_ai_models(s: &mut Settings) {
    for model in s.ai_models.values_mut() {
        *model = model.trim().to_string();
    }
    s.ai_models.retain(|_, m| !m.is_empty());
    for model in s.ai_kind_models.values_mut() {
        *model = model.trim().to_string();
    }
    s.ai_kind_models.retain(|_, m| !m.is_empty());
    s.ai_models
        .entry(ProviderKind::ClaudeApi)
        .or_insert_with(|| DEFAULT_CLAUDE_MODEL.to_string());
}

/// A state said with an icon and words, coloured as well.
fn status_text(t: &theme::Tokens, level: Level, text: &str) -> RichText {
    RichText::new(format!("{} {text}", level.icon())).color(level.color(t))
}

/// Colored one-line message of the AI section.
fn notice_line(ui: &mut egui::Ui, notice: &Notice) {
    let t = theme::current(ui.ctx());
    let (level, text) = match notice {
        Notice::KeySaved => (Level::Ok, tr!("settings.ai_key_saved").to_string()),
        Notice::KeyDeleted => (Level::Ok, tr!("settings.ai_key_deleted").to_string()),
        Notice::KeySaveFailed(e) => (
            Level::Crit,
            tr!("settings.ai_key_save_failed", error = format!("{e:#}")),
        ),
        Notice::KeyDeleteFailed(e) => (
            Level::Crit,
            tr!("settings.ai_key_delete_failed", error = format!("{e:#}")),
        ),
        Notice::TestOk(detail) => (Level::Ok, tr!("settings.ai_test_ok", detail = detail)),
        Notice::TestFailed(e) => (
            Level::Crit,
            tr!("settings.ai_test_failed", error = error_text(e)),
        ),
    };
    ui.label(status_text(&t, level, &text));
}

/// The start of the next local day (Unix seconds): "until tomorrow". A day lasts 23 to 25 hours
/// around a clock change, which the calendar handles; 24 hours from now if it cannot.
fn tomorrow_ts(now: f64) -> f64 {
    let next_midnight = jiff::Timestamp::from_second(now as i64)
        .ok()
        .and_then(|t| {
            t.to_zoned_datetime(jiff::tz::TimeZone::system())
                .tomorrow()
                .ok()?
                .start_of_day()
                .ok()
        })
        .map(|z| z.timestamp().as_second() as f64);
    next_midnight.unwrap_or(now + 24.0 * 3600.0)
}

// ---------------------------------------------------------------------------------------------
// Applying the edits

/// Applies and saves the edit of the draft once it is over, or asks first when it shortens the
/// retention. Called at every frame, whatever the tab: leaving the page does not lose an edit.
pub(super) fn settle(app: &mut App, ctx: &egui::Context) {
    poll_saves(app, ctx);
    if !app.settings_ui.dirty {
        return;
    }
    // Escape in a field gives the previous value back.
    if !app.settings_ui.confirm_shrink
        && app.settings_ui.edited_field.is_some()
        && ctx.input(|i| i.key_pressed(egui::Key::Escape))
    {
        discard_edit(app, ctx);
        return;
    }
    // Once the question is asked the edit is over: the mouse button and the keys that are down
    // are the answer, and the window must not go away under them.
    if !app.settings_ui.confirm_shrink && app.tab == Tab::Settings && still_editing(app, ctx) {
        return;
    }
    // The edit is over. The file may have been held by another program when the interface
    // started, and been released since: what is in force then is the defaults, and the draft is
    // an edit of the defaults. The file's settings come first, and the edit is not applied.
    // Once the confirmation is open the file is not looked at again at every frame: the answer
    // does it (see `save_live`).
    if !app.settings_ui.confirm_shrink && adopt_file_if_readable(app) {
        ctx.request_repaint();
        app.notify(tr!("settings.reread_not_applied"), false);
        return;
    }
    let shrunk = app
        .settings
        .read()
        .map(|live| retention_view::shrunk_values(&live.retention, &app.settings_draft.retention))
        .unwrap_or_default();
    if shrunk.is_empty() {
        apply(app, ctx);
    } else if app.tour.is_active() {
        // Never a second window over a guided-tour card.
        discard_edit(app, ctx);
        app.notify(tr!("retention.shrink.tour"), true);
    } else {
        app.retention_ui.dismiss_confirmation();
        if !std::mem::replace(&mut app.settings_ui.confirm_shrink, true) {
            // The page behind the window is disabled from the next frame on.
            ctx.request_repaint();
        }
        match retention_view::confirm_shrink_window(ctx, &shrunk) {
            Some(true) => apply(app, ctx),
            Some(false) => discard_edit(app, ctx),
            None => {}
        }
    }
}

/// Whether the value is still moving: a field being typed in, a slider being dragged, an arrow
/// key held on a slider.
fn still_editing(app: &App, ctx: &egui::Context) -> bool {
    match app.settings_ui.edited_field {
        Some(field) => ctx.memory(|m| m.focused()) == Some(field),
        None => ctx.input(|i| i.pointer.any_down() || !i.keys_down.is_empty()),
    }
}

/// Puts the settings in force back in the draft: the whole edit is refused, not only its part
/// that shortens the retention.
fn discard_edit(app: &mut App, ctx: &egui::Context) {
    if let Ok(live) = app.settings.read() {
        app.settings_draft = live.clone();
    }
    app.retention_ui.follow_settings();
    app.settings_ui.dirty = false;
    app.settings_ui.edited_field = None;
    app.settings_ui.confirm_shrink = false;
    ctx.request_repaint();
}

/// Makes the draft the live settings, saves the file and tells the collector.
fn apply(app: &mut App, ctx: &egui::Context) {
    app.settings_ui.dirty = false;
    app.settings_ui.confirm_shrink = false;
    normalize_ai_models(&mut app.settings_draft);
    {
        let Ok(mut live) = app.settings.write() else {
            return;
        };
        if *live == app.settings_draft {
            return;
        }
        *live = app.settings_draft.clone();
    }
    // The theme, the text size and the language show in the next frame.
    ctx.request_repaint();
    i18n::set_lang(app.current_lang());
    save_live(app);
}

/// Writes the settings in force and tells the collector, which reads the file again.
fn save_live(app: &mut App) {
    if adopt_file_if_readable(app) {
        app.notify(tr!("settings.reread_not_applied"), false);
        return;
    }
    let Ok(live) = app.settings.read().map(|live| live.clone()) else {
        return;
    };
    let collector = app.maintenance.clone();
    app.settings_saver.save(live, Some(collector), true);
}

/// Says what became of the writes of the settings.
fn poll_saves(app: &mut App, ctx: &egui::Context) {
    for outcome in app.settings_saver.poll(ctx) {
        // The file now holds settings that were written on purpose.
        if matches!(outcome, Outcome::Saved { .. }) {
            app.set_settings_fault(None);
        }
        match outcome {
            Outcome::Saved { announce: true } => app.notify(tr!("settings.saved"), false),
            Outcome::Saved { announce: false } => {}
            Outcome::SaveFailed(e) => app.notify(tr!("settings.save_failed", error = e), true),
            Outcome::TellFailed(e) => {
                app.notify(tr!("retention.reload_failed", error = e), true);
            }
        }
    }
}

/// The settings file exists but could not be read: says so as long as it lasts, with a way to
/// read it again. What is shown is the defaults, and nothing is saved over the file by itself.
fn unreadable_line(app: &mut App, ui: &mut egui::Ui) {
    let Some(fault) = app.settings_fault() else {
        return;
    };
    let t = theme::current(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        ui.label(status_text(
            &t,
            Level::Crit,
            &tr!("settings.file_unreadable", error = fault.to_string()),
        ));
        if ui.button(tr!("settings.retry")).clicked() {
            read_again(app);
        }
    });
    ui.separator();
}

/// Reads the settings file again. What it holds is adopted, even in part (the invalid fields
/// are the defaults): it is closer to the user's than what is shown. The warning stays while
/// the file is still not right.
fn read_again(app: &mut App) {
    let read = (app.settings_reader)();
    adopt(app, read);
}

/// Makes what was read the settings in force, the draft and the retention page.
fn adopt(app: &mut App, read: SettingsRead) {
    app.set_settings_fault(read.fault);
    if let Ok(mut live) = app.settings.write() {
        *live = read.settings.clone();
    }
    app.settings_draft = read.settings;
    i18n::set_lang(app.current_lang());
    app.retention_ui.follow_settings();
    app.settings_ui.dirty = false;
    app.settings_ui.confirm_shrink = false;
    app.settings_ui.edited_field = None;
}

/// Looks at the settings file again before anything is written while its settings are unknown
/// (the file could not be read, so what is in force is the defaults): when it can be read now
/// it is adopted, and nothing is written over it. Whether it was not read, or is still not,
/// the save goes on, which keeps the old file as `.bad`.
pub(super) fn adopt_file_if_readable(app: &mut App) -> bool {
    if !app
        .settings_fault()
        .is_some_and(|fault| fault.retention_unknown())
    {
        return false;
    }
    let read = (app.settings_reader)();
    if read
        .fault
        .as_ref()
        .is_some_and(SettingsFault::retention_unknown)
    {
        return false;
    }
    adopt(app, read);
    true
}

/// The settings are not in the file: says so as long as it lasts, with a way to try again.
fn unsaved_line(app: &mut App, ui: &mut egui::Ui) {
    if !app.settings_saver.failed {
        return;
    }
    let t = theme::current(ui.ctx());
    ui.horizontal_wrapped(|ui| {
        ui.label(status_text(&t, Level::Crit, tr!("settings.unsaved")));
        if ui.button(tr!("settings.retry")).clicked() {
            save_live(app);
        }
    });
    ui.separator();
}

// ---------------------------------------------------------------------------------------------
// The page

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let was_dirty = app.settings_ui.dirty;
    // The draft is ahead of the live settings only while an edit is in progress.
    if !was_dirty
        && let Ok(live) = app.settings.read()
        && *live != app.settings_draft
    {
        app.settings_draft = live.clone();
    }

    let narrow = ui.available_width() < NARROW_WIDTH;
    if !narrow {
        egui::Panel::left("settings_parts")
            .resizable(false)
            .exact_size(PARTS_WIDTH)
            .show(ui, |ui| {
                ui.add_space(4.0);
                parts_list(app, ui);
            });
    }
    egui::CentralPanel::default().show(ui, |ui| {
        if narrow {
            ui.horizontal_wrapped(|ui| parts_list(app, ui));
            ui.separator();
        }
        unreadable_line(app, ui);
        unsaved_line(app, ui);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width(CARD_MAX_WIDTH.min(ui.available_width()));
                ui.add_enabled_ui(!app.settings_ui.confirm_shrink, |ui| cards(app, ui));
            });
    });

    app.settings_ui.dirty = app
        .settings
        .read()
        .is_ok_and(|live| *live != app.settings_draft);
    let ctx = ui.ctx();
    if app.settings_ui.dirty && !was_dirty {
        // A change made with the mouse down is a drag or a click, even while a field has the
        // focus: it is over when the button is released.
        let typed = ctx.text_edit_focused() && !ctx.input(|i| i.pointer.any_down());
        app.settings_ui.edited_field = typed.then(|| ctx.memory(|m| m.focused())).flatten();
    }
    // A drag that starts after typing ends the typing: both are applied on release.
    if let Some(field) = app.settings_ui.edited_field
        && ctx.dragged_id().is_some_and(|dragged| dragged != field)
    {
        app.settings_ui.edited_field = None;
    }
}

/// The entries of the list of parts; a click brings the card into view.
fn parts_list(app: &mut App, ui: &mut egui::Ui) {
    for part in SettingsPart::ALL {
        let text = format!("{} {}", part.icon(), part.title());
        let selected = app.settings_ui.current == Some(part);
        if ui.selectable_label(selected, text).clicked() {
            app.settings_ui.current = Some(part);
            app.settings_ui.scroll_to = Some(part);
            app.settings_ui.reaching = true;
        }
    }
}

fn cards(app: &mut App, ui: &mut egui::Ui) {
    let mut shown = Vec::new();
    for part in SettingsPart::ALL {
        if card(app, ui, part) {
            shown.push(part);
        }
    }
    // The part that was picked stays highlighted as long as it can be seen: the last ones never
    // reach the top of the page.
    let current = app.settings_ui.current;
    if current.is_some_and(|part| shown.contains(&part)) {
        app.settings_ui.reaching = false;
    } else if !app.settings_ui.reaching {
        let first = shown.first().copied();
        if first != current {
            app.settings_ui.current = first;
            // The list is drawn before the cards. It may lag a little behind a scroll: one frame
            // after it, not one more at each step.
            ui.ctx().request_repaint_after(HIGHLIGHT_DELAY);
        }
    }
}

/// The card of a part. Returns whether enough of it is on screen.
fn card(app: &mut App, ui: &mut egui::Ui, part: SettingsPart) -> bool {
    let t = theme::current(ui.ctx());
    let frame = egui::Frame::new()
        .fill(t.surface)
        .stroke(egui::Stroke::new(1.0, t.border))
        .corner_radius(egui::CornerRadius::same(theme::RADIUS_CARD))
        .inner_margin(egui::Margin::same(12));
    let rect = frame
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            match part.topic() {
                Some(topic) => {
                    heading_with_help(ui, part.title(), topic);
                    helper(ui, topic);
                }
                None => {
                    ui.heading(part.title());
                    ui.label(RichText::new(tr!("settings.alerts.helper")).weak());
                }
            }
            ui.add_space(4.0);
            match part {
                SettingsPart::Appearance => appearance(app, ui),
                SettingsPart::Collection => collection(app, ui),
                SettingsPart::History => retention_view::show(app, ui),
                SettingsPart::Alerts => alerts(app, ui),
                SettingsPart::Notifications => notifications(app, ui),
                SettingsPart::Ai => ai(app, ui),
            }
            ui.add_space(6.0);
            if footer(app, ui, part) {
                ui.add_space(4.0);
                match part {
                    SettingsPart::Appearance => {}
                    SettingsPart::Collection => collection_advanced(app, ui),
                    SettingsPart::History => retention_view::show_advanced(app, ui),
                    SettingsPart::Alerts => alerts_advanced(app, ui),
                    SettingsPart::Notifications => notifications_advanced(app, ui),
                    SettingsPart::Ai => ai_advanced(app, ui),
                }
            }
        })
        .response
        .rect;
    ui.add_space(8.0);
    if app.settings_ui.scroll_to == Some(part) {
        app.settings_ui.scroll_to = None;
        ui.scroll_to_rect(rect, Some(egui::Align::TOP));
    }
    rect.intersect(ui.clip_rect()).height() >= CARD_SHOWN_HEIGHT.min(rect.height())
}

/// The last line of a card: "Advanced settings" and "Restore the defaults". Returns whether the
/// advanced settings are open.
fn footer(app: &mut App, ui: &mut egui::Ui, part: SettingsPart) -> bool {
    let has_advanced = match part {
        SettingsPart::Appearance => false,
        // Claude Code has no model to choose: only the place where it was found.
        SettingsPart::Ai => {
            app.settings_draft.ai_provider != ProviderKind::ClaudeCodeCli
                || app.ai.status.as_ref().is_some_and(|s| s.cli().is_some())
        }
        _ => true,
    };
    let open = has_advanced && app.settings_ui.is_open(part, app.ui_mode());
    ui.horizontal_wrapped(|ui| {
        // Every card shows the same two texts: the accessible names say which card it is.
        if has_advanced {
            let caret = if open {
                icons::CARET_UP
            } else {
                icons::CARET_DOWN
            };
            let toggle = ui.button(format!("{} {caret}", tr!("settings.advanced")));
            ui.ctx().accesskit_node_builder(toggle.id, |node| {
                node.set_label(tr!("settings.advanced.name", part = part.title()));
                node.set_expanded(open);
            });
            if toggle.clicked() {
                app.settings_ui.advanced.insert(part, !open);
            }
        }
        let reset = ui.button(tr!("settings.reset"));
        ui.ctx().accesskit_node_builder(reset.id, |node| {
            node.set_label(tr!("settings.reset.name", part = part.title()));
        });
        if reset.clicked() {
            part.reset(&mut app.settings_draft);
            match part {
                SettingsPart::History => app.retention_ui.follow_settings(),
                // The provider may change: the typed key belonged to the previous one.
                SettingsPart::Ai => app.ai.clear_key_input(),
                _ => {}
            }
        }
    });
    open
}

// ---------------------------------------------------------------------------------------------
// Appearance

fn appearance(app: &mut App, ui: &mut egui::Ui) {
    let d = &mut app.settings_draft;
    grid(ui, "appearance", |ui| {
        ui.label(tr!("settings.theme"));
        ui.horizontal(|ui| {
            for (pref, label) in [
                (ThemePref::System, tr!("settings.theme.system")),
                (ThemePref::Light, tr!("settings.theme.light")),
                (ThemePref::Dark, tr!("settings.theme.dark")),
            ] {
                ui.selectable_value(&mut d.theme, pref, label);
            }
        });
        ui.end_row();
        ui.label(tr!("settings.language"));
        ui.horizontal(|ui| {
            for (choice, label) in [
                (None, tr!("settings.language.auto")),
                (Some(Lang::En), tr!("settings.language.en")),
                (Some(Lang::Fr), tr!("settings.language.fr")),
            ] {
                ui.selectable_value(&mut d.language, choice, label);
            }
        });
        ui.end_row();
        row(ui, tr!("settings.text_size"), |ui| {
            number(ui, &mut d.text_scale, |ui, v| {
                ui.add(
                    slider_widget(v, SCALE_MIN..=SCALE_MAX)
                        .custom_formatter(|v, _| format!("{:.0} %", v * 100.0))
                        .custom_parser(|text| {
                            text.trim()
                                .trim_end_matches('%')
                                .trim()
                                .parse::<f64>()
                                .ok()
                                .map(|v| v / 100.0)
                        }),
                )
            })
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Collection

fn collection(app: &mut App, ui: &mut egui::Ui) {
    let (picked, _) = pills(
        ui,
        tr!("settings.responsiveness"),
        &[
            (Responsiveness::Economy, "settings.responsiveness.economy"),
            (Responsiveness::Balanced, "settings.responsiveness.balanced"),
            (
                Responsiveness::Responsive,
                "settings.responsiveness.responsive",
            ),
            (Responsiveness::Custom, "settings.preset.custom"),
        ],
        Responsiveness::of(&app.settings_draft),
    );
    match picked {
        // "Custom" has no values of its own: it leads to the values.
        Some(Responsiveness::Custom) => {
            app.settings_ui.open_advanced(SettingsPart::Collection);
        }
        Some(level) => level.apply_to(&mut app.settings_draft),
        None => {}
    }
}

fn collection_advanced(app: &mut App, ui: &mut egui::Ui) {
    let d = &mut app.settings_draft;
    grid(ui, "collect", |ui| {
        let mut refresh = d.refresh_ms as f64 / 1000.0;
        row(ui, tr!("settings.refresh"), |ui| {
            let before = refresh;
            let r = slider(ui, &mut refresh, 0.25..=10.0, true);
            if refresh != before {
                d.refresh_ms = (refresh * 1000.0).round() as u64;
            }
            r
        });
        row(ui, tr!("settings.memory_window"), |ui| {
            slider(ui, &mut d.memory_window_secs, 60.0..=3600.0, false)
        });
        row(ui, tr!("settings.persist_every"), |ui| {
            slider(ui, &mut d.persist_every_secs, 1.0..=300.0, true)
        });
        row(ui, tr!("settings.persist_top"), |ui| {
            slider(ui, &mut d.persist_top_n, 5..=200, false)
        });
    });
    if ui.link(tr!("retention.flush.link")).clicked() {
        app.settings_ui.open_advanced(SettingsPart::History);
        app.retention_ui.show_flush_section();
    }
}

// ---------------------------------------------------------------------------------------------
// Alerts

fn alerts(app: &mut App, ui: &mut egui::Ui) {
    let (picked, _) = pills(
        ui,
        tr!("settings.sensitivity"),
        &[
            (Sensitivity::Low, "settings.sensitivity.low"),
            (Sensitivity::Normal, "settings.sensitivity.normal"),
            (Sensitivity::High, "settings.sensitivity.high"),
            (Sensitivity::Custom, "settings.preset.custom"),
        ],
        Sensitivity::of(&app.settings_draft.thresholds),
    );
    if let Some(level) = picked {
        match level.thresholds() {
            Some(thresholds) => app.settings_draft.thresholds = thresholds,
            // "Custom" has no values of its own: it leads to the values.
            None => app.settings_ui.open_advanced(SettingsPart::Alerts),
        }
    }
    // The switch of the whole local analysis (usual ranges, triage, incidents, trends).
    ui.add_space(4.0);
    ui.checkbox(
        &mut app.settings_draft.insights.enabled,
        tr!("settings.insights.enabled"),
    );
    ui.label(RichText::new(tr!("settings.insights.enabled.help")).weak());
}

fn alerts_advanced(app: &mut App, ui: &mut egui::Ui) {
    // Only the lowering of alerts: greyed out, with the reason, while the analysis is off.
    let insights = &mut app.settings_draft.insights;
    ui.add_enabled_ui(insights.enabled, |ui| {
        ui.checkbox(&mut insights.triage, tr!("settings.insights.triage"));
    });
    ui.label(RichText::new(tr!("settings.insights.triage.help")).weak());
    if !insights.enabled {
        ui.label(RichText::new(tr!("settings.insights.triage.needs_analysis")).weak());
    }
    ui.add_space(4.0);
    let t = &mut app.settings_draft.thresholds;
    let group = |ui: &mut egui::Ui, icon: &str, title: &str| {
        ui.add_space(4.0);
        ui.label(theme::semibold(format!("{icon} {title}")));
    };

    group(ui, icons::CPU, tr!("settings.thresholds.cpu"));
    grid(ui, "thresholds_cpu", |ui| {
        row(ui, tr!("settings.cpu_pct"), |ui| {
            slider(ui, &mut t.cpu_sustained_pct, range::CPU_PCT, false)
        });
        row(ui, tr!("settings.for_at_least"), |ui| {
            slider(ui, &mut t.cpu_sustained_secs, range::SUSTAINED_SECS, false)
        });
    });

    group(ui, icons::MEMORY, tr!("settings.thresholds.memory"));
    grid(ui, "thresholds_memory", |ui| {
        row(ui, tr!("settings.mem_warn"), |ui| {
            slider(ui, &mut t.mem_share_warn, range::MEM_SHARE_WARN, false)
        });
        row(ui, tr!("settings.mem_crit"), |ui| {
            slider(ui, &mut t.mem_share_crit, range::MEM_SHARE_CRIT, false)
        });
        row(ui, tr!("settings.leak_window"), |ui| {
            slider(ui, &mut t.leak_window_secs, range::LEAK_WINDOW_SECS, false)
        });
        row(ui, tr!("settings.leak_growth"), |ui| {
            mib_slider(ui, &mut t.leak_min_bytes_per_min, range::LEAK_BYTES_PER_MIN)
        });
    });

    group(ui, icons::HARD_DRIVES, tr!("settings.thresholds.disk"));
    grid(ui, "thresholds_disk", |ui| {
        row(ui, tr!("settings.io_rate"), |ui| {
            mib_slider(ui, &mut t.io_bps, range::IO_BPS)
        });
        row(ui, tr!("settings.for_at_least"), |ui| {
            slider(ui, &mut t.io_sustained_secs, range::SUSTAINED_SECS, false)
        });
    });

    group(
        ui,
        icons::TREE_STRUCTURE,
        tr!("settings.thresholds.processes"),
    );
    grid(ui, "thresholds_processes", |ui| {
        row(ui, tr!("settings.stuck"), |ui| {
            slider(ui, &mut t.stuck_secs, range::STUCK_SECS, false)
        });
        row(ui, tr!("settings.crash_count"), |ui| {
            slider(ui, &mut t.crash_loop_count, range::CRASH_LOOP_COUNT, false)
        });
        row(ui, tr!("settings.crash_window"), |ui| {
            slider(
                ui,
                &mut t.crash_loop_window_secs,
                range::CRASH_LOOP_WINDOW_SECS,
                false,
            )
        });
        row(ui, tr!("settings.max_children"), |ui| {
            slider(ui, &mut t.max_children, range::MAX_CHILDREN, true)
        });
    });
}

/// A slider in MiB over a value kept in bytes.
fn mib_slider(ui: &mut egui::Ui, bytes: &mut f64, range: RangeInclusive<f64>) -> egui::Response {
    let mut mib = *bytes / MIB;
    let before = mib;
    let r = slider(ui, &mut mib, range.start() / MIB..=range.end() / MIB, true);
    if mib != before {
        // Whole bytes: 1.4 MiB is 1468006.4 bytes.
        *bytes = (mib * MIB).round();
    }
    r
}

// ---------------------------------------------------------------------------------------------
// Notifications

/// The general switch (with its warning), the level and the pause.
fn notifications(app: &mut App, ui: &mut egui::Ui) {
    let t = theme::current(ui.ctx());
    let d = &mut app.settings_draft;
    ui.checkbox(&mut d.notifications, tr!("settings.notify_master"));
    if !d.notifications {
        // The security alerts stop with the general switch: said in words and with an icon.
        ui.label(status_text(
            &t,
            Level::Warn,
            tr!("settings.notify_off_warning"),
        ));
    }
    ui.add_enabled_ui(d.notifications, |ui| {
        let (picked, _) = pills(
            ui,
            tr!("settings.notify_preset"),
            &[
                (NotifyPreset::Silent, "settings.notify_preset.silent"),
                (NotifyPreset::Balanced, "settings.notify_preset.balanced"),
                (NotifyPreset::Detailed, "settings.notify_preset.detailed"),
            ],
            d.notification_policy.preset,
        );
        if let Some(preset) = picked {
            d.notification_policy.preset = preset;
        }
        let desc = match d.notification_policy.preset {
            NotifyPreset::Silent => "settings.notify_preset.silent.desc",
            NotifyPreset::Balanced => "settings.notify_preset.balanced.desc",
            NotifyPreset::Detailed => "settings.notify_preset.detailed.desc",
        };
        ui.label(RichText::new(tr_key(desc)).weak());
        ui.add_space(4.0);
        let now = now_ts();
        let active = d.notifications_snoozed_until.filter(|until| *until > now);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("settings.notify_snooze"));
            if ui.button(tr!("settings.notify_snooze_1h")).clicked() {
                d.notifications_snoozed_until = Some(now + 3600.0);
            }
            if ui.button(tr!("settings.notify_snooze_tomorrow")).clicked() {
                d.notifications_snoozed_until = Some(tomorrow_ts(now));
            }
            if let Some(until) = active {
                ui.label(tr!(
                    "settings.notify_snoozed_until",
                    time = format_local(until, "%Y-%m-%d %H:%M")
                ));
                if ui.button(tr!("settings.notify_resume")).clicked() {
                    d.notifications_snoozed_until = None;
                }
            }
        });
        ui.label(RichText::new(tr!("settings.notify_snooze_note")).weak());
    });
}

/// The kinds of problems that notify.
fn notifications_advanced(app: &mut App, ui: &mut egui::Ui) {
    let d = &mut app.settings_draft;
    ui.add_enabled_ui(d.notifications, |ui| {
        ui.label(tr!("settings.notify_kinds"));
        ui.horizontal_wrapped(|ui| {
            // An impersonation has no switch, and a new application is only Info: it never
            // notifies, whatever the level.
            for &kind in AnomalyKind::ALL {
                if matches!(
                    kind,
                    AnomalyKind::Impersonation | AnomalyKind::NewApplication
                ) {
                    continue;
                }
                let mut on = !d.notification_policy.is_muted(kind);
                if ui.checkbox(&mut on, tr_key(kind.label_key())).changed() {
                    d.notification_policy.set_muted(kind, !on);
                }
            }
        });
        ui.label(RichText::new(tr!("settings.notify_kinds_note")).weak());
    });
}

// ---------------------------------------------------------------------------------------------
// AI analysis

/// The provider, its key (kept in the OS keyring, never in the settings) and the connection
/// test. Everything that can block (keyring, network, PATH) runs on a worker thread.
fn ai(app: &mut App, ui: &mut egui::Ui) {
    let lang = app.current_lang();
    let (d, ai) = (&mut app.settings_draft, &mut app.ai);
    ai.poll_job();
    ai.ensure_status(ui.ctx());
    let t = theme::current(ui.ctx());
    let kind = d.ai_provider;
    ui.horizontal_wrapped(|ui| {
        ui.label(tr!("settings.ai_provider"));
        for &choice in ProviderKind::ALL {
            ui.selectable_value(&mut d.ai_provider, choice, provider_name(choice));
        }
    });
    if d.ai_provider != kind {
        // The typed key belongs to the provider it was typed for.
        ai.clear_key_input();
    }

    if kind == ProviderKind::ClaudeCodeCli {
        // Once found, its path is a detail: it is in the advanced settings.
        match ai.status.as_ref() {
            None => {
                ui.label(tr!("settings.ai_checking"));
            }
            Some(s) if s.cli().is_none() => {
                ui.label(status_text(&t, Level::Warn, tr!("settings.ai_cli_missing")));
            }
            Some(_) => {}
        }
        // Claude Code ignores the model of the settings: no model field is offered, and why.
        ui.add(egui::Label::new(RichText::new(tr!("settings.ai_cli_model_note")).weak()).wrap());
    } else {
        ui.horizontal_wrapped(|ui| {
            let label = ui.label(tr!("settings.ai_key"));
            ui.add(
                egui::TextEdit::singleline(&mut ai.key_input)
                    .password(true)
                    .hint_text(tr!("settings.ai_key_hint"))
                    .desired_width(260.0),
            )
            .labelled_by(label.id);
            // The key is a secret: the one value that waits for a button.
            let can_save = !ai.busy() && !ai.key_input.trim().is_empty();
            let save = ui.add_enabled(
                can_save,
                egui::Button::new(format!(
                    "{} {}",
                    icons::FLOPPY_DISK,
                    tr!("settings.ai_key_save")
                )),
            );
            if save.clicked() {
                ai.save_key(ui.ctx(), kind);
            }
            let delete = ui.add_enabled(
                !ai.busy(),
                egui::Button::new(format!(
                    "{} {}",
                    icons::TRASH,
                    tr!("settings.ai_key_delete")
                )),
            );
            if delete.clicked() {
                ai.delete_key(ui.ctx(), kind);
            }
        });
        let state = match ai.status.as_ref().map(|s| s.key(kind)) {
            None => RichText::new(tr!("settings.ai_checking")),
            Some(KeyState::Stored) => status_text(&t, Level::Ok, tr!("settings.ai_key_stored")),
            Some(KeyState::FromEnv) => status_text(&t, Level::Info, tr!("settings.ai_key_env")),
            Some(KeyState::Missing) => status_text(&t, Level::Warn, tr!("settings.ai_key_missing")),
            Some(KeyState::Unavailable) => {
                status_text(&t, Level::Warn, tr!("settings.ai_key_unavailable"))
            }
        };
        ui.label(state);
        ui.label(RichText::new(tr!("settings.ai_key_note")).weak());
    }

    ui.horizontal_wrapped(|ui| {
        let test = ui.add_enabled(
            !ai.busy(),
            egui::Button::new(format!(
                "{} {}",
                icons::ARROWS_CLOCKWISE,
                tr!("settings.ai_test")
            )),
        );
        if test.clicked() {
            ai.test_connection(ui.ctx(), d.clone(), lang);
        }
        if ai.testing {
            ui.label(tr!("settings.ai_testing"));
        } else if let Some(notice) = &ai.notice {
            notice_line(ui, notice);
        }
    });
}

/// The model of the provider, or where its command-line program was found.
fn ai_advanced(app: &mut App, ui: &mut egui::Ui) {
    let t = theme::current(ui.ctx());
    let d = &mut app.settings_draft;
    let kind = d.ai_provider;
    if kind == ProviderKind::ClaudeCodeCli {
        if let Some(path) = app.ai.status.as_ref().and_then(|s| s.cli()) {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr!("settings.ai_cli"));
                let found = tr!("settings.ai_cli_found", path = path.display());
                ui.label(status_text(&t, Level::Ok, &found));
            });
        }
        return;
    }
    grid(ui, "ai", |ui| {
        let mut model = d.ai_models.get(&kind).cloned().unwrap_or_default();
        let default_model = match kind {
            ProviderKind::ClaudeApi => DEFAULT_CLAUDE_MODEL,
            _ => tr!("ai.model_default"),
        };
        row(ui, tr!("settings.ai_model"), |ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut model)
                    .hint_text(default_model)
                    .desired_width(260.0),
            );
            if r.changed() {
                d.ai_models.insert(kind, model.clone());
            }
            r
        });
        // Blank: the model above. The hint shows what that is.
        let provider_model = d
            .ai_models
            .get(&kind)
            .cloned()
            .unwrap_or_else(|| default_model.to_string());
        for analysis in AnalysisKind::ALL {
            let label = match analysis {
                AnalysisKind::Sheet => tr!("settings.ai_kind_model.sheet"),
                AnalysisKind::Alert => tr!("settings.ai_kind_model.alert"),
                AnalysisKind::Report => tr!("settings.ai_kind_model.report"),
            };
            row(ui, label, |ui| {
                let key = Settings::kind_model_key(kind, analysis.key());
                let mut own = d.ai_kind_models.get(&key).cloned().unwrap_or_default();
                ui.vertical(|ui| {
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut own)
                            .hint_text(&provider_model)
                            .desired_width(260.0),
                    );
                    // A name that is not a model name is kept as typed, so that it can be
                    // corrected, and is never used.
                    if !own.trim().is_empty() && !is_valid_model_name(own.trim()) {
                        let hint = tr!("settings.ai_model_invalid");
                        ui.label(status_text(&t, Level::Warn, hint));
                    }
                    if r.changed() {
                        d.ai_kind_models.insert(key, own);
                    }
                    r
                })
                .inner
            });
        }
        if kind == ProviderKind::ClaudeApi {
            row(ui, tr!("settings.ai_effort"), |ui| {
                egui::ComboBox::from_id_salt("effort")
                    .selected_text(d.ai_effort.clone())
                    .show_ui(ui, |ui| {
                        for e in ["low", "medium", "high", "xhigh", "max"] {
                            ui.selectable_value(&mut d.ai_effort, e.to_string(), e);
                        }
                    })
                    .response
            });
        }
    });
}
