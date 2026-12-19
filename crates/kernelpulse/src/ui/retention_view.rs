//! Retention settings: presets, durations per kind of measure and per tier, size ceiling, size
//! estimate, current size and manual purge. Shown as a section of the "Settings" tab.
//!
//! The screen edits the draft of the settings (`App::settings_draft`); `settings_view::settle`
//! applies it, after a confirmation when a duration or the ceiling shrinks. A manual purge goes
//! through `App::maintenance`, never through the database directly.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use eframe::egui::{self, Key, RichText};

use super::help::SettingsTopic;
use super::settings_view::{SettingsPart, number};
use super::tour::{steps, tour_anchor_rect};
use super::{App, icons, local_time, theme, widgets};
use crate::i18n::tr_key;
use crate::tr;
use kernelpulse_core::config::{
    FlushPreset, MAX_FLUSH_INTERVAL_SECS, MIN_FLUSH_INTERVAL_SECS, Settings, SettingsFault,
    SharedFault,
};
use kernelpulse_core::history::purge::DirectMaintenance;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::ipc::{
    FlushReport, MaintenanceReport, MaintenanceRunner, NoWriteControl, PendingInfo, WriteControl,
};
use kernelpulse_core::retention::{
    Preset, RetentionPolicy, Tiers, estimate_db_bytes, estimate_write_bytes_per_day,
};

/// Presets offered, in display order, with the key of their label.
const PRESETS: [(Preset, &str); 4] = [
    (Preset::Light, "retention.preset.light"),
    (Preset::Standard, "retention.preset.standard"),
    (Preset::LongTerm, "retention.preset.long_term"),
    (Preset::Custom, "retention.preset.custom"),
];

/// Flush presets offered, in display order, with the key of their label.
const FLUSH_PRESETS: [(FlushPreset, &str); 4] = [
    (FlushPreset::Realtime, "retention.flush.preset.realtime"),
    (FlushPreset::Balanced, "retention.flush.preset.balanced"),
    (FlushPreset::DiskSaver, "retention.flush.preset.saver"),
    (FlushPreset::Custom, "retention.flush.preset.custom"),
];

/// The write buffer state is asked of the collector at most this often.
const FLUSH_POLL_EVERY: Duration = Duration::from_secs(10);

/// State of the retention section.
pub struct RetentionUi {
    /// `None` until the first frame, when it is derived from the settings.
    preset: Option<Preset>,
    /// The purge confirmation window is open.
    confirm_purge: bool,
    /// Size of the database file, read when the section is first shown and after a purge.
    size_bytes: Option<Option<u64>>,
    /// The manual purge running on a worker thread.
    purge: Option<Receiver<anyhow::Result<MaintenanceReport>>>,
    /// Looks at and drives the write buffer of the collector (W5 plugs the IPC one; tests replace
    /// it with a simulated one). The default says "unavailable".
    pub write_control: Arc<dyn WriteControl>,
    /// The "Custom" write delay pill was chosen or the minutes field edited.
    flush_custom: bool,
    /// Last answer about the write buffer; `Err` = no collector could answer.
    pending: Option<Result<PendingInfo, String>>,
    /// The buffer state being asked of the collector, on a worker thread.
    pending_rx: Option<Receiver<anyhow::Result<PendingInfo>>>,
    /// When the buffer state was last asked for.
    last_poll: Option<Instant>,
    /// Timestamp of the sample that was current when the state was last asked for.
    last_sample_ts: Option<f64>,
    poll_every: Duration,
    /// The state is asked again at the next frame, whatever the throttle (after a write).
    refresh_now: bool,
    /// A write asked for with "Write now", running on a worker thread.
    flush_rx: Option<Receiver<anyhow::Result<FlushReport>>>,
    /// How the last "Write now" ended.
    flush_outcome: Option<Result<FlushReport, String>>,
    /// The settings screen asked to bring the section into view.
    scroll_to_flush: bool,
    /// Write delay (s) of the settings being edited, as of the last frame that drew the section.
    shown_flush_secs: u32,
}

