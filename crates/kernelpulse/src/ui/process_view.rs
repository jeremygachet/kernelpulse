//! "Processes" tab: header gauges, filter bar, and the layout of table and details panel.

use eframe::egui::{self, RichText};

use super::columns::{ColumnConfig, ColumnId};
use super::live::Shared;
use super::period::{self, Env, Period, PeriodUi};
use super::theme::{self, Series};
use super::tour::{steps, tour_anchor};
use super::widgets::{fmt_bytes, fmt_duration, fmt_num, meter};
use super::{App, Tab, details_panel, icons, process_table};
use crate::tr;

/// Gauges of the machine, then its curves over the displayed period. Returns true when the user
/// asked for the retention settings.
fn header_meters(ui: &mut egui::Ui, g: &Shared, period: &mut PeriodUi, env: &Env) -> bool {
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
                                        format!("{:>5}%", fmt_num(f64::from(*u), 1)),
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
            let w = (right - 46.0 - 190.0).min(avail * 0.30).max(80.0);
            meter(
                ui,
                tr!("process.meter.cpu"),
                s.cpu_total / 100.0,
                format!("{}%", fmt_num(f64::from(s.cpu_total), 1)),
                w,
            );
            let mf = if s.mem_total > 0 {
                s.mem_used as f32 / s.mem_total as f32
            } else {
                0.0
            };
            meter(
                ui,
                tr!("process.meter.mem"),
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
                tr!("process.meter.swap"),
                sf,
                format!("{} / {}", fmt_bytes(s.swap_used), fmt_bytes(s.swap_total)),
                w,
            );
            gpu_meter(ui, g, w);
            ui.add_space(4.0);
            ui.label(
                RichText::new(tr!(
                    "process.summary",
                    procs = s.proc_count,
                    threads = s.thread_count,
                    running = s.running_count,
                    l1 = fmt_num(s.load[0], 2),
                    l2 = fmt_num(s.load[1], 2),
                    l3 = fmt_num(s.load[2], 2),
                    uptime = fmt_duration(s.uptime)
                ))
                .monospace(),
            );
            ui.label(RichText::new(format!("{} — {}", s.host_name, s.os_name)).weak());
        });
    });
    let now = s.ts;
    let live = period::live_samples(&g.history);
    let open_retention = period.show(ui, env, &live);
    let (from, to) = period.window(env).range();
    let [cpu, mem] = period.system_curves(ui.ctx(), env, &live);
    let cpu = period::relative_to(cpu, now);
    let mem = period::relative_to(mem, now);
    period.note(ui, &period.curves_shown().clone());
    let mut series = vec![
        (tr!("process.plot.cpu"), cpu, Series::Cpu),
        (tr!("process.plot.memory"), mem, Series::Memory),
    ];
    // The GPU is measured by the interface only: its curve covers what is in memory, and stops
    // where it was not measured.
    let gpu = period::with_holes(&g.history.gpu_points(now), env.system_every);
    if !gpu.is_empty() {
        let usage = g.snapshot.extras.gpu.as_ref();
        series.push((process_table::gpu_curve_name(usage), gpu, Series::Gpu));
    }
    period::window_plot(
        ui,
        "sys_plot",
        64.0,
        series,
        (from - now, to - now),
        Some(100.0),
        |v| format!("{v:.0}%"),
    );
    open_retention
}

