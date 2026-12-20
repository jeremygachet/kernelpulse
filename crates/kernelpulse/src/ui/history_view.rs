//! "History" tab: persisted data (SQLite), and the rows still waiting in the collector's write
//! buffer.
//!
//! The displayed period is the one of the other views ([`super::period`]). Everything is read on
//! a worker thread: the curves and the lists separately, because the lists of a long period take
//! longer.
//!
//! The collector writes its measurements every few minutes (its write delay). The curves show
//! the waiting rows too: they are asked of the collector (`WriteControl::pending_rows`) on a
//! worker thread, only while this tab is on screen, at most every [`PENDING_POLL_EVERY`] and
//! when a new sample arrived. A row already written is counted once (see `Store::curve`). The
//! lists (top consumers, events, anomalies) read the database only: a permanent note says how
//! many minutes they lack. Without a collector, or with one of another version, the curves come
//! from the database alone, and a note says so.

use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};

use super::ai_view::explain_alert_button;
use super::collector_start::StartAdvice;
use super::help::next_step::{ErrorKind, next_step};
use super::help::{GeneralTopic, HelpTopic, SettingsTopic, help_icon};
use super::period::{self, CurveQuery, Env, Load, PendingPoll, Period, Shown, Window, window_plot};
use super::simple::AUTOSTART_COMMAND;
use super::theme::{self, Level, Series};
use super::tour::{steps, tour_anchor};
use super::widgets::{fmt_bytes, fmt_num};
use super::{App, Tab, icons};
use crate::i18n::tr_dynamic;
use crate::tr;
use kernelpulse_ai::subject::{AiSubject, AlertRef};
use kernelpulse_core::history::store::{StoredAnomaly, StoredEvent, TopConsumer};
use kernelpulse_core::insights::triage;
use kernelpulse_core::ipc::PendingRows;
use kernelpulse_core::model::now_ts;

/// The waiting rows are asked of the collector at most this often.
pub const PENDING_POLL_EVERY: Duration = Duration::from_secs(10);

/// The lists are read again at most this often.
const LISTS_EVERY: Duration = Duration::from_secs(15);

/// A CPU curve and a memory curve.
type Curves = [Vec<[f64; 2]>; 2];

/// The curves of the machine, and those of the selected program.
#[derive(Default)]
struct Plots {
    system: Curves,
    program: Option<(String, Curves)>,
}

#[derive(Default)]
struct Lists {
    top: Vec<TopConsumer>,
    events: Vec<StoredEvent>,
    anomalies: Vec<StoredAnomaly>,
}

pub struct HistoryUi {
    plots: Plots,
    plots_load: Load<Plots>,
    plots_shown: Shown,
    /// Why the last reading of the curves failed. Every reading tries again.
    plots_error: Option<String>,
    lists: Lists,
    lists_load: Load<Lists>,
    lists_shown: Shown,
    /// Why the last reading of the lists failed.
    lists_error: Option<String>,
    selected_program: Option<String>,
    sub: SubTab,
    /// The rows waiting in the collector's buffer.
    pending: PendingPoll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubTab {
    Consumers,
    Events,
    Anomalies,
}

impl Default for HistoryUi {
    fn default() -> Self {
        Self {
            plots: Plots::default(),
            plots_load: Load::default(),
            plots_shown: Shown::Fresh,
            plots_error: None,
            lists: Lists::default(),
            lists_load: Load::default(),
            lists_shown: Shown::Fresh,
            lists_error: None,
            selected_program: None,
            sub: SubTab::Consumers,
            pending: PendingPoll::new(PENDING_POLL_EVERY),
        }
    }
}

impl HistoryUi {
    /// Changes how often the waiting rows are asked of the collector (tests).
    pub fn set_pending_poll_every(&mut self, every: Duration) {
        self.pending.every = every;
    }