impl Default for RetentionUi {
    fn default() -> Self {
        Self {
            preset: None,
            confirm_purge: false,
            size_bytes: None,
            purge: None,
            write_control: Arc::new(NoWriteControl),
            flush_custom: false,
            pending: None,
            pending_rx: None,
            last_poll: None,
            last_sample_ts: None,
            poll_every: FLUSH_POLL_EVERY,
            refresh_now: false,
            flush_rx: None,
            flush_outcome: None,
            scroll_to_flush: false,
            shown_flush_secs: kernelpulse_core::config::DEFAULT_FLUSH_INTERVAL_SECS,
        }
    }
}

impl RetentionUi {
    /// Closes the purge confirmation without running anything (a guided tour never stacks on
    /// another window).
    pub fn dismiss_confirmation(&mut self) {
        self.confirm_purge = false;
    }

    /// Forgets the "Custom" pills that were chosen: the presets follow the values again.
    pub(super) fn follow_settings(&mut self) {
        self.preset = None;
        self.flush_custom = false;
    }

    /// A manual purge is running.
    pub fn purging(&self) -> bool {
        self.purge.is_some()
    }

    /// The collector is being asked about its write buffer: its answer will repaint.
    pub fn asking_collector(&self) -> bool {
        self.pending_rx.is_some()
    }

    /// Preset currently selected (`Custom` once any value was edited).
    pub fn preset(&self) -> Preset {
        self.preset.unwrap_or(Preset::Custom)
    }

    /// Write delay preset currently selected: `Custom` once the pill was chosen or the minutes
    /// field edited, otherwise the preset whose delay is `secs`.
    fn flush_preset_for(&self, secs: u32) -> FlushPreset {
        if self.flush_custom {
            FlushPreset::Custom
        } else {
            FlushPreset::of(secs)
        }
    }

    /// Write delay preset shown as selected, for the delay of the settings being edited.
    pub fn flush_preset(&self) -> FlushPreset {
        self.flush_preset_for(self.shown_flush_secs)
    }

    /// Changes how often the write buffer state is asked of the collector (tests).
    pub fn set_flush_poll_every(&mut self, every: Duration) {
        self.poll_every = every;
    }

    /// Brings the "Disk writes" section into view at the next frame.
    pub fn show_flush_section(&mut self) {
        self.scroll_to_flush = true;
    }
}

/// Maintenance run in this process when no collector is reachable. It reads the retention policy
/// from the live settings at each run, so a policy saved after start-up is honoured.
pub struct LocalMaintenance {
    pub db_path: PathBuf,
    pub settings: Arc<RwLock<Settings>>,
    /// The settings file could not be read: the policy in `settings` is a guess.
    pub fault: SharedFault,
}

impl MaintenanceRunner for LocalMaintenance {
    fn run_now(&self) -> anyhow::Result<MaintenanceReport> {
        if self
            .fault
            .read()
            .is_ok_and(|f| f.as_ref().is_some_and(SettingsFault::retention_unknown))
        {
            anyhow::bail!("{}", tr!("retention.settings_unread"));
        }
        let policy = self
            .settings
            .read()
            .map(|s| s.retention.clone())
            .unwrap_or_default();
        DirectMaintenance {
            db_path: self.db_path.clone(),
            policy,
        }
        .run_now()
    }

