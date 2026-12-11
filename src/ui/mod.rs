//! Interface graphique (egui / eframe).

mod ai_view;
mod history_view;
mod process_view;
mod settings_view;
pub mod widgets;

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, RwLock};
use std::time::Instant;

use eframe::egui::{self, Key, RichText};

use crate::actions::Action;
use crate::collector::Collector;
use crate::config::Settings;
use crate::history::store::default_db_path;
use crate::model::{Pid, Snapshot};

/// Key under which the height of the meters panel of the Processes tab is stored in the egui
/// context, so that layout tests can check it.
const METERS_HEIGHT_KEY: &str = "kernelpulse.meters_panel_height";

/// Height (in points) of the meters panel of the Processes tab, as laid out in the last frame.
pub fn meters_panel_height(ctx: &egui::Context) -> Option<f32> {
    ctx.data(|d| d.get_temp(egui::Id::unique(METERS_HEIGHT_KEY)))
}

fn store_meters_panel_height(ctx: &egui::Context, height: f32) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(METERS_HEIGHT_KEY), height));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Processes,
    Problems,
    History,
    Ai,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Pid,
    User,
    Priority,
    State,
    Cpu,
    Mem,
    Threads,
    Read,
    Write,
    Time,
    Name,
}

/// Action request awaiting confirmation.
pub struct PendingAction {
    pub pid: Pid,
    pub name: String,
    pub action: Action,
}

