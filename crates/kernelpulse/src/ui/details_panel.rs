//! Details panel of the selected process: identity, metrics, graphs, actions.

use eframe::egui::{self, RichText};

use super::columns::ColumnId;
use super::help::{HelpTopic, TableTopic, help_icon};
use super::live::Shared;
use super::theme::{self, Level, Series};
use super::widgets::{
    fmt_bytes, fmt_duration, fmt_num, fmt_rate, fmt_seconds_axis, relative, time_plot,
};
use super::{App, PendingAction, Tab, icons};
use crate::tr;
use kernelpulse_ai::subject::AiSubject;
use kernelpulse_core::actions::{self, Action, ProcTarget, Scope};
use kernelpulse_core::model::Pid;

pub fn show(app: &mut App, ui: &mut egui::Ui, g: &Shared, pid: Pid) {
    let Some(p) = g.snapshot.processes.iter().find(|p| p.pid == pid) else {
        ui.label(tr!("process.details.gone"));
        if ui.button(tr!("process.details.close")).clicked() {
            app.selected = None;
        }
        return;
    };
    ui.horizontal(|ui| {
        ui.heading(&p.name);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::icon_button(ui, icons::X, tr!("process.details.close_panel")).clicked() {
                app.selected = None;
            }
        });
    });
    egui::Grid::new("details")
        .num_columns(2)
        .striped(true)
        .show(ui, |ui| {
            let mut kv = |k: &str, v: String, topic: TableTopic| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(k).strong());
                    help_icon(ui, HelpTopic::Table(topic));
                });
                ui.add(egui::Label::new(v).wrap());
                ui.end_row();
            };
            kv(
                tr!("process.details.pids"),
                format!(
                    "{} / {}",
                    p.pid,
                    p.ppid.map(|x| x.to_string()).unwrap_or("—".into())
                ),
                TableTopic::DetailIds,
            );
            kv(
                tr!("process.details.user"),
                p.user.clone().unwrap_or("?".into()),
                TableTopic::Column(ColumnId::User),
            );
            kv(
                tr!("process.details.state"),
                format!("{} ({})", tr!(p.state.label_key()), p.state.letter()),
                TableTopic::Column(ColumnId::State),
            );
            kv(
                tr!("process.details.cpu"),
                tr!("common.percent", n = fmt_num(f64::from(p.cpu), 1)),
                TableTopic::Column(ColumnId::Cpu),
            );
            kv(
                tr!("process.details.memory"),
                tr!(
                    "process.details.memory_value",
                    rss = fmt_bytes(p.mem),
                    virt = fmt_bytes(p.vmem)
                ),
                TableTopic::DetailMemory,
            );
            if let Some(t) = p.threads {
                kv(
                    tr!("process.details.threads"),
                    t.to_string(),
                    TableTopic::Column(ColumnId::Threads),
                );
            }
            kv(
                tr!("process.details.disk"),
                tr!(
                    "process.details.disk_value",
                    read = fmt_rate(p.read_bps),
                    write = fmt_rate(p.write_bps)
                ),
                TableTopic::DetailDisk,
            );
            kv(
                tr!("process.details.started"),
                super::local_time::format_local(p.start_time as f64, "%Y-%m-%d %H:%M:%S"),
                TableTopic::DetailStarted,
            );
            kv(
                tr!("process.details.duration"),
                fmt_duration(p.run_time),
                TableTopic::DetailDuration,
            );
            kv(
                tr!("process.details.exe"),
                p.exe.clone().unwrap_or("?".into()),
                TableTopic::DetailExe,
            );
            kv(
                tr!("process.details.command"),
                p.command_line(),
                TableTopic::Column(ColumnId::Command),
            );
        });

    let anomalies: Vec<_> = g.analyzer.for_pid(pid).collect();
    if !anomalies.is_empty() {
        ui.add_space(4.0);
        let t = theme::current(ui.ctx());
        for a in anomalies {
            let level = Level::from(a.severity);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{} {} : {}",
                        level.icon(),
                        tr!(a.kind.label_key()),
                        a.message
                    ))
                    .color(level.color(&t)),
                );
                help_icon(ui, HelpTopic::Table(TableTopic::Anomaly(a.kind)));
            });
        }
    }

    if let Some(series) = g.history.series(pid) {
        let now = g.snapshot.system.ts;
        ui.add_space(4.0);
        ui.label(RichText::new(tr!("process.details.plot_cpu")).strong());
        time_plot(
            ui,
            "p_cpu",
            90.0,
            vec![(
                tr!("process.plot.cpu"),
                relative(series.cpu_points(), now),
                Series::Cpu,
            )],
            Some(100.0),
            fmt_seconds_axis,
            |v| format!("{v:.0}"),
        );
        ui.label(RichText::new(tr!("process.details.plot_rss")).strong());
        time_plot(
            ui,
            "p_mem",
            90.0,
            vec![(
                tr!("process.details.series_rss"),
                relative(series.mem_points(), now),
                Series::Memory,
            )],
            None,
            fmt_seconds_axis,
            |v| fmt_bytes(v.max(0.0) as u64),
        );
        let (r, w) = series.io_points();
        // One plot per direction: both are disk series, and a series is told apart by its
        // stroke, so two lines of the same series would be ambiguous.
        ui.label(RichText::new(tr!("process.details.plot_read")).strong());
        time_plot(
            ui,
            "p_io_read",
            70.0,
            vec![(
                tr!("process.details.series_read"),
                relative(r, now),
                Series::Disk,
            )],
            None,
            fmt_seconds_axis,
            |v| fmt_bytes(v.max(0.0) as u64),
        );
        ui.label(RichText::new(tr!("process.details.plot_write")).strong());
        time_plot(
            ui,
            "p_io_write",
            70.0,
            vec![(
                tr!("process.details.series_write"),
                relative(w, now),
                Series::Disk,
            )],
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
            if ui.button(tr!(a.label_key())).clicked() {
                app.pending = Some(PendingAction::from_proc(p, a, Scope::Single));
            }
        }
    });
    ui.horizontal(|ui| {
        let label = ui.label(tr!("process.details.nice"));
        ui.add(egui::Slider::new(&mut app.nice_value, -20..=19))
            .labelled_by(label.id);
        if ui.button(tr!("process.details.nice_apply")).clicked() {
            match actions::set_priority(&ProcTarget::from_proc(p), app.nice_value) {
                Ok(()) => app.notify(
                    tr!(
                        "process.details.nice_set",
                        pid = pid,
                        value = app.nice_value
                    ),
                    false,
                ),
                Err(e) => app.notify(super::confirm::error_text(&e), true),
            }
        }
    });
    ui.add_space(6.0);
    if ui
        .button(RichText::new(format!("{} {}", icons::SPARKLE, tr!("process.analyze"))).strong())
        .clicked()
    {
        app.ai.open(AiSubject::Process(pid));
        app.tab = Tab::Ai;
    }
}