    fn reload_settings(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

/// The preset whose values `policy` has, `Custom` if it matches none.
fn preset_of(policy: &RetentionPolicy) -> Preset {
    [Preset::Light, Preset::Standard, Preset::LongTerm]
        .into_iter()
        .find(|p| RetentionPolicy::preset(*p) == *policy)
        .unwrap_or(Preset::Custom)
}

fn read_size(db_path: &std::path::Path) -> Option<u64> {
    if !db_path.exists() {
        return None;
    }
    Store::open_read_only(db_path)
        .and_then(|s| s.size_bytes())
        .ok()
}

/// One duration field; returns whether it was edited.
fn duration(
    ui: &mut egui::Ui,
    value: &mut u32,
    unit: &'static str,
    label: &egui::Response,
) -> bool {
    let before = *value;
    number(ui, value, |ui, v| {
        ui.add(
            egui::DragValue::new(v)
                .range(1..=3650)
                .clamp_existing_to_range(false)
                .suffix(unit)
                // A whole unit an arrow key.
                .speed(1.0),
        )
    })
    .labelled_by(label.id);
    *value != before
}

fn tiers_row(ui: &mut egui::Ui, name: &str, t: &mut Tiers) -> bool {
    let label = ui.label(name);
    let mut changed = duration(ui, &mut t.raw_hours, tr!("retention.unit.hours"), &label);
    changed |= duration(ui, &mut t.minute_days, tr!("retention.unit.days"), &label);
    changed |= duration(ui, &mut t.hour_days, tr!("retention.unit.days"), &label);
    ui.end_row();
    changed
}

/// Reports the manual purge when it is done. Called at every frame, whatever the tab: the purge
/// itself runs on a worker thread (it deletes rows, may compact the file, or waits for the
/// collector to answer), never in a frame.
pub fn poll(app: &mut App) {
    poll_flush(app);
    let Some(rx) = &app.retention_ui.purge else {
        return;
    };
    let done = match rx.try_recv() {
        Ok(done) => done,
        Err(TryRecvError::Empty) => return,
        Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("the purge thread stopped")),
    };
    app.retention_ui.purge = None;
    match done {
        Ok(report) => {
            app.notify(
                tr!(
                    "retention.purged",
                    rows = report.purged_rows,
                    size = widgets::fmt_bytes(report.size_bytes)
                ),
                false,
            );
            app.retention_ui.size_bytes = Some(Some(report.size_bytes));
        }
        Err(e) => app.notify(
            tr!("retention.purge_failed", error = format!("{e:#}")),
            true,
        ),
    }
}

/// Collects the answers of the worker threads that ask the collector about its write buffer or
/// make it write.
fn poll_flush(app: &mut App) {
    let ui = &mut app.retention_ui;
    if let Some(rx) = &ui.pending_rx {
        match rx.try_recv() {
            Ok(answer) => {
                ui.pending = Some(answer.map_err(|e| format!("{e:#}")));
                ui.pending_rx = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                ui.pending = Some(Err("the status thread stopped".to_string()));
                ui.pending_rx = None;
            }
        }
    }
    if let Some(rx) = &ui.flush_rx {
        let outcome = match rx.try_recv() {
            Ok(done) => done.map_err(|e| format!("{e:#}")),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("the write thread stopped".to_string()),
        };
        ui.flush_rx = None;
        ui.flush_outcome = Some(outcome);
        // What is pending changed: read it again at once, whatever the throttle.
        ui.refresh_now = true;
    }
}

/// The values of `new` that are shorter (or smaller) than in `old`, one sentence each: applying
/// them deletes history at the next cleanup.
pub(super) fn shrunk_values(old: &RetentionPolicy, new: &RetentionPolicy) -> Vec<String> {
    let hours = tr!("retention.unit.hours");
    let days = tr!("retention.unit.days");
    let tiers = |name: &str, old: &Tiers, new: &Tiers| {
        [
            ("retention.tier.raw", old.raw_hours, new.raw_hours, hours),
            (
                "retention.tier.minute",
                old.minute_days,
                new.minute_days,
                days,
            ),
            ("retention.tier.hour", old.hour_days, new.hour_days, days),
        ]
        .map(|(key, from, to, unit)| (format!("{name} - {}", tr_key(key)), from, to, unit))
    };
    let mut values = Vec::new();
    values.extend(tiers(tr!("retention.system"), &old.system, &new.system));
    values.extend(tiers(tr!("retention.process"), &old.process, &new.process));
    for (key, from, to, unit) in [
        (
            "retention.shrink.events",
            old.events_days,
            new.events_days,
            days,
        ),
        (
            "retention.shrink.anomalies",
            old.anomalies_days,
            new.anomalies_days,
            days,
        ),
        (
            "retention.shrink.max_db",
            old.max_db_mb,
            new.max_db_mb,
            tr!("retention.unit.mb"),
        ),
    ] {
        values.push((tr_key(key).to_string(), from, to, unit));
    }
    values
        .into_iter()
        .filter(|(_, from, to, _)| to < from)
        .map(|(name, from, to, unit)| {
            tr!(
                "retention.shrink.value",
                name = name,
                from = format!("{from}{unit}"),
                to = format!("{to}{unit}")
            )
        })
        .collect()
}

/// Wide enough for the title and for one value a line, in both languages.
const CONFIRM_SHRINK_WIDTH: f32 = 460.0;

/// Space kept around the confirmation, inside the window.
const CONFIRM_SHRINK_MARGIN: f32 = 16.0;

/// Asks before a shorter retention is applied, with the values that shrink. Returns the answer
/// once there is one. Modal: the keyboard stays in it, on "Cancel" first.
pub(super) fn confirm_shrink_window(ctx: &egui::Context, shrunk: &[String]) -> Option<bool> {
    let mut answer = None;
    let screen = ctx.content_rect();
    egui::Modal::new(egui::Id::unique("confirm_shrink")).show(ctx, |ui| {
        let width = CONFIRM_SHRINK_WIDTH.min(screen.width() - 2.0 * CONFIRM_SHRINK_MARGIN);
        ui.set_width(width);
        let top = ui.cursor().top();
        ui.heading(tr!("retention.shrink.title"));
        ui.label(tr!("retention.shrink.text"));
        let warning = egui::WidgetText::from(tr!("retention.shrink.warning")).into_galley(
            ui,
            Some(egui::TextWrapMode::Wrap),
            width,
            egui::TextStyle::Body,
        );
        // The list scrolls when the window is short: the warning and the buttons always show.
        let used = ui.cursor().top() - top
            + warning.size().y
            + ui.spacing().interact_size.y
            + 3.0 * ui.spacing().item_spacing.y
            + ui.spacing().menu_margin.sum().y;
        let room = screen.height() - 2.0 * CONFIRM_SHRINK_MARGIN - used;
        egui::ScrollArea::vertical()
            .max_height(room.max(ui.text_style_height(&egui::TextStyle::Body)))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for value in shrunk {
                    ui.label(value);
                }
            });
        ui.label(warning);
        ui.horizontal(|ui| {
            let ok_text = RichText::new(tr!("retention.shrink.ok"))
                .strong()
                .color(theme::current(ctx).crit);
            let ok = ui.button(ok_text);
            let cancel = ui.button(tr!("retention.confirm.cancel"));
            let focused = ui.memory(|m| m.focused());
            if focused != Some(ok.id) && focused != Some(cancel.id) {
                cancel.request_focus();
            }
            if ok.clicked() {
                answer = Some(true);
            }
            if cancel.clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                answer = Some(false);
            }
        });
    });
    answer
}

