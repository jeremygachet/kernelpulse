//! "Settings" tab.

use eframe::egui::{self, RichText};

use super::ai_view::{AiUi, KeyState, Notice, error_text, provider_name};
use super::help::{HelpTopic, SettingsTopic, help_icon};
use super::local_time::format_local;
use super::theme::{self, Level, SCALE_MAX, SCALE_MIN};
use super::{App, icons};
use crate::tr;
use kernelpulse_core::analyzer::AnomalyKind;
use kernelpulse_core::config::{
    DEFAULT_CLAUDE_MODEL, NotifyPreset, ProviderKind, Settings, ThemePref, UiMode,
};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::now_ts;

const MIB: f64 = 1024.0 * 1024.0;

/// A section heading followed by the "?" icon of its help topic. Returns the heading's response.
pub(super) fn heading_with_help(
    ui: &mut egui::Ui,
    text: &str,
    topic: SettingsTopic,
) -> egui::Response {
    ui.horizontal(|ui| {
        let heading = ui.heading(text);
        help_icon(ui, HelpTopic::Settings(topic));
        heading
    })
    .inner
}

/// The permanent helper of a section: a short static text under its heading.
pub(super) fn helper(ui: &mut egui::Ui, topic: SettingsTopic) {
    ui.label(RichText::new(crate::i18n::tr_key(topic.helper_key())).weak());
}

/// One row of a settings grid: a label and its control, linked for screen readers.
fn row(ui: &mut egui::Ui, label: &str, control: impl FnOnce(&mut egui::Ui) -> egui::Response) {
    let l = ui.label(label);
    control(ui).labelled_by(l.id);
    ui.end_row();
}

/// Drops blank model names (the provider default applies) and keeps the Claude API entry the
/// settings promise to have.
pub(super) fn normalize_ai_models(s: &mut Settings) {
    for model in s.ai_models.values_mut() {
        *model = model.trim().to_string();
    }
    s.ai_models.retain(|_, m| !m.is_empty());
    s.ai_models
        .entry(ProviderKind::ClaudeApi)
        .or_insert_with(|| DEFAULT_CLAUDE_MODEL.to_string());
}

/// Colored one-line message of the AI section.
/// The draft after "Default values": the fields of the tab go back to their defaults, but what
/// the tab does not edit stays. That is the language (a live choice), the ignore rules (managed
/// from the problems tab), the interface mode, the first-launch notice flag, the notifications,
/// the background interval and the remembered tour state (so the tour is offered once). Saving the draft must not wipe any of them.
fn reset_edited_fields(draft: &Settings) -> Settings {
    Settings {
        language: draft.language,
        ignore: draft.ignore.clone(),
        ui_mode: draft.ui_mode,
        not_antivirus_notice_seen: draft.not_antivirus_notice_seen,
        notifications: draft.notifications,
        notification_policy: draft.notification_policy.clone(),
        notifications_snoozed_until: draft.notifications_snoozed_until,
        background_interval_ms: draft.background_interval_ms,
        tutorial: draft.tutorial,
        ..Settings::default()
    }
}

fn notice_line(ui: &mut egui::Ui, notice: &Notice) {
    let t = theme::current(ui.ctx());
    let (level, text) = match notice {
        Notice::KeySaved => (Level::Ok, tr!("settings.ai_key_saved").to_string()),
        Notice::KeyDeleted => (Level::Ok, tr!("settings.ai_key_deleted").to_string()),
        Notice::KeySaveFailed(e) => (
            Level::Crit,
            tr!("settings.ai_key_save_failed", error = format!("{e:#}")),
        ),
        Notice::KeyDeleteFailed(e) => (
            Level::Crit,
            tr!("settings.ai_key_delete_failed", error = format!("{e:#}")),
        ),
        Notice::TestOk(detail) => (Level::Ok, tr!("settings.ai_test_ok", detail = detail)),
        Notice::TestFailed(e) => (
            Level::Crit,
            tr!("settings.ai_test_failed", error = error_text(e)),
        ),
    };
    ui.label(RichText::new(format!("{} {text}", level.icon())).color(level.color(&t)));
}

/// The start of the next local day (Unix seconds): "until tomorrow". A day lasts 23 to 25 hours
/// around a clock change, which the calendar handles; 24 hours from now if it cannot.
fn tomorrow_ts(now: f64) -> f64 {
    let next_midnight = jiff::Timestamp::from_second(now as i64)
        .ok()
        .and_then(|t| {
            t.to_zoned_datetime(jiff::tz::TimeZone::system())
                .tomorrow()
                .ok()?
                .start_of_day()
                .ok()
        })
        .map(|z| z.timestamp().as_second() as f64);
    next_midnight.unwrap_or(now + 24.0 * 3600.0)
}

