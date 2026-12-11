//! "Problems" tab: the anomalies currently active.

use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};

use super::process_view::severity_color;
use super::{App, Tab};
use kernelpulse_core::model::{Pid, fmt_duration};

pub fn show_problems(app: &mut App, ui: &mut egui::Ui) {
    let shared = app.collector.shared.clone();
    let Ok(g) = shared.lock() else { return };
    let mut goto: Option<Pid> = None;
    let mut analyze: Option<Pid> = None;
    egui::CentralPanel::default().show(ui, |ui| {
        ui.heading("Processus problématiques (détection en temps réel)");
        ui.label(RichText::new("Règles : CPU soutenu, mémoire excessive, fuite mémoire (régression linéaire), zombie, blocage I/O, tempête d'I/O, boucle de crash, explosion d'enfants. Seuils réglables dans Paramètres.").weak());
        ui.separator();
        if g.analyzer.active.is_empty() {
            ui.label(RichText::new("✔ Aucune anomalie active.").color(Color32::from_rgb(90, 190, 100)).size(16.0));
            return;
        }
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .column(Column::initial(80.0))
            .column(Column::initial(200.0))
            .column(Column::initial(70.0))
            .column(Column::initial(160.0))
            .column(Column::initial(90.0))
            .column(Column::remainder().clip(true))
            .column(Column::initial(150.0))
            .header(20.0, |mut h| {
                for t in ["Gravité", "Anomalie", "PID", "Programme", "Depuis", "Détail", ""] {
                    h.col(|ui| {
                        ui.strong(t);
                    });
                }
            })
            .body(|mut body| {
                let now = g.snapshot.system.ts;
                for a in &g.analyzer.active {
                    body.row(22.0, |mut row| {
                        row.col(|ui| {
                            ui.label(RichText::new(a.severity.label()).color(severity_color(a.severity)).strong());
                        });
                        row.col(|ui| {
                            ui.label(a.kind.label());
                        });
                        row.col(|ui| {
                            ui.monospace(if a.pid == 0 { "—".into() } else { a.pid.to_string() });
                        });
                        row.col(|ui| {
                            ui.label(&a.name);
                        });
                        row.col(|ui| {
                            ui.monospace(fmt_duration((now - a.since).max(0.0) as u64));
                        });
                        row.col(|ui| {
                            ui.label(&a.message);
                        });
                        row.col(|ui| {
                            if a.pid != 0 {
                                if ui.small_button("Voir").clicked() {
                                    goto = Some(a.pid);
                                }
                                if ui.small_button("Analyser (IA)").clicked() {
                                    analyze = Some(a.pid);
                                }
                            }
                        });
                    });
                }
            });
    });
    drop(g);
    if let Some(pid) = goto {
        app.selected = Some(pid);
        app.filter.clear();
        app.tab = Tab::Processes;
    }
    if let Some(pid) = analyze {
        app.ai.target = Some(pid);
        app.ai.reset_for_target();
        app.tab = Tab::Ai;
    }
}
