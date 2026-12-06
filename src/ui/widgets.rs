//! Petits composants réutilisables : jauges, graphes, rendu Markdown minimal.

use eframe::egui::{self, Color32, RichText};
use egui_plot::{Legend, Line, Plot, PlotPoints};

/// Couleur selon le taux d'utilisation (vert → orange → rouge), à la htop.
pub fn usage_color(frac: f32) -> Color32 {
    if frac < 0.5 {
        Color32::from_rgb(80, 180, 90)
    } else if frac < 0.8 {
        Color32::from_rgb(220, 170, 50)
    } else {
        Color32::from_rgb(220, 70, 60)
    }
}

/// Jauge horizontale avec libellé.
pub fn meter(ui: &mut egui::Ui, label: &str, frac: f32, text: String, width: f32) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [46.0, 16.0],
            egui::Label::new(RichText::new(label).monospace().strong()),
        );
        ui.add(
            egui::ProgressBar::new(frac.clamp(0.0, 1.0))
                .desired_width(width)
                .desired_height(16.0)
                .fill(usage_color(frac))
                .text(RichText::new(text).monospace().color(Color32::WHITE)),
        );
    });
}

/// Graphe temporel ; `x` est exprimé en secondes relatives à maintenant (valeurs négatives).
pub fn time_plot(
    ui: &mut egui::Ui,
    id: &str,
    height: f32,
    series: Vec<(&str, Vec<[f64; 2]>, Color32)>,
    y_max: Option<f64>,
    y_fmt: fn(f64) -> String,
) {
    let mut plot = Plot::new(id)
        .height(height)
        .allow_drag(false)
        .allow_zoom(false)
        .allow_scroll(false)
        .show_axes([true, true])
        .legend(Legend::default())
        .x_axis_formatter(|m, _| format!("{:.0} s", m.value))
        .y_axis_formatter(move |m, _| y_fmt(m.value))
        .include_y(0.0);
    if let Some(m) = y_max {
        plot = plot.include_y(m);
    }
    plot.show(ui, |p| {
        for (name, pts, color) in series {
            p.line(
                Line::new(name, PlotPoints::from(pts))
                    .color(color)
                    .width(1.5),
            );
        }
    });
}

pub fn relative(points: Vec<[f64; 2]>, now: f64) -> Vec<[f64; 2]> {
    points.into_iter().map(|[t, v]| [t - now, v]).collect()
}

/// Rendu Markdown très simplifié (titres, listes, gras) — suffisant pour les rapports IA.
pub fn markdown(ui: &mut egui::Ui, text: &str) {
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(h) = trimmed.strip_prefix("### ") {
            ui.label(RichText::new(strip_bold(h)).strong().size(15.0));
        } else if let Some(h) = trimmed.strip_prefix("## ") {
            ui.add_space(4.0);
            ui.label(RichText::new(strip_bold(h)).strong().size(17.0));
        } else if let Some(h) = trimmed.strip_prefix("# ") {
            ui.add_space(6.0);
            ui.label(RichText::new(strip_bold(h)).strong().size(19.0));
        } else if trimmed.starts_with("```") {
            // délimiteurs de bloc de code : ignorés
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
                // Alternance texte normal / **gras** / `code`.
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
