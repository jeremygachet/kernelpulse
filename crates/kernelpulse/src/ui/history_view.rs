//! "History" tab: persisted data (SQLite).

use std::path::Path;
use std::time::Instant;

use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};

use super::theme::{self, Level, Series};
use super::widgets::{fmt_bytes, fmt_num};
use super::widgets::{fmt_minutes_axis, time_plot};
use super::{App, icons};
use crate::i18n::tr_dynamic;
use crate::tr;
use kernelpulse_core::history::store::{Store, StoredAnomaly, StoredEvent, TopConsumer};
use kernelpulse_core::model::now_ts;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Hour,
    SixHours,
    Day,
    Week,
}

impl Period {
    fn secs(self) -> f64 {
        match self {
            Period::Hour => 3600.0,
            Period::SixHours => 6.0 * 3600.0,
            Period::Day => 86_400.0,
            Period::Week => 7.0 * 86_400.0,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Period::Hour => tr!("history.period.hour"),
            Period::SixHours => tr!("history.period.six_hours"),
            Period::Day => tr!("history.period.day"),
            Period::Week => tr!("history.period.week"),
        }
    }
}

/// (timestamp, CPU %, memory) aggregated by interval.
type Curve = Vec<(f64, f64, f64)>;

#[derive(Default)]
struct Data {
    top: Vec<TopConsumer>,
    curve: Curve,
    events: Vec<StoredEvent>,
    anomalies: Vec<StoredAnomaly>,
    program: Option<(String, Curve)>,
}

pub struct HistoryUi {
    period: Period,
    /// Read-only connection, kept while it works.
    store: Option<Store>,
    /// Why the last opening failed. Never cached: every reload tries again.
    open_error: Option<String>,
    data: Data,
    loaded_at: Option<Instant>,
    selected_program: Option<String>,
    sub: SubTab,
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
            period: Period::Hour,
            store: None,
            open_error: None,
            data: Data::default(),
            loaded_at: None,
            selected_program: None,
            sub: SubTab::Consumers,
        }
    }
}

impl HistoryUi {
    fn reload(&mut self, db_path: &Path) {
        // Retried at every reload, so the tab recovers as soon as the database can be read. The
        // interface never writes: the collector creates and migrates the database.
        if self.store.is_none() {
            if !db_path.exists() {
                // Nothing recorded yet: an empty history, not an error.
                self.open_error = None;
                self.data = Data::default();
                self.loaded_at = Some(Instant::now());
                return;
            }
            match Store::open_read_only(db_path) {
                Ok(store) => {
                    self.open_error = None;
                    self.store = Some(store);
                }
                Err(e) => {
                    self.open_error = Some(format!("{e:#}"));
                    self.data = Data::default();
                    // The next automatic attempt is in 15 s, not at the next frame.
                    self.loaded_at = Some(Instant::now());
                    return;
                }
            }
        }
        let Some(store) = &self.store else { return };
        let now = now_ts();
        let since = now - self.period.secs();
        let mut d = Data {
            top: store.top_consumers(since, 60).unwrap_or_default(),
            curve: store.system_curve(since, now, 300).unwrap_or_default(),
            events: store.recent_events(since, 500).unwrap_or_default(),
            anomalies: store.recent_anomalies(since, 500).unwrap_or_default(),
            program: None,
        };
        if let Some(name) = &self.selected_program {
            d.program = Some((
                name.clone(),
                store.program_curve(name, since, 200).unwrap_or_default(),
            ));
        }
        self.data = d;
        self.loaded_at = Some(Instant::now());
    }
}