    /// Nothing at all to show: no curve and no list.
    fn is_empty(&self) -> bool {
        let l = &self.lists;
        self.plots.system[0].is_empty()
            && l.top.is_empty()
            && l.events.is_empty()
            && l.anomalies.is_empty()
    }

    /// Reads what `window` shows when it is due, and takes in what was read.
    fn refresh(&mut self, ctx: &egui::Context, env: &Env, window: &Window) {
        let key = window.key(self.selected_program.clone().unwrap_or_default());
        if self
            .plots_load
            .is_due(ctx, env, &key, period::refresh_every(window.span()))
        {
            // The measures in memory are left out: without a collector, a note says that the
            // curves come from the database.
            let query = CurveQuery::new(env, window, self.pending.rows(), &[]);
            let selected = self.selected_program.clone();
            self.plots_load.start(ctx, env, key, move |store| {
                let program = match selected {
                    Some(name) => {
                        let curves = query.program(store, &name)?;
                        Some((name, curves))
                    }
                    None => None,
                };
                Ok(Plots {
                    system: query.system(store)?,
                    program,
                })
            });
        }
        let key = window.key("");
        let every = period::refresh_every(window.span()).max(LISTS_EVERY);
        if self.lists_load.is_due(ctx, env, &key, every) {
            let range = window.range();
            self.lists_load.start(ctx, env, key, move |store| {
                let Some(store) = store else {
                    return Ok(Lists::default());
                };
                Ok(Lists {
                    top: store.top_consumers(range, 60)?,
                    events: store.recent_events(range, 500)?,
                    anomalies: store.recent_anomalies(range, 500)?,
                })
            });
        }
        if let Some(answer) = self.plots_load.poll() {
            (self.plots, self.plots_error) = value_or_reason(answer);
        }
        if let Some(answer) = self.lists_load.poll() {
            (self.lists, self.lists_error) = value_or_reason(answer);
        }
        // What was read for another window is not shown under this one.
        self.plots_shown = self.plots_load.shown(&window.key(""));
        if self.plots_shown != Shown::Fresh {
            self.plots = Plots::default();
        }
        self.lists_shown = self.lists_load.shown(&window.key(""));
        if self.lists_shown != Shown::Fresh {
            self.lists = Lists::default();
        }
    }
}

/// What a reading gave, or nothing with the reason to show.
/// The alert of a row of the history, as the list holds it.
fn alert_ref(a: &StoredAnomaly) -> AlertRef {
    AlertRef {
        ts: a.ts,
        pid: u32::try_from(a.pid).unwrap_or(0),
        name: a.name.clone(),
        kind: a.kind.clone(),
    }
}

fn value_or_reason<T: Default>(answer: Result<T, String>) -> (T, Option<String>) {
    match answer {
        Ok(value) => (value, None),
        Err(e) => (T::default(), Some(e)),
    }
}

fn fmt_ts(ts: f64) -> String {
    super::local_time::format_local(ts, "%d/%m %H:%M:%S")
}

/// The notes above the curves: rows not written yet (with the help on the write delay), a write
/// that keeps failing (with what to do), or curves from the database alone.
fn pending_notes(ui: &mut egui::Ui, pending: Option<&Result<Arc<PendingRows>, String>>) {
    let t = theme::current(ui.ctx());
    match pending {
        Some(Ok(p)) => {
            if let Some(error) = &p.info.last_error {
                let next = next_step(ErrorKind::from_write_error(error));
                ui.label(
                    RichText::new(format!(
                        "{} {}",
                        Level::Warn.icon(),
                        tr!("history.write_failing", error = error, next = next)
                    ))
                    .color(Level::Warn.color(&t)),
                );
            }
            if p.info.rows > 0 && p.info.since_ts > 0.0 {
                let minutes = ((now_ts() - p.info.since_ts) / 60.0).ceil().max(1.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!(
                        "{} {}",
                        icons::TIMER,
                        tr!("history.pending_note", n = minutes as u64)
                    ));
                    help_icon(ui, HelpTopic::Settings(SettingsTopic::Flush));
                });
            }
        }
        Some(Err(_)) => {
            ui.label(
                RichText::new(format!("{} {}", Level::Info.icon(), tr!("history.db_only")))
                    .color(Level::Info.color(&t)),
            );
        }
        None => {}
    }
}

