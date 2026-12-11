//! Interface graphique (egui / eframe).

pub mod about;
mod ai_view;
pub mod app_icon;
pub mod columns;
pub mod confirm;
pub mod details_panel;
pub mod diagnostic_view;
mod history_view;
pub mod icons;
pub mod live;
pub mod problems_view;
pub mod process_table;
mod process_view;
pub mod retention_view;
mod settings_view;
pub mod simple;
pub mod theme;
pub mod timeline;
pub mod widgets;

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, RwLock};
use std::time::Instant;

use eframe::egui::{self, Key, RichText};

use kernelpulse_core::actions::Action;
use kernelpulse_core::config::{Settings, ThemePref};
use kernelpulse_core::history::store::default_db_path;
use kernelpulse_core::model::{Pid, Snapshot};

use live::Collector;

/// Installs the fonts and applies the theme and the text scale. Called once when the window is
/// created (and by the test harness); afterwards [`App`] re-applies them when the settings change.
pub fn init_context(ctx: &egui::Context, pref: ThemePref, scale: f32) {
    theme::install_fonts(ctx);
    theme::apply(ctx, pref, scale);
}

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
    /// Theme preference and text scale (as bits) last applied to the egui context.
    applied_theme: Option<(ThemePref, u32)>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let settings = Settings::load();
        init_context(&cc.egui_ctx, settings.theme, settings.text_scale);
        let draft = settings.clone();
        let settings = Arc::new(RwLock::new(settings));
        let db_path = default_db_path();
        let collector = Collector::spawn(settings.clone(), cc.egui_ctx.clone(), db_path.clone());
        let mut app = Self::with_parts(settings, draft, collector, db_path);
        app.applied_theme = Some((
            app.settings_draft.theme,
            app.settings_draft.text_scale.to_bits(),
        ));
        app
    }

    /// App for tests: no `CreationContext`, no collector thread, and neither the real settings
    /// nor the real history database are touched.
    pub fn new_for_test(settings: Settings, snapshot: Snapshot, db_path: PathBuf) -> Self {
        let draft = settings.clone();
        let mut app = Self::with_parts(
            Arc::new(RwLock::new(settings)),
            draft,
            Collector::fixed(snapshot),
            db_path,
        );
        // No test depends on the environment of the machine it runs on.
        app.ai.force_key_present(false);
        app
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
            applied_theme: None,
        }
    }

    /// Re-applies the theme and the text scale when the settings changed.
    fn sync_theme(&mut self, ctx: &egui::Context) {
        let (pref, scale) = self
            .settings
            .read()
            .map(|s| (s.theme, s.text_scale))
            .unwrap_or((ThemePref::System, 1.0));
        let key = (pref, scale.to_bits());
        if self.applied_theme != Some(key) {
            theme::apply(ctx, pref, scale);
            self.applied_theme = Some(key);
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
                        .any(|x| x.severity == kernelpulse_core::analyzer::Severity::Critical),
                )
            })
            .unwrap_or((0, false));
        let t = theme::current(ui.ctx());
        egui::Panel::top("tabs").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.label(RichText::new("Kernel").size(22.0));
                ui.label(theme::semibold("Pulse").size(22.0).color(t.accent));
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.separator();
                ui.selectable_value(&mut self.tab, Tab::Processes, "Processus");
                let label = if problems > 0 {
                    let (level, strong) = if critical {
                        (theme::Level::Crit, true)
                    } else {
                        (theme::Level::Warn, false)
                    };
                    let txt = format!("{} Problèmes ({problems})", level.icon());
                    let rt = RichText::new(txt).color(level.color(&t));
                    if strong { rt.strong() } else { rt }
                } else {
                    RichText::new("Problèmes")
                };
                ui.selectable_value(&mut self.tab, Tab::Problems, label);
                ui.selectable_value(&mut self.tab, Tab::History, "Historique");
                ui.selectable_value(&mut self.tab, Tab::Ai, "Analyse IA");
                ui.selectable_value(&mut self.tab, Tab::Settings, "Paramètres");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let paused = self.collector.paused.load(Ordering::Relaxed);
                    let txt = if paused {
                        format!("{} Reprendre", icons::PLAY)
                    } else {
                        format!("{} Pause", icons::PAUSE)
                    };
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
        let t = theme::current(ui.ctx());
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
                            .background_color(t.surface_alt),
                    );
                    ui.label(v);
                }
                ui.separator();
                if let Ok(g) = self.collector.shared.lock()
                    && let Some(e) = &g.store_error
                {
                    ui.label(
                        RichText::new(format!(
                            "{} Historique indisponible : {e}",
                            theme::Level::Crit.icon()
                        ))
                        .color(t.crit),
                    );
                }
                if let Some((msg, err, at)) = &self.status
                    && at.elapsed().as_secs() < 8
                {
                    let level = if *err {
                        theme::Level::Crit
                    } else {
                        theme::Level::Ok
                    };
                    ui.label(
                        RichText::new(format!("{} {msg}", level.icon())).color(level.color(&t)),
                    );
                }
            });
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.sync_theme(&ctx);
        self.shortcuts(&ctx);
        self.top_bar(ui);
        self.status_bar(ui);
        confirm::show(self, &ctx);
        match self.tab {
            Tab::Processes => process_view::show(self, ui),
            Tab::Problems => problems_view::show_problems(self, ui),
            Tab::History => history_view::show(self, ui),
            Tab::Ai => ai_view::show(self, ui),
            Tab::Settings => settings_view::show(self, ui),
        }
        // Drawn last, over everything, so that it is never hidden by a panel.
        theme::paint_focus_ring(&ctx);
        // The AI analysis thread does not know the egui context: keep refreshing while it runs.
        if self.ai.is_running() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
}