pub struct App {
    pub settings: Arc<RwLock<Settings>>,
    pub collector: Collector,
    /// History database read by the History and AI tabs.
    pub db_path: PathBuf,
    pub tab: Tab,
    // Process view
    pub filter: String,
    pub focus_filter: bool,
    pub tree: bool,
    pub sort: SortKey,
    pub sort_desc: bool,
    pub selected: Option<Pid>,
    pub pending: Option<PendingAction>,
    pub nice_value: i32,
    pub status: Option<(String, bool, Instant)>,
    // Autres onglets
    pub history: history_view::HistoryUi,
    pub ai: ai_view::AiUi,
    pub settings_draft: Settings,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        let settings = Settings::load();
        let draft = settings.clone();
        let settings = Arc::new(RwLock::new(settings));
        let db_path = default_db_path();
        let collector = Collector::spawn(settings.clone(), cc.egui_ctx.clone(), db_path.clone());
        Self::with_parts(settings, draft, collector, db_path)
    }

    /// App for tests: no `CreationContext`, no collector thread, and neither the real settings
    /// nor the real history database are touched.
    pub fn new_for_test(settings: Settings, snapshot: Snapshot, db_path: PathBuf) -> Self {
        let draft = settings.clone();
        Self::with_parts(
            Arc::new(RwLock::new(settings)),
            draft,
            Collector::fixed(snapshot),
            db_path,
        )
    }

    fn with_parts(
        settings: Arc<RwLock<Settings>>,
        draft: Settings,
        collector: Collector,
        db_path: PathBuf,
    ) -> Self {
        Self {
            settings,
            collector,
            db_path,
            tab: Tab::Processes,
            filter: String::new(),
            focus_filter: false,
            tree: false,
            sort: SortKey::Cpu,
            sort_desc: true,
            selected: None,
            pending: None,
            nice_value: 0,
            status: None,
            history: history_view::HistoryUi::default(),
            ai: ai_view::AiUi::default(),
            settings_draft: draft,
        }
    }

    pub fn notify(&mut self, msg: impl Into<String>, error: bool) {
        self.status = Some((msg.into(), error, Instant::now()));
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        ctx.input(|i| {
            if i.key_pressed(Key::F3) || (i.modifiers.command && i.key_pressed(Key::F)) {
                self.tab = Tab::Processes;
                self.focus_filter = true;
            }
            if i.key_pressed(Key::F5) {
                self.tree = !self.tree;
            }
            if i.key_pressed(Key::F6) {
                self.sort_desc = !self.sort_desc;
            }
        });
        let (f9, del) = ctx.input(|i| (i.key_pressed(Key::F9), i.key_pressed(Key::Delete)));
        if (f9 || del)
            && self.pending.is_none()
            && self.tab == Tab::Processes
            && let Some(pid) = self.selected
        {
            let name = {
                let g = self.collector.shared.lock().ok();
                g.and_then(|g| {
                    g.snapshot
                        .processes
                        .iter()
                        .find(|p| p.pid == pid)
                        .map(|p| p.name.clone())
                })
                .unwrap_or_default()
            };
            let action = if f9 { Action::Kill } else { Action::Terminate };
            self.pending = Some(PendingAction { pid, name, action });
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let (problems, critical) = self
            .collector
            .shared
            .lock()
            .map(|g| {
                let a = &g.analyzer.active;
                (
                    a.len(),
                    a.iter()
                        .any(|x| x.severity == crate::analyzer::Severity::Critical),
                )
            })
            .unwrap_or((0, false));
        egui::Panel::top("tabs").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("⚙ KernelPulse");
                ui.separator();
                ui.selectable_value(&mut self.tab, Tab::Processes, "Processus");
                let label = if problems > 0 {
                    let txt = format!("Problèmes ({problems})");
                    if critical {
                        RichText::new(txt)
                            .color(egui::Color32::from_rgb(230, 80, 70))
                            .strong()
                    } else {
                        RichText::new(txt).color(egui::Color32::from_rgb(230, 170, 50))
                    }
                } else {
                    RichText::new("Problèmes")
                };
                ui.selectable_value(&mut self.tab, Tab::Problems, label);
                ui.selectable_value(&mut self.tab, Tab::History, "Historique");
                ui.selectable_value(&mut self.tab, Tab::Ai, "Analyse IA");
                ui.selectable_value(&mut self.tab, Tab::Settings, "Paramètres");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let paused = self.collector.paused.load(Ordering::Relaxed);
                    let txt = if paused { "▶ Reprendre" } else { "⏸ Pause" };
                    if ui
                        .button(txt)
                        .on_hover_text("Geler l'affichage (htop : Z)")
                        .clicked()
                    {
                        self.collector.paused.store(!paused, Ordering::Relaxed);
                    }
                });
            });
        });
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                for (k, v) in [
                    ("F3", "Rechercher"),
                    ("F5", "Arbre"),
                    ("F6", "Inverser tri"),
                    ("Suppr", "Terminer"),
                    ("F9", "Tuer"),
                ] {
                    ui.label(
                        RichText::new(k)
                            .monospace()
                            .strong()
                            .background_color(egui::Color32::from_rgb(40, 90, 120)),
                    );
                    ui.label(v);
                }
                ui.separator();
                if let Ok(g) = self.collector.shared.lock()
                    && let Some(e) = &g.store_error
                {
                    ui.colored_label(
                        egui::Color32::from_rgb(230, 80, 70),
                        format!("Historique indisponible : {e}"),
                    );
                }
                if let Some((msg, err, at)) = &self.status
                    && at.elapsed().as_secs() < 8
                {
                    let c = if *err {
                        egui::Color32::from_rgb(230, 80, 70)
                    } else {
                        egui::Color32::from_rgb(90, 190, 100)
                    };
                    ui.colored_label(c, msg);
                }
            });
        });
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(p) = &self.pending else { return };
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
            match crate::actions::send(pid, action) {
                Ok(()) => self.notify(format!("{} envoyé à {pid}", action.label()), false),
                Err(e) => self.notify(format!("{pid} : {e:#}"), true),
            }
        }
        if close {
            self.pending = None;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.shortcuts(&ctx);
        self.top_bar(ui);
        self.status_bar(ui);
        self.confirm_dialog(&ctx);
        match self.tab {
            Tab::Processes => process_view::show(self, ui),
            Tab::Problems => process_view::show_problems(self, ui),
            Tab::History => history_view::show(self, ui),
            Tab::Ai => ai_view::show(self, ui),
            Tab::Settings => settings_view::show(self, ui),
        }
        // The AI analysis thread does not know the egui context: keep refreshing while it runs.
        if self.ai.is_running() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}