/// Sets or clears the snooze at once: it is a pause, not a preference, so it does not wait for
/// "Apply and save" (nor does it save the other edits of the draft). The live settings and the
/// file get the new deadline and the collector is told to re-read them.
fn commit_snooze(app: &mut App, until: Option<f64>) {
    app.settings_draft.notifications_snoozed_until = until;
    let live = {
        let Ok(mut w) = app.settings.write() else {
            return;
        };
        w.notifications_snoozed_until = until;
        w.clone()
    };
    if app.persist_settings
        && let Err(e) = live.save()
    {
        app.notify(tr!("settings.save_failed", error = format!("{e:#}")), true);
        return;
    }
    if let Err(e) = app.maintenance.reload_settings() {
        app.notify(
            tr!("retention.reload_failed", error = format!("{e:#}")),
            true,
        );
    }
}

/// The notifications section: the general switch (with its warning), the level, the kinds
/// (advanced mode) and the snooze.
fn notify_section(app: &mut App, ui: &mut egui::Ui) {
    let t = theme::current(ui.ctx());
    heading_with_help(ui, tr!("settings.notify"), SettingsTopic::Notifications);
    helper(ui, SettingsTopic::Notifications);
    let advanced = app.ui_mode() == UiMode::Advanced;
    let d = &mut app.settings_draft;
    ui.checkbox(&mut d.notifications, tr!("settings.notify_master"));
    if !d.notifications {
        // The security alerts stop with the general switch: said in words and with an icon.
        ui.label(
            RichText::new(format!(
                "{} {}",
                Level::Warn.icon(),
                tr!("settings.notify_off_warning")
            ))
            .color(t.warn),
        );
    }
    let mut snooze: Option<Option<f64>> = None;
    ui.add_enabled_ui(d.notifications, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("settings.notify_preset"));
            for (preset, key) in [
                (NotifyPreset::Silent, "settings.notify_preset.silent"),
                (NotifyPreset::Balanced, "settings.notify_preset.balanced"),
                (NotifyPreset::Detailed, "settings.notify_preset.detailed"),
            ] {
                ui.selectable_value(
                    &mut d.notification_policy.preset,
                    preset,
                    crate::i18n::tr_key(key),
                );
            }
        });
        let desc = match d.notification_policy.preset {
            NotifyPreset::Silent => "settings.notify_preset.silent.desc",
            NotifyPreset::Balanced => "settings.notify_preset.balanced.desc",
            NotifyPreset::Detailed => "settings.notify_preset.detailed.desc",
        };
        ui.label(RichText::new(crate::i18n::tr_key(desc)).weak());
        if advanced {
            ui.add_space(4.0);
            ui.label(tr!("settings.notify_kinds"));
            ui.horizontal_wrapped(|ui| {
                // An impersonation has no switch, and a new application is only Info: it
                // never notifies, whatever the level.
                for &kind in AnomalyKind::ALL {
                    if matches!(
                        kind,
                        AnomalyKind::Impersonation | AnomalyKind::NewApplication
                    ) {
                        continue;
                    }
                    let mut on = !d.notification_policy.is_muted(kind);
                    if ui
                        .checkbox(&mut on, crate::i18n::tr_key(kind.label_key()))
                        .changed()
                    {
                        d.notification_policy.set_muted(kind, !on);
                    }
                }
            });
            ui.label(RichText::new(tr!("settings.notify_kinds_note")).weak());
        }
        ui.add_space(4.0);
        let now = now_ts();
        let active = d.notifications_snoozed_until.filter(|until| *until > now);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr!("settings.notify_snooze"));
            if ui.button(tr!("settings.notify_snooze_1h")).clicked() {
                snooze = Some(Some(now + 3600.0));
            }
            if ui.button(tr!("settings.notify_snooze_tomorrow")).clicked() {
                snooze = Some(Some(tomorrow_ts(now)));
            }
            if let Some(until) = active {
                ui.label(tr!(
                    "settings.notify_snoozed_until",
                    time = format_local(until, "%Y-%m-%d %H:%M")
                ));
                if ui.button(tr!("settings.notify_resume")).clicked() {
                    snooze = Some(None);
                }
            }
        });
        ui.label(RichText::new(tr!("settings.notify_snooze_note")).weak());
    });
    if let Some(until) = snooze {
        commit_snooze(app, until);
    }
}

