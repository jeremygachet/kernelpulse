//! Process table: sorting, filtering, tree layout, and the rows with their context menu.

use std::collections::HashMap;

use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};

use super::live::Shared;
use super::process_view::severity_color;
use super::widgets::usage_color;
use super::{App, PendingAction, SortKey, Tab};
use kernelpulse_core::actions::{self, Action};
use kernelpulse_core::analyzer::Severity;
use kernelpulse_core::model::{Pid, ProcInfo, ProcState, fmt_bytes, fmt_duration, fmt_rate};

fn compare(a: &ProcInfo, b: &ProcInfo, key: SortKey) -> std::cmp::Ordering {
    match key {
        SortKey::Pid => a.pid.cmp(&b.pid),
        SortKey::User => a.user.cmp(&b.user),
        SortKey::Priority => a.nice.cmp(&b.nice),
        SortKey::State => a.state.letter().cmp(b.state.letter()),
        SortKey::Cpu => a.cpu.total_cmp(&b.cpu),
        SortKey::Mem => a.mem.cmp(&b.mem),
        SortKey::Threads => a.threads.cmp(&b.threads),
        SortKey::Read => a.read_bps.total_cmp(&b.read_bps),
        SortKey::Write => a.write_bps.total_cmp(&b.write_bps),
        SortKey::Time => a.run_time.cmp(&b.run_time),
        SortKey::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
    }
    .then(a.pid.cmp(&b.pid))
}

/// Rows to display: (depth in the tree, process).
fn build_rows<'a>(app: &App, procs: &'a [ProcInfo]) -> Vec<(usize, &'a ProcInfo)> {
    let f = app.filter.to_lowercase();
    let matches = |p: &ProcInfo| {
        f.is_empty()
            || p.name.to_lowercase().contains(&f)
            || p.pid.to_string() == f
            || p.command_line().to_lowercase().contains(&f)
            || p.user
                .as_deref()
                .is_some_and(|u| u.to_lowercase().contains(&f))
    };
    let cmp = |a: &&ProcInfo, b: &&ProcInfo| {
        let o = compare(a, b, app.sort);
        if app.sort_desc { o.reverse() } else { o }
    };

    if !app.tree || !f.is_empty() {
        let mut v: Vec<&ProcInfo> = procs.iter().filter(|p| matches(p)).collect();
        v.sort_by(cmp);
        return v.into_iter().map(|p| (0, p)).collect();
    }

    // Tree view: roots = processes without a known parent.
    let pids: std::collections::HashSet<Pid> = procs.iter().map(|p| p.pid).collect();
    let mut children: HashMap<Pid, Vec<&ProcInfo>> = HashMap::new();
    let mut roots = Vec::new();
    for p in procs {
        match p.ppid {
            Some(pp) if pids.contains(&pp) && pp != p.pid => {
                children.entry(pp).or_default().push(p)
            }
            _ => roots.push(p),
        }
    }
    roots.sort_by(cmp);
    for v in children.values_mut() {
        v.sort_by(cmp);
    }
    let mut out = Vec::with_capacity(procs.len());
    let mut stack: Vec<(usize, &ProcInfo)> = roots.into_iter().rev().map(|p| (0, p)).collect();
    while let Some((d, p)) = stack.pop() {
        out.push((d, p));
        if let Some(c) = children.get(&p.pid) {
            for ch in c.iter().rev() {
                stack.push((d + 1, ch));
            }
        }
    }
    out
}