fn fmt_ts(ts: f64) -> String {
    chrono::DateTime::from_timestamp(ts as i64, 0)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%d/%m %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let mem_total = app
        .collector
        .shared
        .lock()
        .map(|g| g.snapshot.system.mem_total)
        .unwrap_or(0);
    let db_path = app.db_path.clone();
    let h = &mut app.history;
    // Automatic reload every 15 s.
    if h.loaded_at.is_none_or(|t| t.elapsed().as_secs() >= 15) {
        h.reload(&db_path);
    }

    egui::CentralPanel::default().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.heading(tr!("history.title"));
            ui.separator();
            let before = h.period;
            for p in [Period::Hour, Period::SixHours, Period::Day, Period::Week] {
                ui.selectable_value(&mut h.period, p, p.label());
            }
            if ui
                .button(format!(
                    "{} {}",
                    icons::ARROWS_CLOCKWISE,
                    tr!("history.refresh")
                ))
                .clicked()
                || before != h.period
            {
                h.reload(&db_path);
            }
            ui.label(
                RichText::new(tr!("history.database", path = db_path.display()))
                    .weak()
                    .small(),
            );
        });
        if let Some(e) = &h.open_error {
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

        let now = now_ts();
        let cpu: Vec<[f64; 2]> = h
            .data
            .curve
            .iter()
            .map(|(t, c, _)| [(t - now) / 60.0, *c])
            .collect();
        let mem: Vec<[f64; 2]> = h
            .data
            .curve
            .iter()
            .map(|(t, _, m)| {
                [
                    (t - now) / 60.0,
                    if mem_total > 0 {
                        m * 100.0 / mem_total as f64
                    } else {
                        0.0
                    },
                ]
            })
            .collect();
        ui.label(RichText::new(tr!("history.system_plot")).strong());
        time_plot(
            ui,
            "hist_sys",
            140.0,
            vec![
                (tr!("process.plot.cpu"), cpu, Series::Cpu),
                (tr!("process.plot.memory"), mem, Series::Memory),
            ],
            Some(100.0),
            fmt_minutes_axis,
            |v| format!("{v:.0}%"),
        );

        let mut close_program = false;
        if let Some((name, curve)) = &h.data.program {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("history.program_title", name = name)).strong());
                close_program =
                    theme::icon_button(ui, icons::X, tr!("history.close_program")).clicked();
            });
            let cpu: Vec<[f64; 2]> = curve
                .iter()
                .map(|(t, c, _)| [(t - now) / 60.0, *c])
                .collect();
            let mem: Vec<[f64; 2]> = curve
                .iter()
                .map(|(t, _, m)| [(t - now) / 60.0, *m])
                .collect();
            ui.columns(2, |cols| {
                time_plot(
                    &mut cols[0],
                    "hist_prog_cpu",
                    110.0,
                    vec![(tr!("process.plot.cpu"), cpu, Series::Cpu)],
                    None,
                    fmt_minutes_axis,
                    |v| format!("{v:.0}%"),
                );
                time_plot(
                    &mut cols[1],
                    "hist_prog_mem",
                    110.0,
                    vec![(tr!("history.series.memory"), mem, Series::Memory)],
                    None,
                    fmt_minutes_axis,
                    |v| fmt_bytes(v.max(0.0) as u64),
                );
            });
        }
        if close_program {
            h.selected_program = None;
            h.data.program = None;
        }

        ui.separator();
        ui.horizontal(|ui| {
            ui.selectable_value(&mut h.sub, SubTab::Consumers, tr!("history.sub.consumers"));
            ui.selectable_value(
                &mut h.sub,
                SubTab::Events,
                tr!("history.sub.events", n = h.data.events.len()),
            );
            ui.selectable_value(
                &mut h.sub,
                SubTab::Anomalies,
                tr!("history.sub.anomalies", n = h.data.anomalies.len()),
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
                        let top = &h.data.top;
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
                        let ev = &h.data.events;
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
                    .column(Column::remainder().clip(true))
                    .header(20.0, |mut hd| {
                        for t in [
                            tr!("history.col.date"),
                            tr!("history.col.severity"),
                            tr!("history.col.anomaly"),
                            tr!("history.col.pid"),
                            tr!("history.col.program"),
                            tr!("history.col.detail"),
                        ] {
                            hd.col(|ui| {
                                ui.strong(t);
                            });
                        }
                    })
                    .body(|body| {
                        let an = &h.data.anomalies;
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
                                ui.label(&a.message);
                            });
                        });
                    });
            }
        }
        if let Some(name) = pick {
            h.selected_program = Some(name);
            h.reload(&db_path);
        }
    });
}
