//! "Problems" tab: the anomalies currently active.

use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};

use super::theme::{self, Level};
use super::widgets::fmt_duration;
use super::{App, Tab};
use crate::tr;
use kernelpulse_core::model::Pid;

pub fn show_problems(app: &mut App, ui: &mut egui::Ui) {
    let shared = app.collector.shared.clone();
    let Ok(g) = shared.lock() else { return };
    let mut goto: Option<Pid> = None;
    let mut analyze: Option<Pid> = None;
    let t = theme::current(ui.ctx());
    egui::CentralPanel::default().show(ui, |ui| {
        ui.heading(tr!("problems.title"));
        ui.label(RichText::new(tr!("problems.rules")).weak());
        ui.separator();
        if g.analyzer.active.is_empty() {
            ui.label(
                RichText::new(format!("{} {}", Level::Ok.icon(), tr!("problems.none")))
                    .color(t.ok)
                    .size(16.0),
            );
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
                for t in [
                    tr!("problems.col.severity"),
                    tr!("problems.col.anomaly"),
                    tr!("problems.col.pid"),
                    tr!("problems.col.program"),
                    tr!("problems.col.since"),
                    tr!("problems.col.detail"),
                    "",
                ] {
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
                            theme::badge(ui, Level::from(a.severity), tr!(a.severity.label_key()));
                        });
                        row.col(|ui| {
                            ui.label(tr!(a.kind.label_key()));
                        });
                        row.col(|ui| {
                            ui.monospace(if a.pid == 0 {
                                "—".into()
                            } else {
                                a.pid.to_string()
                            });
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
                                ui.horizontal(|ui| {
                                    if ui.small_button(tr!("problems.view")).clicked() {
                                        goto = Some(a.pid);
                                    }
                                    if ui.small_button(tr!("problems.analyze")).clicked() {
                                        analyze = Some(a.pid);
                                    }
                                });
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
