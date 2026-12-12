//! Small reusable components: gauges, graphs, minimal Markdown rendering.

use eframe::egui::{self, CornerRadius, RichText};
use egui_plot::{Legend, Line, LineStyle, Plot, PlotPoints};

use super::theme::{self, Level, Series, StrokeStyle};
use crate::i18n;
use kernelpulse_core::model;

/// Size in bytes, formatted for the current language.
pub fn fmt_bytes(b: u64) -> String {
    model::fmt_bytes(b, i18n::lang())
}

/// Throughput in bytes per second, formatted for the current language.
pub fn fmt_rate(bps: f64) -> String {
    model::fmt_rate(bps, i18n::lang())
}

/// Duration (htop format), formatted for the current language.
pub fn fmt_duration(secs: u64) -> String {
    model::fmt_duration(secs, i18n::lang())
}

/// Number with `decimals` fraction digits and the separators of the current language.
pub fn fmt_num(v: f64, decimals: usize) -> String {
    model::fmt_number(v, decimals, i18n::lang())
}

/// Level of a usage rate: below 50 % ok, 50 to 80 % warning, above 80 % critical.
pub fn usage_level(frac: f32) -> Level {
    if frac < 0.5 {
        Level::Ok
    } else if frac <= 0.8 {
        Level::Warn
    } else {
        Level::Crit
    }
}

/// Rectangles of a [`meter`], for layout checks.
#[derive(Debug, Clone, Copy)]
pub struct MeterRects {
    pub bar: egui::Rect,
    pub value: egui::Rect,
}

/// Horizontal gauge: label, 8 px bar, then the value written to the right of the bar (never over
/// it) with the icon of its level, so that the state is not carried by the colour alone.
pub fn meter(ui: &mut egui::Ui, label: &str, frac: f32, text: String, width: f32) -> MeterRects {
    let t = theme::current(ui.ctx());
    let frac = frac.clamp(0.0, 1.0);
    let level = usage_level(frac);
    ui.horizontal(|ui| {
        ui.add_sized(
            [46.0, 16.0],
            egui::Label::new(RichText::new(label).monospace().strong()),
        );
        let (bar, _) =
            ui.allocate_exact_size(egui::vec2(width, theme::GAUGE_HEIGHT), egui::Sense::hover());
        let radius = CornerRadius::same(theme::RADIUS_CONTROL.min(4));
        ui.painter().rect_filled(bar, radius, t.surface_alt);
        let mut filled = bar;
        filled.set_width((bar.width() * frac).max(if frac > 0.0 { 2.0 } else { 0.0 }));
        ui.painter().rect_filled(filled, radius, level.color(&t));
        ui.painter().rect_stroke(
            bar,
            radius,
            egui::Stroke::new(1.0, t.border_strong),
            egui::StrokeKind::Inside,
        );
        let value = ui
            .label(
                RichText::new(format!("{} {text}", level.icon()))
                    .monospace()
                    .color(level.color(&t)),
            )
            .rect;
        MeterRects { bar, value }
    })
    .inner
}

/// Horizontal axis label for a graph whose `x` values are seconds relative to now.
pub fn fmt_seconds_axis(v: f64) -> String {
    format!("{v:.0} s")
}

/// Horizontal axis label for a graph whose `x` values are minutes relative to now.
pub fn fmt_minutes_axis(v: f64) -> String {
    // Round to a tenth of a minute; never print "-0".
    let v = (v * 10.0).round() / 10.0;
    let v = if v == 0.0 { 0.0 } else { v };
    if v.fract() == 0.0 {
        format!("{v:.0} min")
    } else {
        format!("{v:.1} min")
    }
}

/// Time graph; `x` is expressed relative to now (negative values), in the unit that `x_fmt`
/// labels.
pub fn time_plot(
    ui: &mut egui::Ui,
    id: &str,
    height: f32,
    series: Vec<(&str, Vec<[f64; 2]>, Series)>,
    y_max: Option<f64>,
    x_fmt: fn(f64) -> String,
    y_fmt: fn(f64) -> String,
) {
    let mut plot = Plot::new(id)
        .height(height)
        .allow_drag(false)
        .allow_zoom(false)
        .allow_scroll(false)
        .show_axes([true, true])
        .legend(Legend::default())
        .x_axis_formatter(move |m, _| x_fmt(m.value))
        .y_axis_formatter(move |m, _| y_fmt(m.value))
        .include_y(0.0);
    if let Some(m) = y_max {
        plot = plot.include_y(m);
    }
    let tokens = theme::current(ui.ctx());
    plot.show(ui, |p| {
        for (name, pts, series) in series {
            let style = theme::series_style(&tokens, series);
            let line = match style.stroke {
                StrokeStyle::Solid => LineStyle::Solid,
                StrokeStyle::LongDash => LineStyle::Dashed { length: 10.0 },
                StrokeStyle::ShortDash => LineStyle::Dashed { length: 4.0 },
                StrokeStyle::Dotted => LineStyle::Dotted { spacing: 4.0 },
            };
            p.line(
                Line::new(name, PlotPoints::from(pts))
                    .color(style.color)
                    .style(line)
                    .width(1.5),
            );
        }
    });
}

pub fn relative(points: Vec<[f64; 2]>, now: f64) -> Vec<[f64; 2]> {
    points.into_iter().map(|[t, v]| [t - now, v]).collect()
}

/// Very simplified Markdown rendering (headings, lists, bold), enough for AI reports.
pub fn markdown(ui: &mut egui::Ui, text: &str) {
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(h) = trimmed.strip_prefix("### ") {
            ui.label(theme::semibold(strip_bold(h)).size(15.0));
        } else if let Some(h) = trimmed.strip_prefix("## ") {
            ui.add_space(4.0);
            ui.label(theme::semibold(strip_bold(h)).size(17.0));
        } else if let Some(h) = trimmed.strip_prefix("# ") {
            ui.add_space(6.0);
            ui.label(theme::semibold(strip_bold(h)).size(19.0));
        } else if trimmed.starts_with("```") {
            // code block delimiters: ignored
        } else if trimmed.is_empty() {
            ui.add_space(4.0);
        } else {
            let indent = (line.len() - trimmed.len()) as f32 * 4.0;
            ui.horizontal_wrapped(|ui| {
                ui.add_space(indent);
                let (bullet, body) = match trimmed
                    .strip_prefix("- ")
                    .or_else(|| trimmed.strip_prefix("* "))
                {
                    Some(b) => ("• ", b),
                    None => ("", trimmed),
                };
                if !bullet.is_empty() {
                    ui.label(bullet);
                }
                // Alternates plain text / **bold** / `code`.
                for (i, part) in body.split("**").enumerate() {
                    for (j, seg) in part.split('`').enumerate() {
                        if seg.is_empty() {
                            continue;
                        }
                        let mut rt = RichText::new(seg);
                        if i % 2 == 1 {
                            rt = rt.strong();
                        }
                        if j % 2 == 1 {
                            rt = rt
                                .monospace()
                                .background_color(ui.visuals().extreme_bg_color);
                        }
                        ui.label(rt);
                    }
                }
            });
        }
    }
}

fn strip_bold(s: &str) -> String {
    s.replace("**", "")
}