/// The history part of the settings tab: preset, sizes and manual purge.
pub fn show(app: &mut App, ui: &mut egui::Ui) {
    if app.retention_ui.size_bytes.is_none() {
        app.retention_ui.size_bytes = Some(read_size(&app.db_path));
    }
    let current_size = app.retention_ui.size_bytes.flatten();
    let draft = &mut app.settings_draft;
    let mut selected = app
        .retention_ui
        .preset
        .unwrap_or_else(|| preset_of(&draft.retention));
    // Any edit leaves the preset: the values are now the user's own.
    if selected != Preset::Custom && preset_of(&draft.retention) != selected {
        selected = Preset::Custom;
    }

    let (picked, line) =
        super::settings_view::pills(ui, tr!("retention.preset"), &PRESETS, selected);
    tour_anchor_rect(ui, steps::ANCHOR_RETENTION, line);
    if let Some(preset) = picked {
        selected = preset;
        // "Custom" keeps the current values as a starting point.
        if preset == Preset::Custom {
            app.settings_ui.open_advanced(SettingsPart::History);
        } else {
            draft.retention = RetentionPolicy::preset(preset);
        }
    }
    app.retention_ui.preset = Some(selected);

    match current_size {
        Some(bytes) => ui.label(tr!("retention.current", size = widgets::fmt_bytes(bytes))),
        None => ui.label(tr!("retention.current_unknown")),
    };
    let estimate = estimate_db_bytes(
        &draft.retention,
        draft.persist_every_secs,
        draft.persist_process_secs as f64,
        draft.persist_top_n,
    );
    ui.label(tr!(
        "retention.estimate",
        size = widgets::fmt_bytes(estimate)
    ));
    if estimate > u64::from(draft.retention.max_db_mb) * 1024 * 1024 {
        ui.label(
            RichText::new(tr!("retention.estimate_capped")).color(theme::current(ui.ctx()).warn),
        );
    }

    ui.horizontal_wrapped(|ui| {
        let purge = format!("{} {}", super::icons::TRASH, tr!("retention.purge"));
        let idle = !app.retention_ui.purging();
        // Never a second window over a guided-tour card.
        if ui.add_enabled(idle, egui::Button::new(purge)).clicked() && !app.tour.is_active() {
            app.retention_ui.confirm_purge = true;
        }
        if idle {
            ui.label(RichText::new(tr!("retention.purge_hint")).weak());
        } else {
            ui.spinner();
            ui.label(tr!("retention.purging"));
        }
    });
    confirm_window(app, ui.ctx());
}

