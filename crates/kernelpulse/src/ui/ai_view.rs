//! "AI analysis" tab: context preparation, explicit sending, report display.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Instant;

use eframe::egui::{self, RichText};

use super::theme::{self, Level};
use super::widgets::markdown;
use super::{App, icons};
use crate::tr;
use kernelpulse_ai::context::{ContextInput, build};
use kernelpulse_ai::{AiReport, SYSTEM_PROMPT, default_provider};
use kernelpulse_core::config::ProviderKind;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::model::{Pid, now_ts};

#[derive(Default)]
pub struct AiUi {
    pub target: Option<Pid>,
    question: String,
    context: Option<String>,
    show_context: bool,
    running: Option<(Receiver<anyhow::Result<AiReport>>, Instant)>,
    result: Option<(String, Result<AiReport, String>)>,
    /// Overrides the presence of the API key in the environment (tests freeze it).
    key_present: Option<bool>,
}

impl AiUi {
    pub fn reset_for_target(&mut self) {
        self.context = None;
        self.result = None;
        self.show_context = false;
    }

    /// Fixes whether an API key counts as present, instead of reading the environment.
    pub fn force_key_present(&mut self, present: bool) {
        self.key_present = Some(present);
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    fn poll(&mut self, target_label: &str) {
        let Some((rx, _)) = &self.running else { return };
        match rx.try_recv() {
            Ok(r) => {
                self.result = Some((target_label.to_string(), r.map_err(|e| format!("{e:#}"))));
                self.running = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.result = Some((
                    target_label.to_string(),
                    Err(tr!("ai.thread_stopped").to_string()),
                ));
                self.running = None;
            }
        }
    }
}

fn prepare_context(app: &App, pid: Pid, question: &str) -> Option<String> {
    let g = app.collector.shared.lock().ok()?;
    let procs = &g.snapshot.processes;
    let p = procs.iter().find(|p| p.pid == pid)?;
    let (past, starts) = match Store::open(&app.db_path) {
        Ok(s) => (
            s.anomalies_for(&p.name, 10).unwrap_or_default(),
            s.start_count(&p.name, now_ts() - 86_400.0).ok(),
        ),
        Err(_) => (Vec::new(), None),
    };
    Some(build(&ContextInput {
        proc_: p,
        parent: p.ppid.and_then(|pp| procs.iter().find(|x| x.pid == pp)),
        children: procs.iter().filter(|c| c.ppid == Some(pid)).collect(),
        system: &g.snapshot.system,
        series: g.history.series(pid),
        active_anomalies: g.analyzer.for_pid(pid).collect(),
        past_anomalies: past,
        starts_24h: starts,
        user_question: question.to_string(),
    }))
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let (model, effort) = app
        .settings
        .read()
        .map(|s| {
            (
                s.ai_models
                    .get(&ProviderKind::ClaudeApi)
                    .cloned()
                    .unwrap_or_default(),
                s.ai_effort.clone(),
            )
        })
        .unwrap_or_default();
    let target_label = app.ai.target.and_then(|pid| {
        let g = app.collector.shared.lock().ok()?;
        g.snapshot
            .processes
            .iter()
            .find(|p| p.pid == pid)
            .map(|p| format!("{} (PID {pid})", p.name))
    });
    app.ai.poll(target_label.as_deref().unwrap_or("?"));
    let key_present = app
        .ai
        .key_present
        .unwrap_or_else(|| std::env::var("ANTHROPIC_API_KEY").is_ok_and(|k| !k.trim().is_empty()));
    let t = theme::current(ui.ctx());

    egui::CentralPanel::default().show(ui, |ui| {
        ui.heading(tr!("ai.title"));
        ui.label(RichText::new(tr!("ai.intro", model = &model, effort = &effort)).weak());
        if !key_present {
            ui.label(
                RichText::new(format!("{} {}", Level::Warn.icon(), tr!("ai.no_key"))).color(t.warn),
            );
        }
        ui.separator();

        let Some(pid) = app.ai.target else {
            ui.label(tr!("ai.pick"));
            return;
        };
        let Some(label) = target_label.clone() else {
            ui.label(tr!("ai.gone", pid = pid));
            return;
        };
        ui.label(
            RichText::new(tr!("ai.target", label = &label))
                .strong()
                .size(16.0),
        );
        ui.horizontal(|ui| {
            ui.label(tr!("ai.question"));
            ui.add(
                egui::TextEdit::singleline(&mut app.ai.question)
                    .hint_text(tr!("ai.question_hint"))
                    .desired_width(520.0),
            );
        });
        ui.horizontal(|ui| {
            if ui
                .button(format!("{} {}", icons::CLIPBOARD_TEXT, tr!("ai.prepare")))
                .clicked()
            {
                app.ai.context = prepare_context(app, pid, &app.ai.question.clone());
                app.ai.show_context = true;
            }
            let can_send = key_present && app.ai.context.is_some() && app.ai.running.is_none();
            let send = ui
                .add_enabled(
                    can_send,
                    egui::Button::new(
                        RichText::new(format!("{} {}", icons::ROCKET_LAUNCH, tr!("ai.send")))
                            .strong(),
                    ),
                )
                .on_disabled_hover_text(tr!("ai.send_disabled"));
            if send.clicked()
                && let Some(context) = app.ai.context.clone()
            {
                let (tx, rx) = channel();
                let (m, e) = (model.clone(), effort.clone());
                std::thread::spawn(move || {
                    let r =
                        default_provider(&m, &e).and_then(|p| p.analyze(SYSTEM_PROMPT, &context));
                    let _ = tx.send(r);
                });
                app.ai.running = Some((rx, Instant::now()));
                app.ai.result = None;
            }
            if let Some((_, started)) = &app.ai.running {
                ui.spinner();
                ui.label(tr!("ai.running", n = started.elapsed().as_secs()));
            }
        });

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let Some(c) = &app.ai.context {
                    egui::CollapsingHeader::new(tr!("ai.dossier"))
                        .open(Some(app.ai.show_context))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(c).monospace().small())
                                    .selectable(true),
                            );
                        })
                        .header_response
                        .clicked()
                        .then(|| app.ai.show_context = !app.ai.show_context);
                }
                if let Some((who, res)) = &app.ai.result {
                    ui.separator();
                    match res {
                        Ok(r) => {
                            ui.label(
                                RichText::new(tr!(
                                    "ai.report",
                                    who = who,
                                    model = &r.model,
                                    input = r.input_tokens,
                                    output = r.output_tokens
                                ))
                                .weak(),
                            );
                            if ui.small_button(tr!("ai.copy")).clicked() {
                                ui.ctx().copy_text(r.text.clone());
                            }
                            ui.add_space(4.0);
                            markdown(ui, &r.text);
                        }
                        Err(e) => {
                            ui.label(
                                RichText::new(format!(
                                    "{} {}",
                                    Level::Crit.icon(),
                                    tr!("ai.failed", error = e)
                                ))
                                .color(t.crit),
                            );
                        }
                    }
                }
            });
    });
}
