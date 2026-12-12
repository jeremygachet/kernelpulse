//! Owned by T14.
//!
//! Retention settings: presets, durations per kind of measure and per tier, size ceiling, size
//! estimate, current size and manual purge. Shown as a section of the "Settings" tab.
//!
//! The screen edits the draft of the settings (`App::settings_draft`); it is applied when the
//! user saves. A manual purge goes through `App::maintenance`, never through the database
//! directly.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, RwLock};

use eframe::egui::{self, Key, RichText};

use super::{App, theme, widgets};
use crate::tr;
use kernelpulse_core::config::Settings;
use kernelpulse_core::history::purge::DirectMaintenance;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::ipc::{MaintenanceReport, MaintenanceRunner};
use kernelpulse_core::retention::{Preset, RetentionPolicy, Tiers, estimate_db_bytes};

/// Presets offered, in display order, with the key of their label.
const PRESETS: [(Preset, &str); 4] = [
    (Preset::Light, "retention.preset.light"),
    (Preset::Standard, "retention.preset.standard"),
    (Preset::LongTerm, "retention.preset.long_term"),
    (Preset::Custom, "retention.preset.custom"),
];

/// State of the retention section.
#[derive(Default)]
pub struct RetentionUi {
    /// `None` until the first frame, when it is derived from the settings.
    preset: Option<Preset>,
    /// The purge confirmation window is open.
    confirm_purge: bool,
    /// Size of the database file, read when the section is first shown and after a purge.
    size_bytes: Option<Option<u64>>,
    /// The manual purge running on a worker thread.
    purge: Option<Receiver<anyhow::Result<MaintenanceReport>>>,
}

impl RetentionUi {
    /// A manual purge is running.
    pub fn purging(&self) -> bool {
        self.purge.is_some()
    }

    /// Preset currently selected (`Custom` once any value was edited).
    pub fn preset(&self) -> Preset {
        self.preset.unwrap_or(Preset::Custom)
    }
}

/// Maintenance run in this process when no collector is reachable. It reads the retention policy
/// from the live settings at each run, so a policy saved after start-up is honoured.
pub struct LocalMaintenance {
    pub db_path: PathBuf,
    pub settings: Arc<RwLock<Settings>>,
}

impl MaintenanceRunner for LocalMaintenance {
    fn run_now(&self) -> anyhow::Result<MaintenanceReport> {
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
    let r = ui
        .add(
            egui::DragValue::new(value)
                .range(1..=3650)
                .suffix(unit)
                .speed(0.2),
        )
        .labelled_by(label.id);
    r.changed()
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

/// Section of the settings tab.
pub fn show(app: &mut App, ui: &mut egui::Ui) {
    if app.retention_ui.size_bytes.is_none() {
        app.retention_ui.size_bytes = Some(read_size(&app.db_path));
    }
    let current_size = app.retention_ui.size_bytes.flatten();
    let mut selected = app
        .retention_ui
        .preset
        .unwrap_or_else(|| preset_of(&app.settings_draft.retention));
    let mut ask_purge = false;

    ui.heading(tr!("retention.title"));
    ui.label(RichText::new(tr!("retention.intro")).weak());

    let draft = &mut app.settings_draft;
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(tr!("retention.preset"));
        for (preset, key) in PRESETS {
            let label = crate::i18n::tr_key(key);
            if ui.selectable_label(selected == preset, label).clicked() {
                picked = Some(preset);
            }
        }
    });
    if let Some(preset) = picked {
        selected = preset;
        // "Custom" keeps the current values as a starting point.
        if preset != Preset::Custom {
            draft.retention = RetentionPolicy::preset(preset);
        }
    }

    let mut edited = false;
    egui::Grid::new("retention_tiers")
        .num_columns(4)
        .spacing([16.0, 6.0])
        .show(ui, |ui| {
            ui.label("");
            ui.label(RichText::new(tr!("retention.tier.raw")).strong());
            ui.label(RichText::new(tr!("retention.tier.minute")).strong());
            ui.label(RichText::new(tr!("retention.tier.hour")).strong());
            ui.end_row();
            edited |= tiers_row(ui, tr!("retention.system"), &mut draft.retention.system);
            edited |= tiers_row(ui, tr!("retention.process"), &mut draft.retention.process);
        });
    egui::Grid::new("retention_others")
        .num_columns(2)
        .spacing([16.0, 6.0])
        .show(ui, |ui| {
            let l = ui.label(tr!("retention.events"));
            edited |= ui
                .add(
                    egui::DragValue::new(&mut draft.retention.events_days)
                        .range(1..=3650)
                        .suffix(tr!("retention.unit.days")),
                )
                .labelled_by(l.id)
                .changed();
            ui.end_row();
            let l = ui.label(tr!("retention.anomalies"));
            edited |= ui
                .add(
                    egui::DragValue::new(&mut draft.retention.anomalies_days)
                        .range(1..=3650)
                        .suffix(tr!("retention.unit.days")),
                )
                .labelled_by(l.id)
                .changed();
            ui.end_row();
            let l = ui.label(tr!("retention.max_db"));
            edited |= ui
                .add(
                    egui::DragValue::new(&mut draft.retention.max_db_mb)
                        .range(10..=100_000)
                        .speed(5.0),
                )
                .labelled_by(l.id)
                .changed();
            ui.end_row();
        });
    // Any edit leaves the preset: the values are now the user's own. A preset that is selected
    // while the values differ from it (changed elsewhere) also falls back to Custom.
    if edited || (selected != Preset::Custom && preset_of(&draft.retention) != selected) {
        selected = Preset::Custom;
    }

    let estimate = estimate_db_bytes(
        &draft.retention,
        draft.persist_every_secs,
        draft.persist_process_secs as f64,
        draft.persist_top_n,
    );
    ui.add_space(4.0);
    ui.label(tr!(
        "retention.estimate",
        size = widgets::fmt_bytes(estimate)
    ));
    if estimate > u64::from(draft.retention.max_db_mb) * 1024 * 1024 {
        ui.label(
            RichText::new(tr!("retention.estimate_capped")).color(theme::current(ui.ctx()).warn),
        );
    }
    match current_size {
        Some(bytes) => ui.label(tr!("retention.current", size = widgets::fmt_bytes(bytes))),
        None => ui.label(tr!("retention.current_unknown")),
    };

    ui.horizontal(|ui| {
        let purge = format!("{} {}", super::icons::TRASH, tr!("retention.purge"));
        let idle = !app.retention_ui.purging();
        if ui.add_enabled(idle, egui::Button::new(purge)).clicked() {
            ask_purge = true;
        }
        if idle {
            ui.label(RichText::new(tr!("retention.purge_hint")).weak());
        } else {
            ui.spinner();
            ui.label(tr!("retention.purging"));
        }
    });

    app.retention_ui.preset = Some(selected);
    if ask_purge {
        app.retention_ui.confirm_purge = true;
    }
    confirm_window(app, ui.ctx());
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