/// The advanced history settings: every duration, the size ceiling and the disk writes.
pub fn show_advanced(app: &mut App, ui: &mut egui::Ui) {
    let retention = &mut app.settings_draft.retention;
    let mut edited = false;
    egui::Grid::new("retention_tiers")
        .num_columns(4)
        .spacing([16.0, 6.0])
        .show(ui, |ui| {
            for key in [
                "retention.tier.kept",
                "retention.tier.raw",
                "retention.tier.minute",
                "retention.tier.hour",
            ] {
                ui.label(RichText::new(tr_key(key)).strong());
            }
            ui.end_row();
            edited |= tiers_row(ui, tr!("retention.system"), &mut retention.system);
            edited |= tiers_row(ui, tr!("retention.process"), &mut retention.process);
        });
    egui::Grid::new("retention_others")
        .num_columns(2)
        .spacing([16.0, 6.0])
        .show(ui, |ui| {
            for (key, days) in [
                ("retention.events", &mut retention.events_days),
                ("retention.anomalies", &mut retention.anomalies_days),
            ] {
                let l = ui.label(tr_key(key));
                edited |= duration(ui, days, tr!("retention.unit.days"), &l);
                ui.end_row();
            }
            let l = ui.label(tr!("retention.max_db"));
            let before = retention.max_db_mb;
            number(ui, &mut retention.max_db_mb, |ui, v| {
                ui.add(
                    egui::DragValue::new(v)
                        .range(10..=100_000)
                        .clamp_existing_to_range(false)
                        .speed(5.0),
                )
            })
            .labelled_by(l.id);
            edited |= retention.max_db_mb != before;
            ui.end_row();
        });
    if edited {
        app.retention_ui.preset = Some(Preset::Custom);
    }
    flush_section(app, ui);
}

/// Confirmation of the manual purge; runs it once confirmed.
fn confirm_window(app: &mut App, ctx: &egui::Context) {
    if !app.retention_ui.confirm_purge {
        return;
    }
    let mut run = false;
    let mut close = false;
    egui::Window::new(tr!("retention.confirm.title"))
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.label(tr!("retention.confirm.text"));
            ui.horizontal(|ui| {
                let ok = RichText::new(tr!("retention.confirm.ok"))
                    .strong()
                    .color(theme::current(ctx).crit);
                if ui.button(ok).clicked() {
                    run = true;
                }
                if ui.button(tr!("retention.confirm.cancel")).clicked()
                    || ui.input(|i| i.key_pressed(Key::Escape))
                {
                    close = true;
                }
            });
        });
    if run && !app.retention_ui.purging() {
        let maintenance = app.maintenance.clone();
        let ctx = ctx.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(maintenance.run_now());
            ctx.request_repaint();
        });
        app.retention_ui.purge = Some(rx);
        close = true;
    }
    if close {
        app.retention_ui.confirm_purge = false;
    }
}