/// The GPU gauge of the header. Without a source it is empty, muted and without a level icon,
/// and says "not measured": a gauge at zero would claim the GPU is idle, and a green icon that
/// all is well.
fn gpu_meter(ui: &mut egui::Ui, g: &Shared, width: f32) {
    if let Some(u) = g.snapshot.extras.gpu.as_ref() {
        let pct = u.total_pct;
        let figure = format!("{}%", fmt_num(f64::from(pct), 1));
        // The processes that could not be read are missing from the total: it is a lower bound.
        let text = if u.partial {
            tr!("process.gpu.at_least", value = figure)
        } else {
            figure
        };
        let rects = meter(ui, tr!("process.meter.gpu"), pct / 100.0, text, width);
        if u.partial {
            ui.interact(
                rects.bar.union(rects.value),
                ui.scope_id().with("gpu_partial"),
                egui::Sense::hover(),
            )
            .on_hover_text(tr!("process.gpu.partial_hint"));
        }
        return;
    }
    let t = theme::current(ui.ctx());
    ui.horizontal(|ui| {
        ui.add_sized(
            [46.0, 16.0],
            egui::Label::new(RichText::new(tr!("process.meter.gpu")).monospace().strong()),
        );
        let (bar, _) =
            ui.allocate_exact_size(egui::vec2(width, theme::GAUGE_HEIGHT), egui::Sense::hover());
        let radius = egui::CornerRadius::same(theme::RADIUS_CONTROL.min(4));
        ui.painter().rect_filled(bar, radius, t.surface_alt);
        ui.painter().rect_stroke(
            bar,
            radius,
            egui::Stroke::new(1.0, t.border_strong),
            egui::StrokeKind::Inside,
        );
        let value = ui.label(RichText::new("—").monospace().color(t.text_muted));
        value.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Label, true, tr!("process.gpu.meter_none"))
        });
        value
            .union(ui.interact(bar, ui.scope_id().with("gpu_bar"), egui::Sense::hover()))
            .on_hover_text(tr!("process.gpu.not_measured"));
    });
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let shared = app.collector.shared.clone();
    let Ok(g) = shared.lock() else { return };

    let system = &g.snapshot.system;
    let env = Env::new(app, Period::FiveMinutes, system.ts, system.mem_total);
    let meters = egui::Panel::top("meters").resizable(false).show(ui, |ui| {
        if header_meters(ui, &g, &mut app.period, &env) {
            app.tab = Tab::Settings;
        }
        tour_anchor(ui, steps::ANCHOR_METERS);
        ui.add_space(2.0);
    });
    super::store_meters_panel_height(ui.ctx(), meters.response.rect.height());

    if let Some(pid) = app.selected {
        let panel = egui::Panel::right("details")
            .default_size(app.panel_width)
            .resizable(true)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| details_panel::show(app, ui, &g, pid));
            });
        app.panel_width = panel.response.rect.width();
    }

    egui::CentralPanel::default().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(icons::MAGNIFYING_GLASS);
            let r = ui.add(
                egui::TextEdit::singleline(&mut app.filter)
                    .hint_text(tr!("process.filter_hint"))
                    .desired_width(320.0),
            );
            if app.focus_filter {
                r.request_focus();
                app.focus_filter = false;
            }
            if !app.filter.is_empty()
                && theme::icon_button(ui, icons::X, tr!("process.filter_clear")).clicked()
            {
                app.filter.clear();
            }
            ui.separator();
            ui.checkbox(&mut app.tree, tr!("process.tree"));
            columns_menu(app, ui);
            ui.label(RichText::new(tr!("process.count", n = g.snapshot.processes.len())).weak());
        });
        ui.separator();
        process_table::show(app, ui, &g);
    });
}

/// Menu to show, hide and reorder the columns of the table.
fn columns_menu(app: &mut App, ui: &mut egui::Ui) {
    ui.menu_button(
        format!("{} {}", icons::SLIDERS_HORIZONTAL, tr!("process.columns")),
        |ui| {
            let mut moved: Option<(ColumnId, usize)> = None;
            let order = app.columns.order.clone();
            for (i, id) in order.iter().copied().enumerate() {
                ui.horizontal(|ui| {
                    let mut shown = app.columns.is_visible(id);
                    if ui.checkbox(&mut shown, tr!(id.label_key())).changed() {
                        app.columns.set_visible(id, shown);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if i + 1 < order.len()
                            && theme::icon_button(
                                ui,
                                icons::CARET_DOWN,
                                tr!("process.columns.down"),
                            )
                            .clicked()
                        {
                            moved = Some((id, i + 1));
                        }
                        if i > 0
                            && theme::icon_button(ui, icons::CARET_UP, tr!("process.columns.up"))
                                .clicked()
                        {
                            moved = Some((id, i - 1));
                        }
                    });
                });
            }
            if let Some((id, to)) = moved {
                app.columns.move_column(id, to);
            }
            ui.separator();
            if ui.button(tr!("process.columns.reset")).clicked() {
                app.columns = ColumnConfig::default();
            }
        },
    );
}
