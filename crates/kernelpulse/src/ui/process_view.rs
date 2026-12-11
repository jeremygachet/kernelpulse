//! "Processes" tab: header gauges, filter bar, and the layout of table and details panel.

use eframe::egui::{self, RichText};

use super::live::Shared;
use super::theme::{self, Series};
use super::widgets::{fmt_seconds_axis, meter, time_plot};
use super::{App, details_panel, icons, process_table};
use kernelpulse_core::model::{fmt_bytes, fmt_duration};

fn header_meters(ui: &mut egui::Ui, g: &Shared) {
    let s = &g.snapshot.system;
    let cores = s.per_core.len().max(1);
    let cols = if cores > 16 {
        4
    } else if cores > 4 {
        2
    } else {
        1
    };
    let avail = ui.available_width();
    ui.horizontal_top(|ui| {
        // CPU cores (in 1 to 4 columns, like htop).
        let core_w = ((avail * 0.55) / cols as f32 - 60.0).max(80.0);
        let cores_rect = ui
            .vertical(|ui| {
                egui::Grid::new("cores")
                    .num_columns(cols)
                    .spacing([8.0, 2.0])
                    .show(ui, |ui| {
                        let rows = cores.div_ceil(cols);
                        for r in 0..rows {
                            for c in 0..cols {
                                let i = c * rows + r;
                                if let Some(u) = s.per_core.get(i) {
                                    meter(
                                        ui,
                                        &format!("{i}"),
                                        u / 100.0,
                                        format!("{u:5.1}%"),
                                        core_w,
                                    );
                                }
                            }
                            ui.end_row();
                        }
                    });
            })
            .response
            .rect;
        let cores_height = cores_rect.height();
        // A plain `ui.separator()` would stretch over the whole height left in the panel.
        let (sep, _) = ui.allocate_exact_size(egui::vec2(12.0, cores_height), egui::Sense::hover());
        ui.painter().vline(
            sep.center().x,
            sep.y_range(),
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
        ui.vertical(|ui| {
            // Room left of the cores group, minus the label (46 px) and the value written to the
            // right of the bar (about 190 px for "used / total" with its icon).
            let right = avail - cores_rect.width() - 12.0 - ui.spacing().item_spacing.x * 2.0;
            let w = (right - 46.0 - 190.0).clamp(80.0, avail * 0.30);
            meter(
                ui,
                "CPU",
                s.cpu_total / 100.0,
                format!("{:.1}%", s.cpu_total),
                w,
            );
            let mf = if s.mem_total > 0 {
                s.mem_used as f32 / s.mem_total as f32
            } else {
                0.0
            };
            meter(
                ui,
                "Mem",
                mf,
                format!("{} / {}", fmt_bytes(s.mem_used), fmt_bytes(s.mem_total)),
                w,
            );
            let sf = if s.swap_total > 0 {
                s.swap_used as f32 / s.swap_total as f32
            } else {
                0.0
            };
            meter(
                ui,
                "Swp",
                sf,
                format!("{} / {}", fmt_bytes(s.swap_used), fmt_bytes(s.swap_total)),
                w,
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Tâches : {} ({} thr), {} en cours   Charge : {:.2} {:.2} {:.2}   Uptime : {}",
                    s.proc_count,
                    s.thread_count,
                    s.running_count,
                    s.load[0],
                    s.load[1],
                    s.load[2],
                    fmt_duration(s.uptime)
                ))
                .monospace(),
            );
            ui.label(RichText::new(format!("{} — {}", s.host_name, s.os_name)).weak());
        });
    });
    let now = s.ts;
    let cpu: Vec<[f64; 2]> = g
        .history
        .system
        .iter()
        .map(|x| [x.ts - now, x.cpu as f64])
        .collect();
    let mem: Vec<[f64; 2]> = g
        .history
        .system
        .iter()
        .map(|x| {
            [
                x.ts - now,
                if s.mem_total > 0 {
                    x.mem_used as f64 * 100.0 / s.mem_total as f64
                } else {
                    0.0
                },
            ]
        })
        .collect();
    time_plot(
        ui,
        "sys_plot",
        90.0,
        vec![
            ("CPU %", cpu, Series::Cpu),
            ("Mémoire %", mem, Series::Memory),
        ],
        Some(100.0),
        fmt_seconds_axis,
        |v| format!("{v:.0}%"),
    );
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let shared = app.collector.shared.clone();
    let Ok(g) = shared.lock() else { return };

    let meters = egui::Panel::top("meters").resizable(false).show(ui, |ui| {
        header_meters(ui, &g);
        ui.add_space(2.0);
    });
    super::store_meters_panel_height(ui.ctx(), meters.response.rect.height());

    if let Some(pid) = app.selected {
        egui::Panel::right("details")
            .default_size(420.0)
            .resizable(true)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| details_panel::show(app, ui, &g, pid));
            });
    }

    egui::CentralPanel::default().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(icons::MAGNIFYING_GLASS);
            let r = ui.add(
                egui::TextEdit::singleline(&mut app.filter)
                    .hint_text("Filtrer : nom, PID, commande, utilisateur (F3)")
                    .desired_width(320.0),
            );
            if app.focus_filter {
                r.request_focus();
                app.focus_filter = false;
            }
            if !app.filter.is_empty()
                && theme::icon_button(ui, icons::X, "Effacer le filtre").clicked()
            {
                app.filter.clear();
            }
            ui.separator();
            ui.checkbox(&mut app.tree, "Arborescence (F5)");
            ui.label(RichText::new(format!("{} processus", g.snapshot.processes.len())).weak());
        });
        ui.separator();
        process_table::show(app, ui, &g);
    });
}
