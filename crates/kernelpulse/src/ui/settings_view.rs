//! "Settings" tab.

use eframe::egui::{self, RichText};

use super::theme::{SCALE_MAX, SCALE_MIN};
use super::{App, icons};
use crate::tr;
use kernelpulse_core::config::{ProviderKind, Settings, ThemePref};
use kernelpulse_core::lang::Lang;

const MIB: f64 = 1024.0 * 1024.0;

/// One row of a settings grid: a label and its control, linked for screen readers.
fn row(ui: &mut egui::Ui, label: &str, control: impl FnOnce(&mut egui::Ui) -> egui::Response) {
    let l = ui.label(label);
    control(ui).labelled_by(l.id);
    ui.end_row();
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let mut language_pick: Option<Option<Lang>> = None;
    let current_language = app.settings.read().ok().and_then(|s| s.language);
    egui::CentralPanel::default().show(ui, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            let d = &mut app.settings_draft;
            ui.heading(tr!("settings.appearance"));
            egui::Grid::new("appearance")
                .num_columns(2)
                .spacing([16.0, 6.0])
                .show(ui, |ui| {
                    ui.label(tr!("settings.theme"));
                    ui.horizontal(|ui| {
                        for (pref, label) in [
                            (ThemePref::System, tr!("settings.theme.system")),
                            (ThemePref::Light, tr!("settings.theme.light")),
                            (ThemePref::Dark, tr!("settings.theme.dark")),
                        ] {
                            ui.selectable_value(&mut d.theme, pref, label);
                        }
                    });
                    ui.end_row();
                    row(ui, tr!("settings.text_size"), |ui| {
                        ui.add(
                            egui::Slider::new(&mut d.text_scale, SCALE_MIN..=SCALE_MAX)
                                .custom_formatter(|v, _| format!("{:.0} %", v * 100.0))
                                .custom_parser(|text| {
                                    text.trim()
                                        .trim_end_matches('%')
                                        .trim()
                                        .parse::<f64>()
                                        .ok()
                                        .map(|v| v / 100.0)
                                }),
                        )
                    });
                    ui.label(tr!("settings.language"));
                    ui.horizontal(|ui| {
                        // Applied at once (no restart), like the selector of the top bar.
                        for (choice, label) in [
                            (None, tr!("settings.language.auto")),
                            (Some(Lang::En), tr!("settings.language.en")),
                            (Some(Lang::Fr), tr!("settings.language.fr")),
                        ] {
                            if ui
                                .selectable_label(current_language == choice, label)
                                .clicked()
                            {
                                language_pick = Some(choice);
                            }
                        }
                    });
                    ui.end_row();
                });

            ui.add_space(8.0);
            ui.heading(tr!("settings.collect"));
            egui::Grid::new("collect")
                .num_columns(2)
                .spacing([16.0, 6.0])
                .show(ui, |ui| {
                    row(ui, tr!("settings.refresh"), |ui| {
                        ui.add(egui::Slider::new(&mut d.refresh_ms, 250..=10_000).logarithmic(true))
                    });
                    row(ui, tr!("settings.memory_window"), |ui| {
                        ui.add(egui::Slider::new(&mut d.memory_window_secs, 60.0..=3600.0))
                    });
                    row(ui, tr!("settings.persist_every"), |ui| {
                        ui.add(
                            egui::Slider::new(&mut d.persist_every_secs, 1.0..=300.0)
                                .logarithmic(true),
                        )
                    });
                    row(ui, tr!("settings.persist_top"), |ui| {
                        ui.add(egui::Slider::new(&mut d.persist_top_n, 5..=200))
                    });
                });

            ui.add_space(8.0);
            super::retention_view::show(app, ui);
            let d = &mut app.settings_draft;

            ui.add_space(8.0);
            ui.heading(tr!("settings.thresholds"));
            let t = &mut d.thresholds;
            egui::Grid::new("thresholds")
                .num_columns(2)
                .spacing([16.0, 6.0])
                .show(ui, |ui| {
                    row(ui, tr!("settings.cpu_pct"), |ui| {
                        ui.add(egui::Slider::new(&mut t.cpu_sustained_pct, 10.0..=800.0))
                    });
                    row(ui, tr!("settings.for_at_least"), |ui| {
                        ui.add(egui::Slider::new(&mut t.cpu_sustained_secs, 5.0..=600.0))
                    });
                    row(ui, tr!("settings.mem_warn"), |ui| {
                        ui.add(egui::Slider::new(&mut t.mem_share_warn, 0.05..=0.9))
                    });
                    row(ui, tr!("settings.mem_crit"), |ui| {
                        ui.add(egui::Slider::new(&mut t.mem_share_crit, 0.1..=0.95))
                    });
                    row(ui, tr!("settings.leak_window"), |ui| {
                        ui.add(egui::Slider::new(&mut t.leak_window_secs, 60.0..=3600.0))
                    });
                    let mut leak = t.leak_min_bytes_per_min / MIB;
                    row(ui, tr!("settings.leak_growth"), |ui| {
                        let r = ui.add(egui::Slider::new(&mut leak, 0.1..=500.0).logarithmic(true));
                        if r.changed() {
                            t.leak_min_bytes_per_min = leak * MIB;
                        }
                        r
                    });
                    let mut io = t.io_bps / MIB;
                    row(ui, tr!("settings.io_rate"), |ui| {
                        let r = ui.add(egui::Slider::new(&mut io, 1.0..=2000.0).logarithmic(true));
                        if r.changed() {
                            t.io_bps = io * MIB;
                        }
                        r
                    });
                    row(ui, tr!("settings.for_at_least"), |ui| {
                        ui.add(egui::Slider::new(&mut t.io_sustained_secs, 5.0..=600.0))
                    });
                    row(ui, tr!("settings.stuck"), |ui| {
                        ui.add(egui::Slider::new(&mut t.stuck_secs, 1.0..=300.0))
                    });
                    row(ui, tr!("settings.crash_count"), |ui| {
                        ui.add(egui::Slider::new(&mut t.crash_loop_count, 2..=50))
                    });
                    row(ui, tr!("settings.crash_window"), |ui| {
                        ui.add(egui::Slider::new(
                            &mut t.crash_loop_window_secs,
                            10.0..=1800.0,
                        ))
                    });
                    row(ui, tr!("settings.max_children"), |ui| {
                        ui.add(egui::Slider::new(&mut t.max_children, 10..=5000).logarithmic(true))
                    });
                });

            ui.add_space(8.0);
            ui.heading(tr!("settings.ai"));
            egui::Grid::new("ai")
                .num_columns(2)
                .spacing([16.0, 6.0])
                .show(ui, |ui| {
                    row(ui, tr!("settings.ai_model"), |ui| {
                        ui.text_edit_singleline(
                            d.ai_models.entry(ProviderKind::ClaudeApi).or_default(),
                        )
                    });
                    row(ui, tr!("settings.ai_effort"), |ui| {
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
            ui.label(RichText::new(tr!("settings.ai_key_note")).weak());

            ui.add_space(12.0);
            let mut save = false;
            let mut reset = false;
            ui.horizontal(|ui| {
                save = ui
                    .button(
                        RichText::new(format!("{} {}", icons::FLOPPY_DISK, tr!("settings.save")))
                            .strong(),
                    )
                    .clicked();
                reset = ui.button(tr!("settings.reset")).clicked();
            });
            if reset {
                // The language is a live choice: resetting the other settings keeps it.
                let language = app.settings_draft.language;
                app.settings_draft = Settings::default();
                app.settings_draft.language = language;
            }
            if save {
                let s = app.settings_draft.clone();
                if let Ok(mut w) = app.settings.write() {
                    *w = s.clone();
                }
                let saved = if app.persist_settings {
                    s.save()
                } else {
                    Ok(())
                };
                match saved {
                    Ok(()) => {
                        // Tell the process that writes the history that the settings changed.
                        match app.maintenance.reload_settings() {
                            Ok(()) => app.notify(tr!("settings.saved"), false),
                            Err(e) => app.notify(
                                tr!("retention.reload_failed", error = format!("{e:#}")),
                                true,
                            ),
                        }
                    }
                    Err(e) => {
                        app.notify(tr!("settings.save_failed", error = format!("{e:#}")), true)
                    }
                }
            }
        });
    });
    if let Some(choice) = language_pick {
        app.set_language(choice);
    }
}
