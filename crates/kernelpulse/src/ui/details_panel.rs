//! Details panel of the selected process: identity, metrics, graphs, actions.

use eframe::egui::{self, Color32, RichText};

use super::live::Shared;
use super::process_view::severity_color;
use super::widgets::{fmt_seconds_axis, relative, time_plot};
use super::{App, PendingAction, Tab};
use kernelpulse_core::actions::{self, Action};
use kernelpulse_core::model::{Pid, fmt_bytes, fmt_duration, fmt_rate};

pub fn show(app: &mut App, ui: &mut egui::Ui, g: &Shared, pid: Pid) {
    let Some(p) = g.snapshot.processes.iter().find(|p| p.pid == pid) else {
        ui.label("Le processus sélectionné s'est terminé.");
        if ui.button("Fermer").clicked() {
            app.selected = None;
        }
        return;
    };
    ui.horizontal(|ui| {
        ui.heading(&p.name);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("✖").on_hover_text("Fermer le panneau").clicked() {
                app.selected = None;
            }
        });
    });
    egui::Grid::new("details")
        .num_columns(2)
        .striped(true)
        .show(ui, |ui| {
            let mut kv = |k: &str, v: String| {
                ui.label(RichText::new(k).strong());
                ui.add(egui::Label::new(v).wrap());
                ui.end_row();
            };
            kv(
                "PID / PPID",
                format!(
                    "{} / {}",
                    p.pid,
                    p.ppid.map(|x| x.to_string()).unwrap_or("—".into())
                ),
            );
            kv("Utilisateur", p.user.clone().unwrap_or("?".into()));
            kv(
                "État",
                format!("{} ({})", p.state.label(), p.state.letter()),
            );
            kv("CPU", format!("{:.1} %", p.cpu));
            kv(
                "Mémoire",
                format!("{} (virtuelle {})", fmt_bytes(p.mem), fmt_bytes(p.vmem)),
            );
            if let Some(t) = p.threads {
                kv("Threads", t.to_string());
            }
            kv(
                "Disque",
                format!("L {} / É {}", fmt_rate(p.read_bps), fmt_rate(p.write_bps)),
            );
            kv(
                "Démarré",
                chrono::DateTime::from_timestamp(p.start_time as i64, 0)
                    .map(|d| {
                        d.with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M:%S")
                            .to_string()
                    })
                    .unwrap_or_default(),
            );
            kv("Durée", fmt_duration(p.run_time));
            kv("Exécutable", p.exe.clone().unwrap_or("?".into()));
            kv("Commande", p.command_line());
        });

    let anomalies: Vec<_> = g.analyzer.for_pid(pid).collect();
    if !anomalies.is_empty() {
        ui.add_space(4.0);
        for a in anomalies {
            ui.label(
                RichText::new(format!("⚠ {} : {}", a.kind.label(), a.message))
                    .color(severity_color(a.severity)),
            );
        }
    }

    if let Some(series) = g.history.series(pid) {
        let now = g.snapshot.system.ts;
        ui.add_space(4.0);
        ui.label(RichText::new("CPU (%)").strong());
        time_plot(
            ui,
            "p_cpu",
            90.0,
            vec![(
                "CPU",
                relative(series.cpu_points(), now),
                Color32::from_rgb(90, 170, 240),
            )],
            Some(100.0),
            fmt_seconds_axis,
            |v| format!("{v:.0}"),
        );
        ui.label(RichText::new("Mémoire résidente").strong());
        time_plot(
            ui,
            "p_mem",
            90.0,
            vec![(
                "RSS",
                relative(series.mem_points(), now),
                Color32::from_rgb(200, 120, 220),
            )],
            None,
            fmt_seconds_axis,
            |v| fmt_bytes(v.max(0.0) as u64),
        );
        let (r, w) = series.io_points();
        ui.label(RichText::new("Disque").strong());
        time_plot(
            ui,
            "p_io",
            80.0,
            vec![
                ("Lecture", relative(r, now), Color32::from_rgb(90, 190, 100)),
                (
                    "Écriture",
                    relative(w, now),
                    Color32::from_rgb(230, 140, 60),
                ),
            ],
            None,
            fmt_seconds_axis,
            |v| fmt_bytes(v.max(0.0) as u64),
        );
    }

    ui.separator();
    ui.horizontal_wrapped(|ui| {
        for a in [
            Action::Terminate,
            Action::Kill,
            Action::Suspend,
            Action::Resume,
        ] {
            if ui.button(a.label()).clicked() {
                app.pending = Some(PendingAction {
                    pid,
                    name: p.name.clone(),
                    action: a,
                });
            }
        }
    });
    ui.horizontal(|ui| {
        let label = ui.label("Priorité (nice)");
        ui.add(egui::Slider::new(&mut app.nice_value, -20..=19))
            .labelled_by(label.id);
        if ui.button("Appliquer").clicked() {
            match actions::set_priority(pid, app.nice_value) {
                Ok(()) => app.notify(
                    format!("Priorité de {pid} réglée à {}", app.nice_value),
                    false,
                ),
                Err(e) => app.notify(format!("{e:#}"), true),
            }
        }
    });
    ui.add_space(6.0);
    if ui
        .button(RichText::new("🔍 Analyser avec l'IA…").strong())
        .clicked()
    {
        app.ai.target = Some(pid);
        app.ai.reset_for_target();
        app.tab = Tab::Ai;
    }
}