/// The AI section: provider, model, API key (kept in the OS keyring, never in the settings),
/// and the connection test. Everything that can block (keyring, network, PATH) runs on a worker
/// thread.
fn ai_section(ui: &mut egui::Ui, d: &mut Settings, ai: &mut AiUi, lang: Lang) {
    ai.poll_job();
    ai.ensure_status(ui.ctx());
    let t = theme::current(ui.ctx());
    heading_with_help(ui, tr!("settings.ai"), SettingsTopic::Ai);
    helper(ui, SettingsTopic::Ai);
    let kind = d.ai_provider;
    egui::Grid::new("ai")
        .num_columns(2)
        .spacing([16.0, 6.0])
        .show(ui, |ui| {
            ui.label(tr!("settings.ai_provider"));
            ui.horizontal(|ui| {
                for &choice in ProviderKind::ALL {
                    ui.selectable_value(&mut d.ai_provider, choice, provider_name(choice));
                }
                if d.ai_provider != kind {
                    // The typed key belongs to the provider it was typed for.
                    ai.clear_key_input();
                }
            });
            ui.end_row();

            if kind == ProviderKind::ClaudeCodeCli {
                ui.label(tr!("settings.ai_cli"));
                let line = match ai.status.as_ref() {
                    None => RichText::new(tr!("settings.ai_checking")),
                    Some(s) => match s.cli() {
                        Some(path) => RichText::new(format!(
                            "{} {}",
                            Level::Ok.icon(),
                            tr!("settings.ai_cli_found", path = path.display())
                        ))
                        .color(t.ok),
                        None => RichText::new(format!(
                            "{} {}",
                            Level::Warn.icon(),
                            tr!("settings.ai_cli_missing")
                        ))
                        .color(t.warn),
                    },
                };
                ui.label(line);
                ui.end_row();
                return;
            }

            let mut model = d.ai_models.get(&kind).cloned().unwrap_or_default();
            let default_model = match kind {
                ProviderKind::ClaudeApi => DEFAULT_CLAUDE_MODEL,
                _ => tr!("ai.model_default"),
            };
            row(ui, tr!("settings.ai_model"), |ui| {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut model)
                        .hint_text(default_model)
                        .desired_width(260.0),
                );
                if r.changed() {
                    d.ai_models.insert(kind, model.clone());
                }
                r
            });
            if kind == ProviderKind::ClaudeApi {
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
            }

            let label = ui.label(tr!("settings.ai_key"));
            ui.horizontal(|ui| {
                let field = ui.add(
                    egui::TextEdit::singleline(&mut ai.key_input)
                        .password(true)
                        .hint_text(tr!("settings.ai_key_hint"))
                        .desired_width(260.0),
                );
                field.labelled_by(label.id);
                let can_save = !ai.busy() && !ai.key_input.trim().is_empty();
                let save = ui.add_enabled(
                    can_save,
                    egui::Button::new(format!(
                        "{} {}",
                        icons::FLOPPY_DISK,
                        tr!("settings.ai_key_save")
                    )),
                );
                if save.clicked() {
                    ai.save_key(ui.ctx(), kind);
                }
                let delete = ui.add_enabled(
                    !ai.busy(),
                    egui::Button::new(format!(
                        "{} {}",
                        icons::TRASH,
                        tr!("settings.ai_key_delete")
                    )),
                );
                if delete.clicked() {
                    ai.delete_key(ui.ctx(), kind);
                }
            });
            ui.end_row();

            ui.label("");
            let state = match ai.status.as_ref() {
                None => RichText::new(tr!("settings.ai_checking")),
                Some(s) => match s.key(kind) {
                    KeyState::Stored => RichText::new(format!(
                        "{} {}",
                        Level::Ok.icon(),
                        tr!("settings.ai_key_stored")
                    ))
                    .color(t.ok),
                    KeyState::FromEnv => RichText::new(format!(
                        "{} {}",
                        Level::Info.icon(),
                        tr!("settings.ai_key_env")
                    ))
                    .color(t.info),
                    KeyState::Missing => RichText::new(format!(
                        "{} {}",
                        Level::Warn.icon(),
                        tr!("settings.ai_key_missing")
                    ))
                    .color(t.warn),
                    KeyState::Unavailable => RichText::new(format!(
                        "{} {}",
                        Level::Warn.icon(),
                        tr!("settings.ai_key_unavailable")
                    ))
                    .color(t.warn),
                },
            };
            ui.label(state);
            ui.end_row();
        });
    if kind != ProviderKind::ClaudeCodeCli {
        ui.label(RichText::new(tr!("settings.ai_key_note")).weak());
    }
    ui.horizontal(|ui| {
        let test = ui.add_enabled(
            !ai.busy(),
            egui::Button::new(format!(
                "{} {}",
                icons::ARROWS_CLOCKWISE,
                tr!("settings.ai_test")
            )),
        );
        if test.clicked() {
            ai.test_connection(ui.ctx(), d.clone(), lang);
        }
        if ai.testing {
            ui.label(tr!("settings.ai_testing"));
        } else if let Some(notice) = &ai.notice {
            notice_line(ui, notice);
        }
    });
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let lang = app.current_lang();
    let mut language_pick: Option<Option<Lang>> = None;
    let current_language = app.settings.read().ok().and_then(|s| s.language);
    egui::CentralPanel::default().show(ui, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            let d = &mut app.settings_draft;
            heading_with_help(ui, tr!("settings.appearance"), SettingsTopic::Appearance);
            helper(ui, SettingsTopic::Appearance);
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
            heading_with_help(ui, tr!("settings.collect"), SettingsTopic::Collector);
            helper(ui, SettingsTopic::Collector);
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

            if app.ui_mode() == UiMode::Advanced && ui.link(tr!("retention.flush.link")).clicked() {
                app.retention_ui.show_flush_section();
            }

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
            notify_section(app, ui);

            ui.add_space(8.0);
            ai_section(ui, &mut app.settings_draft, &mut app.ai, lang);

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
                app.settings_draft = reset_edited_fields(&app.settings_draft);
                // The reset may change the provider: the typed key belonged to the previous one.
                app.ai.clear_key_input();
            }
            if save {
                let mut s = app.settings_draft.clone();
                normalize_ai_models(&mut s);
                app.settings_draft.ai_models = s.ai_models.clone();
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