pub fn show(app: &mut App, ui: &mut egui::Ui, g: &Shared) {
    let rows = build_rows(app, &g.snapshot.processes);
    let anomalous: HashMap<Pid, Severity> =
        g.analyzer.active.iter().fold(HashMap::new(), |mut m, a| {
            let e = m.entry(a.pid).or_insert(a.severity);
            *e = (*e).max(a.severity);
            m
        });
    let ncores = g.snapshot.system.per_core.len().max(1) as f32;
    let row_h = 18.0;

    let headers: [(&str, Option<SortKey>); 12] = [
        ("PID", Some(SortKey::Pid)),
        ("Utilisateur", Some(SortKey::User)),
        // Sorting by priority is disabled until T17: the sampler no longer reads it for every process.
        ("NI", None),
        ("S", Some(SortKey::State)),
        ("CPU%", Some(SortKey::Cpu)),
        ("Mém", Some(SortKey::Mem)),
        ("Thr", Some(SortKey::Threads)),
        ("Lecture", Some(SortKey::Read)),
        ("Écriture", Some(SortKey::Write)),
        ("Durée", Some(SortKey::Time)),
        ("Nom", Some(SortKey::Name)),
        ("Commande", None),
    ];

    let mut clicked: Option<Pid> = None;
    let mut ctx_action: Option<PendingAction> = None;
    let mut analyze: Option<Pid> = None;

    TableBuilder::new(ui)
        .striped(true)
        .resizable(true)
        .sense(egui::Sense::click())
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .column(Column::initial(64.0).at_least(40.0))
        .column(Column::initial(90.0).at_least(40.0).clip(true))
        .column(Column::initial(32.0))
        .column(Column::initial(22.0))
        .column(Column::initial(56.0))
        .column(Column::initial(78.0))
        .column(Column::initial(40.0))
        .column(Column::initial(76.0))
        .column(Column::initial(76.0))
        .column(Column::initial(80.0))
        .column(Column::initial(170.0).clip(true))
        .column(Column::remainder().clip(true))
        .header(20.0, |mut h| {
            for (label, key) in headers {
                h.col(|ui| {
                    let Some(key) = key else {
                        ui.strong(label);
                        return;
                    };
                    let arrow = if app.sort == key {
                        if app.sort_desc { " ▼" } else { " ▲" }
                    } else {
                        ""
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(format!("{label}{arrow}")).strong())
                                .frame(false),
                        )
                        .clicked()
                    {
                        if app.sort == key {
                            app.sort_desc = !app.sort_desc;
                        } else {
                            app.sort = key;
                            app.sort_desc =
                                !matches!(key, SortKey::Pid | SortKey::Name | SortKey::User);
                        }
                    }
                });
            }
        })
        .body(|body| {
            body.rows(row_h, rows.len(), |mut row| {
                let (depth, p) = rows[row.index()];
                row.set_selected(app.selected == Some(p.pid));
                let sev = anomalous.get(&p.pid).copied();
                let name_color = sev.map(severity_color);
                row.col(|ui| {
                    ui.monospace(p.pid.to_string());
                });
                row.col(|ui| {
                    ui.label(p.user.as_deref().unwrap_or("?"));
                });
                row.col(|ui| {
                    // The sampler does not read the priority: read it for the displayed rows only.
                    let nice = p.nice.or_else(|| actions::get_priority(p.pid));
                    ui.monospace(nice.map(|n| n.to_string()).unwrap_or_default());
                });
                row.col(|ui| {
                    let c = match p.state {
                        ProcState::Running => Color32::from_rgb(90, 190, 100),
                        ProcState::Zombie | ProcState::DiskSleep => Color32::from_rgb(230, 80, 70),
                        ProcState::Stopped => Color32::from_rgb(230, 170, 50),
                        _ => ui.visuals().weak_text_color(),
                    };
                    ui.label(RichText::new(p.state.letter()).monospace().color(c))
                        .on_hover_text(p.state.label());
                });
                row.col(|ui| {
                    let frac = p.cpu / 100.0;
                    let rt = RichText::new(format!("{:5.1}", p.cpu)).monospace();
                    ui.label(if frac > 0.5 {
                        rt.color(usage_color(frac.min(1.0)))
                    } else {
                        rt
                    })
                    .on_hover_text(format!("{:.1} % de la capacité totale", p.cpu / ncores));
                });
                row.col(|ui| {
                    ui.monospace(fmt_bytes(p.mem));
                });
                row.col(|ui| {
                    ui.monospace(p.threads.map(|t| t.to_string()).unwrap_or_default());
                });
                row.col(|ui| {
                    ui.monospace(fmt_rate(p.read_bps));
                });
                row.col(|ui| {
                    ui.monospace(fmt_rate(p.write_bps));
                });
                row.col(|ui| {
                    ui.monospace(fmt_duration(p.run_time));
                });
                row.col(|ui| {
                    let prefix = if depth > 0 {
                        format!("{}└─ ", "  ".repeat(depth - 1))
                    } else {
                        String::new()
                    };
                    let mut rt = RichText::new(format!("{prefix}{}", p.name));
                    if let Some(c) = name_color {
                        rt = rt.color(c).strong();
                    }
                    ui.label(rt);
                });
                row.col(|ui| {
                    ui.label(RichText::new(p.command_line()).weak());
                });
                let resp = row.response();
                if resp.clicked() {
                    clicked = Some(p.pid);
                }
                resp.context_menu(|ui| {
                    ui.label(RichText::new(format!("{} ({})", p.name, p.pid)).strong());
                    ui.separator();
                    for a in Action::all() {
                        if ui.button(a.label()).clicked() {
                            ctx_action = Some(PendingAction {
                                pid: p.pid,
                                name: p.name.clone(),
                                action: *a,
                            });
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button("🔍 Analyser avec l'IA…").clicked() {
                        analyze = Some(p.pid);
                        ui.close();
                    }
                });
            });
        });

    if let Some(pid) = clicked {
        app.selected = if app.selected == Some(pid) {
            None
        } else {
            Some(pid)
        };
        app.nice_value = actions::get_priority(pid).unwrap_or(0);
    }
    if ctx_action.is_some() {
        app.pending = ctx_action;
    }
    if let Some(pid) = analyze {
        app.ai.target = Some(pid);
        app.ai.reset_for_target();
        app.tab = Tab::Ai;
    }
}
