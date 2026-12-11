//! "Settings" tab.

use eframe::egui::{self, RichText};

use super::App;
use kernelpulse_core::config::{ProviderKind, Settings};

const MIB: f64 = 1024.0 * 1024.0;

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    egui::CentralPanel::default().show(ui, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            let d = &mut app.settings_draft;
            ui.heading("Collecte et historique");
            egui::Grid::new("collect").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                ui.label("Rafraîchissement (ms)");
                ui.add(egui::Slider::new(&mut d.refresh_ms, 250..=10_000).logarithmic(true));
                ui.end_row();
                ui.label("Fenêtre en mémoire (graphes, s)");
                ui.add(egui::Slider::new(&mut d.memory_window_secs, 60.0..=3600.0));
                ui.end_row();
                ui.label("Écriture de l'historique toutes les (s)");
                ui.add(egui::Slider::new(&mut d.persist_every_secs, 1.0..=300.0).logarithmic(true));
                ui.end_row();
                ui.label("Processus enregistrés par échantillon (top CPU + top mémoire)");
                ui.add(egui::Slider::new(&mut d.persist_top_n, 5..=200));
                ui.end_row();
                ui.label("Rétention (jours)");
                ui.add(egui::Slider::new(&mut d.retention.events_days, 1..=90));
                ui.end_row();
            });

            ui.add_space(8.0);
            ui.heading("Seuils de détection");
            let t = &mut d.thresholds;
            egui::Grid::new("thresholds").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                ui.label("CPU soutenu (% d'un cœur)");
                ui.add(egui::Slider::new(&mut t.cpu_sustained_pct, 10.0..=800.0));
                ui.end_row();
                ui.label("… pendant au moins (s)");
                ui.add(egui::Slider::new(&mut t.cpu_sustained_secs, 5.0..=600.0));
                ui.end_row();
                ui.label("Mémoire : avertissement (part de la RAM)");
                ui.add(egui::Slider::new(&mut t.mem_share_warn, 0.05..=0.9));
                ui.end_row();
                ui.label("Mémoire : critique (part de la RAM)");
                ui.add(egui::Slider::new(&mut t.mem_share_crit, 0.1..=0.95));
                ui.end_row();
                ui.label("Fuite mémoire : fenêtre d'observation (s)");
                ui.add(egui::Slider::new(&mut t.leak_window_secs, 60.0..=3600.0));
                ui.end_row();
                let mut leak = t.leak_min_bytes_per_min / MIB;
                ui.label("Fuite mémoire : croissance minimale (Mio/min)");
                if ui.add(egui::Slider::new(&mut leak, 0.1..=500.0).logarithmic(true)).changed() {
                    t.leak_min_bytes_per_min = leak * MIB;
                }
                ui.end_row();
                let mut io = t.io_bps / MIB;
                ui.label("Tempête d'I/O : débit (Mio/s)");
                if ui.add(egui::Slider::new(&mut io, 1.0..=2000.0).logarithmic(true)).changed() {
                    t.io_bps = io * MIB;
                }
                ui.end_row();
                ui.label("… pendant au moins (s)");
                ui.add(egui::Slider::new(&mut t.io_sustained_secs, 5.0..=600.0));
                ui.end_row();
                ui.label("Zombie / bloqué I/O après (s)");
                ui.add(egui::Slider::new(&mut t.stuck_secs, 1.0..=300.0));
                ui.end_row();
                ui.label("Boucle de crash : terminaisons rapides");
                ui.add(egui::Slider::new(&mut t.crash_loop_count, 2..=50));
                ui.end_row();
                ui.label("… dans une fenêtre de (s)");
                ui.add(egui::Slider::new(&mut t.crash_loop_window_secs, 10.0..=1800.0));
                ui.end_row();
                ui.label("Enfants directs maximum");
                ui.add(egui::Slider::new(&mut t.max_children, 10..=5000).logarithmic(true));
                ui.end_row();
            });

            ui.add_space(8.0);
            ui.heading("Analyse IA");
            egui::Grid::new("ai").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                ui.label("Modèle Claude");
                ui.text_edit_singleline(d.ai_models.entry(ProviderKind::ClaudeApi).or_default());
                ui.end_row();
                ui.label("Effort de raisonnement");
                egui::ComboBox::from_id_salt("effort").selected_text(d.ai_effort.clone()).show_ui(ui, |ui| {
                    for e in ["low", "medium", "high", "xhigh", "max"] {
                        ui.selectable_value(&mut d.ai_effort, e.to_string(), e);
                    }
                });
                ui.end_row();
            });
            ui.label(RichText::new("La clé API est lue dans la variable d'environnement ANTHROPIC_API_KEY (jamais enregistrée sur disque).").weak());

            ui.add_space(12.0);
            let mut save = false;
            let mut reset = false;
            ui.horizontal(|ui| {
                save = ui.button(RichText::new("💾 Appliquer et enregistrer").strong()).clicked();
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