/// The delay as a short text: whole minutes ("5 min") or seconds ("30 s", "90 s").
fn fmt_delay(secs: u32) -> String {
    if secs >= 60 && secs.is_multiple_of(60) {
        format!("{} min", secs / 60)
    } else {
        format!("{secs} s")
    }
}

/// Asks the collector about its write buffer when a new sample arrived (at most every
/// `poll_every`), on a worker thread. Called only while the section is on screen.
fn poll_pending_if_due(app: &mut App, ctx: &egui::Context) {
    let sample_ts = app
        .collector
        .shared
        .lock()
        .map_or(0.0, |s| s.snapshot.system.ts);
    let ui = &mut app.retention_ui;
    if ui.pending_rx.is_some() {
        return;
    }
    let new_sample = ui.last_sample_ts != Some(sample_ts);
    let throttled = ui.last_poll.is_some_and(|t| t.elapsed() < ui.poll_every);
    let due = ui.last_poll.is_none() || ui.refresh_now || (new_sample && !throttled);
    if !due {
        return;
    }
    ui.refresh_now = false;
    ui.last_poll = Some(Instant::now());
    ui.last_sample_ts = Some(sample_ts);
    let control = ui.write_control.clone();
    let ctx = ctx.clone();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(control.pending());
        ctx.request_repaint();
    });
    ui.pending_rx = Some(rx);
}

/// Starts "Write now" on a worker thread.
fn start_flush(app: &mut App, ctx: &egui::Context) {
    let ui = &mut app.retention_ui;
    if ui.flush_rx.is_some() {
        return;
    }
    ui.flush_outcome = None;
    let control = ui.write_control.clone();
    let ctx = ctx.clone();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(control.flush_now());
        ctx.request_repaint();
    });
    ui.flush_rx = Some(rx);
}

