//! "Settings" tab.

use eframe::egui::{self, RichText};

use super::theme::{SCALE_MAX, SCALE_MIN};
use super::{App, icons};
use kernelpulse_core::config::{ProviderKind, Settings, ThemePref};

const MIB: f64 = 1024.0 * 1024.0;

/// One row of a settings grid: a label and its control, linked for screen readers.
fn row(ui: &mut egui::Ui, label: &str, control: impl FnOnce(&mut egui::Ui) -> egui::Response) {
    let l = ui.label(label);
    control(ui).labelled_by(l.id);
    ui.end_row();
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    egui::CentralPanel::default().show(ui, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            let d = &mut app.settings_draft;
            ui.heading("Apparence");
            egui::Grid::new("appearance").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                ui.label("Thème");
                ui.horizontal(|ui| {
                    for (pref, label) in [
                        (ThemePref::System, "Système"),
                        (ThemePref::Light, "Clair"),
                        (ThemePref::Dark, "Sombre"),
                    ] {
                        ui.selectable_value(&mut d.theme, pref, label);
                    }
                });
                ui.end_row();
                row(ui, "Taille du texte", |ui| {
                    ui.add(
                        egui::Slider::new(&mut d.text_scale, SCALE_MIN..=SCALE_MAX)
                            .custom_formatter(|v, _| format!("{:.0} %", v * 100.0))
                            .custom_parser(|text| {
                                text.trim().trim_end_matches('%').trim().parse::<f64>().ok().map(|v| v / 100.0)
                            }),
                    )
                });
            });

            ui.add_space(8.0);
            ui.heading("Collecte et historique");
            egui::Grid::new("collect").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                row(ui, "Rafraîchissement (ms)", |ui| ui.add(egui::Slider::new(&mut d.refresh_ms, 250..=10_000).logarithmic(true)));
                row(ui, "Fenêtre en mémoire (graphes, s)", |ui| ui.add(egui::Slider::new(&mut d.memory_window_secs, 60.0..=3600.0)));
                row(ui, "Écriture de l'historique toutes les (s)", |ui| ui.add(egui::Slider::new(&mut d.persist_every_secs, 1.0..=300.0).logarithmic(true)));
                row(ui, "Processus enregistrés par échantillon (top CPU + top mémoire)", |ui| ui.add(egui::Slider::new(&mut d.persist_top_n, 5..=200)));
                row(ui, "Rétention (jours)", |ui| ui.add(egui::Slider::new(&mut d.retention.events_days, 1..=90)));
            });

            ui.add_space(8.0);
            ui.heading("Seuils de détection");
            let t = &mut d.thresholds;
            egui::Grid::new("thresholds").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                row(ui, "CPU soutenu (% d'un cœur)", |ui| ui.add(egui::Slider::new(&mut t.cpu_sustained_pct, 10.0..=800.0)));
                row(ui, "… pendant au moins (s)", |ui| ui.add(egui::Slider::new(&mut t.cpu_sustained_secs, 5.0..=600.0)));
                row(ui, "Mémoire : avertissement (part de la RAM)", |ui| ui.add(egui::Slider::new(&mut t.mem_share_warn, 0.05..=0.9)));
                row(ui, "Mémoire : critique (part de la RAM)", |ui| ui.add(egui::Slider::new(&mut t.mem_share_crit, 0.1..=0.95)));
                row(ui, "Fuite mémoire : fenêtre d'observation (s)", |ui| ui.add(egui::Slider::new(&mut t.leak_window_secs, 60.0..=3600.0)));
                let mut leak = t.leak_min_bytes_per_min / MIB;
                row(ui, "Fuite mémoire : croissance minimale (Mio/min)", |ui| {
                    let r = ui.add(egui::Slider::new(&mut leak, 0.1..=500.0).logarithmic(true));
                    if r.changed() {
                        t.leak_min_bytes_per_min = leak * MIB;
                    }
                    r
                });
                let mut io = t.io_bps / MIB;
                row(ui, "Tempête d'I/O : débit (Mio/s)", |ui| {
                    let r = ui.add(egui::Slider::new(&mut io, 1.0..=2000.0).logarithmic(true));
                    if r.changed() {
                        t.io_bps = io * MIB;
                    }
                    r
                });
                row(ui, "… pendant au moins (s)", |ui| ui.add(egui::Slider::new(&mut t.io_sustained_secs, 5.0..=600.0)));
                row(ui, "Zombie / bloqué I/O après (s)", |ui| ui.add(egui::Slider::new(&mut t.stuck_secs, 1.0..=300.0)));
                row(ui, "Boucle de crash : terminaisons rapides", |ui| ui.add(egui::Slider::new(&mut t.crash_loop_count, 2..=50)));
                row(ui, "… dans une fenêtre de (s)", |ui| ui.add(egui::Slider::new(&mut t.crash_loop_window_secs, 10.0..=1800.0)));
                row(ui, "Enfants directs maximum", |ui| ui.add(egui::Slider::new(&mut t.max_children, 10..=5000).logarithmic(true)));
            });

            ui.add_space(8.0);
            ui.heading("Analyse IA");
            egui::Grid::new("ai").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                row(ui, "Modèle Claude", |ui| {
                    ui.text_edit_singleline(d.ai_models.entry(ProviderKind::ClaudeApi).or_default())
                });
                row(ui, "Effort de raisonnement", |ui| {
                    egui::ComboBox::from_id_salt("effort")
                        .selected_text(d.ai_effort.clone())
                        .show_ui(ui, |ui| {
                            for e in ["low", "medium", "high", "xhigh", "max"] {
                                ui.selectable_value(&mut d.ai_effort, e.to_string(), e);
                            }
                        })
                        .response
                });
            });
            ui.label(RichText::new("La clé API est lue dans la variable d'environnement ANTHROPIC_API_KEY (jamais enregistrée sur disque).").weak());

            ui.add_space(12.0);
            let mut save = false;
            let mut reset = false;
            ui.horizontal(|ui| {
                save = ui.button(RichText::new(format!("{} Appliquer et enregistrer", icons::FLOPPY_DISK)).strong()).clicked();
                reset = ui.button("Valeurs par défaut").clicked();
            });
            if reset {
                app.settings_draft = Settings::default();
            }
            if save {
                let s = app.settings_draft.clone();
                if let Ok(mut w) = app.settings.write() {
                    *w = s.clone();
                }
                match s.save() {
                    Ok(()) => app.notify("Paramètres enregistrés", false),
                    Err(e) => app.notify(format!("Enregistrement impossible : {e:#}"), true),
                }
            }
        });
    });
}