/// Nothing recorded yet: what is missing, and how to start the collector: the exact command to
/// copy, or where the button of the banner is. Nothing is started from here.
fn empty_history(ui: &mut egui::Ui, advice: StartAdvice) {
    ui.add_space(8.0);
    ui.label(format!(
        "{} {}",
        Level::Info.icon(),
        tr!("history.empty.title")
    ));
    if advice != StartAdvice::Command {
        if advice == StartAdvice::Button {
            ui.label(tr!("history.empty.start"));
        }
        return;
    }
    ui.label(tr!("history.empty.command"));
    ui.horizontal_wrapped(|ui| {
        ui.add(egui::Label::new(RichText::new(AUTOSTART_COMMAND).monospace()).selectable(true));
        if ui.button(tr!("history.empty.copy")).clicked() {
            ui.ctx().copy_text(AUTOSTART_COMMAND.to_string());
        }
    });
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let (mem_total, sample_ts, live) = app
        .collector
        .shared
        .lock()
        .map(|g| {
            let system = &g.snapshot.system;
            (
                system.mem_total,
                system.ts,
                period::live_samples(&g.history),
            )
        })
        .unwrap_or_default();
    let db_path = app.db_path.clone();
    let insights_on = app.settings.read().is_ok_and(|s| s.insights.enabled);
    let env = Env::new(app, Period::Hour, now_ts(), mem_total);
    let window = app.period.window(&env);
    let advice = app.collector_start.advice();
    let h = &mut app.history;
    if h.pending
        .poll(&env.control, window.from, sample_ts, ui.ctx())
    {
        h.plots_load.again();
    }
    h.refresh(ui.ctx(), &env, &window);

    let mut explain: Option<AlertRef> = None;
    egui::CentralPanel::default().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.heading(tr!("history.title"));
            help_icon(ui, HelpTopic::General(GeneralTopic::History));
            ui.separator();
            if ui
                .button(format!(
                    "{} {}",
                    icons::ARROWS_CLOCKWISE,
                    tr!("history.refresh")
                ))
                .clicked()
            {
                h.plots_load.again();
                h.lists_load.again();
                app.period.read_again();
            }
            ui.label(
                RichText::new(tr!("history.database", path = db_path.display()))
                    .weak()
                    .small(),
            );
        });
        tour_anchor(ui, steps::ANCHOR_HISTORY);
        // Before the error: another window is the way out of a reading that failed.
        if app.period.show(ui, &env, &live) {
            app.tab = Tab::Settings;
        }
        if let Some(e) = h.plots_error.as_ref().or(h.lists_error.as_ref()) {
            ui.label(
                RichText::new(format!(
                    "{} {}",
                    Level::Crit.icon(),
                    tr!("history.open_error", error = e)
                ))
                .color(theme::current(ui.ctx()).crit),
            );
            return;
        }
        let reading = [&h.plots_shown, &h.lists_shown].contains(&&Shown::Reading);
        app.period.note(
            ui,
            if reading {
                &Shown::Reading
            } else {
                &Shown::Fresh
            },
        );
        period::programs_note(ui, &window, &env);
        pending_notes(ui, h.pending.answer.as_ref());
        if h.is_empty() && app.period.nothing_recorded() {
            empty_history(ui, advice);
            return;
        }

        let range = (window.from - env.now, window.to - env.now);
        let [cpu, mem] = &h.plots.system;
        ui.label(RichText::new(tr!("history.system_plot")).strong());
        window_plot(
            ui,
            "hist_sys",
            140.0,
            vec![
                (
                    tr!("process.plot.cpu"),
                    period::relative_to(cpu, env.now),
                    Series::Cpu,
                ),
                (
                    tr!("process.plot.memory"),
                    period::relative_to(mem, env.now),
                    Series::Memory,
                ),
            ],
            range,
            Some(100.0),
            |v| format!("{v:.0}%"),
        );

        let mut close_program = false;
        if let Some((name, [cpu, mem])) = &h.plots.program {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("history.program_title", name = name)).strong());
                close_program =
                    theme::icon_button(ui, icons::X, tr!("history.close_program")).clicked();
            });
            let cpu = period::relative_to(cpu, env.now);
            let mem = period::relative_to(mem, env.now);
            ui.columns(2, |cols| {
                window_plot(
                    &mut cols[0],
                    "hist_prog_cpu",
                    110.0,
                    vec![(tr!("process.plot.cpu"), cpu, Series::Cpu)],
                    range,
                    None,
                    |v| format!("{v:.0}%"),
                );
                window_plot(
                    &mut cols[1],
                    "hist_prog_mem",
                    110.0,
                    vec![(tr!("history.series.memory"), mem, Series::Memory)],
                    range,
                    None,
                    |v| fmt_bytes(v.max(0.0) as u64),
                );
            });
        }
        if close_program {
            h.selected_program = None;
            h.plots.program = None;
        }

        ui.separator();
        ui.horizontal(|ui| {
            ui.selectable_value(&mut h.sub, SubTab::Consumers, tr!("history.sub.consumers"));
            ui.selectable_value(
                &mut h.sub,
                SubTab::Events,
                tr!("history.sub.events", n = h.lists.events.len()),
            );
            ui.selectable_value(
                &mut h.sub,
                SubTab::Anomalies,
                tr!("history.sub.anomalies", n = h.lists.anomalies.len()),
            );
        });

        let mut pick: Option<String> = None;
        match h.sub {
            SubTab::Consumers => {
                TableBuilder::new(ui)
                    .striped(true)
                    .resizable(true)
                    .sense(egui::Sense::click())
                    .column(Column::initial(220.0).clip(true))
                    .columns(Column::initial(100.0), 5)
                    .column(Column::remainder())
                    .header(20.0, |mut hd| {
                        for t in [
                            tr!("history.col.program"),
                            tr!("history.col.avg_cpu"),
                            tr!("history.col.max_cpu"),
                            tr!("history.col.avg_mem"),
                            tr!("history.col.max_mem"),
                            tr!("history.col.instances"),
                            tr!("history.col.samples"),
                        ] {
                            hd.col(|ui| {
                                ui.strong(t);
                            });
                        }
                    })
                    .body(|body| {
                        let top = &h.lists.top;
                        body.rows(20.0, top.len(), |mut row| {
                            let t = &top[row.index()];
                            row.set_selected(
                                h.selected_program.as_deref() == Some(t.name.as_str()),
                            );
                            row.col(|ui| {
                                ui.label(&t.name);
                            });
                            row.col(|ui| {
                                ui.monospace(tr!("common.percent", n = fmt_num(t.avg_cpu, 1)));
                            });
                            row.col(|ui| {
                                ui.monospace(tr!("common.percent", n = fmt_num(t.max_cpu, 1)));
                            });
                            row.col(|ui| {
                                ui.monospace(fmt_bytes(t.avg_mem as u64));
                            });
                            row.col(|ui| {
                                ui.monospace(fmt_bytes(t.max_mem.max(0) as u64));
                            });
                            row.col(|ui| {
                                ui.monospace(t.distinct_pids.to_string());
                            });
                            row.col(|ui| {
                                ui.monospace(t.samples.to_string());
                            });
                            if row.response().clicked() {
                                pick = Some(t.name.clone());
                            }
                        });
                    });
            }
            SubTab::Events => {
                TableBuilder::new(ui)
                    .striped(true)
                    .resizable(true)
                    .column(Column::initial(130.0))
                    .column(Column::initial(70.0))
                    .column(Column::initial(80.0))
                    .column(Column::initial(100.0))
                    .column(Column::remainder())
                    .header(20.0, |mut hd| {
                        for t in [
                            tr!("history.col.date"),
                            tr!("history.col.type"),
                            tr!("history.col.pid"),
                            tr!("history.col.lifetime"),
                            tr!("history.col.program"),
                        ] {
                            hd.col(|ui| {
                                ui.strong(t);
                            });
                        }
                    })
                    .body(|body| {
                        let ev = &h.lists.events;
                        body.rows(20.0, ev.len(), |mut row| {
                            let e = &ev[row.index()];
                            row.col(|ui| {
                                ui.monospace(fmt_ts(e.ts));
                            });
                            row.col(|ui| {
                                let tokens = theme::current(ui.ctx());
                                let (t, c) = if e.kind == "start" {
                                    (
                                        format!("{} {}", icons::PLAY, tr!("history.event.start")),
                                        tokens.ok,
                                    )
                                } else {
                                    (
                                        format!("{} {}", icons::STOP, tr!("history.event.end")),
                                        tokens.text_muted,
                                    )
                                };
                                ui.label(RichText::new(t).color(c));
                            });
                            row.col(|ui| {
                                ui.monospace(e.pid.to_string());
                            });
                            row.col(|ui| {
                                if e.kind == "exit" {
                                    ui.monospace(tr!("common.seconds", n = fmt_num(e.lifetime, 0)));
                                }
                            });
                            row.col(|ui| {
                                ui.label(&e.name);
                            });
                        });
                    });
            }
            SubTab::Anomalies => {
                TableBuilder::new(ui)
                    .striped(true)
                    .resizable(true)
                    .column(Column::initial(130.0))
                    .column(Column::initial(80.0))
                    .column(Column::initial(190.0))
                    .column(Column::initial(70.0))
                    .column(Column::initial(150.0))
                    .column(Column::initial(150.0))
                    .column(Column::remainder().clip(true))
                    .header(20.0, |mut hd| {
                        for t in [
                            tr!("history.col.date"),
                            tr!("history.col.severity"),
                            tr!("history.col.anomaly"),
                            tr!("history.col.pid"),
                            tr!("history.col.program"),
                            "",
                            tr!("history.col.detail"),
                        ] {
                            hd.col(|ui| {
                                ui.strong(t);
                            });
                        }
                    })
                    .body(|body| {
                        let an = &h.lists.anomalies;
                        body.rows(20.0, an.len(), |mut row| {
                            let a = &an[row.index()];
                            row.col(|ui| {
                                ui.monospace(fmt_ts(a.ts));
                            });
                            row.col(|ui| {
                                ui.label(tr_dynamic(&a.severity).unwrap_or(&a.severity));
                            });
                            row.col(|ui| {
                                ui.label(tr_dynamic(&a.kind).unwrap_or(&a.kind));
                            });
                            row.col(|ui| {
                                ui.monospace(a.pid.to_string());
                            });
                            row.col(|ui| {
                                ui.label(&a.name);
                            });
                            row.col(|ui| {
                                let alert = alert_ref(a);
                                if explain_alert_button(ui, &alert) {
                                    explain = Some(alert);
                                }
                            });
                            row.col(|ui| {
                                ui.horizontal(|ui| {
                                    // An information alert that the triage lowered says why.
                                    if insights_on
                                        && triage::is_lowered_stored(&a.kind, &a.severity)
                                    {
                                        ui.label(
                                            RichText::new(tr!("insights.within_usual")).weak(),
                                        );
                                    }
                                    ui.label(&a.message);
                                });
                            });
                        });
                    });
            }
        }
        if let Some(name) = pick {
            h.selected_program = Some(name);
        }
    });
    if let Some(alert) = explain {
        app.ai.open(AiSubject::Alert(alert));
        app.tab = Tab::Ai;
    }
}