/// "Disk writes" section: how long measurements stay in memory before they are written, what
/// waits now, and "Write now". The collector applies a new delay without a restart.
fn flush_section(app: &mut App, ui: &mut egui::Ui) {
    let ctx = ui.ctx().clone();
    poll_pending_if_due(app, &ctx);
    let t = theme::current(&ctx);

    ui.add_space(8.0);
    // The permanent explanation of this section is `retention.flush.help` below; the "?" icon
    // only opens the help page that points here.
    let heading = super::settings_view::heading_with_help(
        ui,
        tr!("retention.flush.title"),
        SettingsTopic::Flush,
    );
    if std::mem::take(&mut app.retention_ui.scroll_to_flush) {
        heading.scroll_to_me(Some(egui::Align::TOP));
    }
    ui.label(RichText::new(tr!("retention.flush.intro")).weak());

    // Preset pills, then the value in minutes.
    let draft = &mut app.settings_draft;
    let flush_ui = &mut app.retention_ui;
    let selected = flush_ui.flush_preset_for(draft.flush_interval_secs);
    ui.horizontal_wrapped(|ui| {
        for (preset, key) in FLUSH_PRESETS {
            let label = crate::i18n::tr_key(key);
            if ui.selectable_label(selected == preset, label).clicked() {
                match preset.secs() {
                    Some(secs) => {
                        draft.flush_interval_secs = secs;
                        flush_ui.flush_custom = false;
                    }
                    // "Custom" keeps the current value as a starting point.
                    None => flush_ui.flush_custom = true,
                }
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        let label = ui.label(tr!("retention.flush.minutes"));
        let mut minutes = f64::from(draft.flush_interval_secs) / 60.0;
        let before = minutes;
        number(ui, &mut minutes, |ui, v| {
            ui.add(
                egui::DragValue::new(v)
                    .range(
                        f64::from(MIN_FLUSH_INTERVAL_SECS) / 60.0
                            ..=f64::from(MAX_FLUSH_INTERVAL_SECS) / 60.0,
                    )
                    .clamp_existing_to_range(false)
                    .max_decimals(1)
                    .speed(0.1)
                    .suffix(tr!("retention.flush.unit.min")),
            )
        })
        .labelled_by(label.id);
        if minutes != before {
            draft.flush_interval_secs = ((minutes * 60.0).round() as u32)
                .clamp(MIN_FLUSH_INTERVAL_SECS, MAX_FLUSH_INTERVAL_SECS);
            flush_ui.flush_custom = true;
        }
    });
    flush_ui.shown_flush_secs = draft.flush_interval_secs;

    // Permanent help: what the delay costs in case of a crash.
    let delay = fmt_delay(draft.flush_interval_secs);
    ui.label(RichText::new(tr!("retention.flush.help", delay = delay)).weak());
    let estimate = estimate_write_bytes_per_day(
        &draft.retention,
        draft.flush_interval_secs,
        draft.persist_every_secs,
        draft.persist_process_secs as f64,
        draft.persist_top_n,
    );
    ui.label(tr!(
        "retention.flush.estimate",
        size = widgets::fmt_bytes(estimate)
    ));

    // Status: icon and sentence, never the colour alone.
    let pending = app.retention_ui.pending.clone();
    let mut write_now = false;
    let mut copy_path = false;
    match &pending {
        None => {}
        Some(Err(_)) => {
            ui.label(
                RichText::new(format!(
                    "{} {}",
                    theme::Level::Info.icon(),
                    tr!("retention.flush.no_collector")
                ))
                .color(theme::Level::Info.color(&t)),
            );
        }
        Some(Ok(info)) => {
            let failing = info.last_error.is_some();
            if let Some(error) = &info.last_error {
                let level = theme::Level::Warn;
                ui.label(
                    RichText::new(format!(
                        "{} {}",
                        level.icon(),
                        tr!(
                            "retention.flush.failed",
                            error = error,
                            dropped = info.dropped_total
                        )
                    ))
                    .color(level.color(&t)),
                );
            } else {
                // Absolute time, no countdown: nothing is redrawn continuously.
                let time = local_time::format_local(info.next_flush_ts, "%H:%M");
                ui.label(format!(
                    "{} {}",
                    icons::TIMER,
                    tr!("retention.flush.pending", count = info.rows, time = time)
                ));
            }
            ui.horizontal_wrapped(|ui| {
                let busy = app.retention_ui.flush_rx.is_some();
                let can_write = !busy && info.rows > 0;
                let text = if busy {
                    tr!("retention.flush.writing")
                } else {
                    tr!("retention.flush.write_now")
                };
                let button = ui.add_enabled(can_write, egui::Button::new(text));
                if button.clicked() {
                    write_now = true;
                }
                if !busy && info.rows == 0 {
                    button.on_disabled_hover_text(tr!("retention.flush.nothing"));
                }
                if failing {
                    let text = format!("{} {}", icons::COPY, tr!("retention.flush.copy_path"));
                    if ui.button(text).clicked() {
                        copy_path = true;
                    }
                }
                match &app.retention_ui.flush_outcome {
                    Some(Ok(report)) => {
                        ui.label(tr!(
                            "retention.flush.written",
                            time = local_time::format_local(report.at_ts, "%H:%M"),
                            count = report.rows_written
                        ));
                    }
                    Some(Err(error)) => {
                        let level = theme::Level::Warn;
                        ui.label(
                            RichText::new(format!(
                                "{} {}",
                                level.icon(),
                                tr!("retention.flush.write_error", error = error)
                            ))
                            .color(level.color(&t)),
                        );
                    }
                    None => {}
                }
            });
        }
    }
    if write_now {
        start_flush(app, &ctx);
    }
    if copy_path {
        let dir = app.db_path.parent().map(|p| p.display().to_string());
        ctx.copy_text(dir.unwrap_or_default());
        app.notify(tr!("retention.flush.path_copied"), false);
    }
}
