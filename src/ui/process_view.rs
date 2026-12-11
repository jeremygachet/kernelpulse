//! "Processes" tabs (gauges, table, detail) and "Problems".

use std::collections::HashMap;

use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};

use super::widgets::{fmt_seconds_axis, meter, relative, time_plot, usage_color};
use super::{App, PendingAction, SortKey, Tab};
use crate::actions::{self, Action};
use crate::analyzer::Severity;
use crate::collector::Shared;
use crate::model::{Pid, ProcInfo, ProcState, fmt_bytes, fmt_duration, fmt_rate};

pub fn severity_color(s: Severity) -> Color32 {
    match s {
        Severity::Info => Color32::from_rgb(110, 160, 220),
        Severity::Warning => Color32::from_rgb(230, 170, 50),
        Severity::Critical => Color32::from_rgb(230, 80, 70),
    }
}

fn header_meters(ui: &mut egui::Ui, g: &Shared) {
    let s = &g.snapshot.system;
    let cores = s.per_core.len().max(1);
    let cols = if cores > 16 {
        4
    } else if cores > 4 {
        2
    } else {
        1
    };
    let avail = ui.available_width();
    ui.horizontal_top(|ui| {
        // CPU cores (in 1 to 4 columns, like htop).
        let core_w = ((avail * 0.55) / cols as f32 - 60.0).max(80.0);
        let cores_height = ui
            .vertical(|ui| {
                egui::Grid::new("cores")
                    .num_columns(cols)
                    .spacing([8.0, 2.0])
                    .show(ui, |ui| {
                        let rows = cores.div_ceil(cols);
                        for r in 0..rows {
                            for c in 0..cols {
                                let i = c * rows + r;
                                if let Some(u) = s.per_core.get(i) {
                                    meter(
                                        ui,
                                        &format!("{i}"),
                                        u / 100.0,
                                        format!("{u:5.1}%"),
                                        core_w,
                                    );
                                }
                            }
                            ui.end_row();
                        }
                    });
            })
            .response
            .rect
            .height();
        // A plain `ui.separator()` would stretch over the whole height left in the panel.
        let (sep, _) = ui.allocate_exact_size(egui::vec2(12.0, cores_height), egui::Sense::hover());
        ui.painter().vline(
            sep.center().x,
            sep.y_range(),
            ui.visuals().widgets.noninteractive.bg_stroke,
        );
        ui.vertical(|ui| {
            let w = (avail * 0.30).max(160.0);
            meter(
                ui,
                "CPU",
                s.cpu_total / 100.0,
                format!("{:.1}%", s.cpu_total),
                w,
            );
            let mf = if s.mem_total > 0 {
                s.mem_used as f32 / s.mem_total as f32
            } else {
                0.0
            };
            meter(
                ui,
                "Mem",
                mf,
                format!("{} / {}", fmt_bytes(s.mem_used), fmt_bytes(s.mem_total)),
                w,
            );
            let sf = if s.swap_total > 0 {
                s.swap_used as f32 / s.swap_total as f32
            } else {
                0.0
            };
            meter(
                ui,
                "Swp",
                sf,
                format!("{} / {}", fmt_bytes(s.swap_used), fmt_bytes(s.swap_total)),
                w,
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Tâches : {} ({} thr), {} en cours   Charge : {:.2} {:.2} {:.2}   Uptime : {}",
                    s.proc_count,
                    s.thread_count,
                    s.running_count,
                    s.load[0],
                    s.load[1],
                    s.load[2],
                    fmt_duration(s.uptime)
                ))
                .monospace(),
            );
            ui.label(RichText::new(format!("{} — {}", s.host_name, s.os_name)).weak());
        });
    });
    let now = s.ts;
    let cpu: Vec<[f64; 2]> = g
        .history
        .system
        .iter()
        .map(|x| [x.ts - now, x.cpu as f64])
        .collect();
    let mem: Vec<[f64; 2]> = g
        .history
        .system
        .iter()
        .map(|x| {
            [
                x.ts - now,
                if s.mem_total > 0 {
                    x.mem_used as f64 * 100.0 / s.mem_total as f64
                } else {
                    0.0
                },
            ]
        })
        .collect();
    time_plot(
        ui,
        "sys_plot",
        90.0,
        vec![
            ("CPU %", cpu, Color32::from_rgb(90, 170, 240)),
            ("Mémoire %", mem, Color32::from_rgb(200, 120, 220)),
        ],
        Some(100.0),
        fmt_seconds_axis,
        |v| format!("{v:.0}%"),
    );
}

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

fn process_table(app: &mut App, ui: &mut egui::Ui, g: &Shared) {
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
        ("NI", Some(SortKey::Priority)),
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
                    ui.monospace(p.nice.map(|n| n.to_string()).unwrap_or_default());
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

fn details_panel(app: &mut App, ui: &mut egui::Ui, g: &Shared, pid: Pid) {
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

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let shared = app.collector.shared.clone();
    let Ok(g) = shared.lock() else { return };

    let meters = egui::Panel::top("meters").resizable(false).show(ui, |ui| {
        header_meters(ui, &g);
        ui.add_space(2.0);
    });
    super::store_meters_panel_height(ui.ctx(), meters.response.rect.height());

    if let Some(pid) = app.selected {
        egui::Panel::right("details")
            .default_size(420.0)
            .resizable(true)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| details_panel(app, ui, &g, pid));
            });
    }

    egui::CentralPanel::default().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label("🔎");
            let r = ui.add(
                egui::TextEdit::singleline(&mut app.filter)
                    .hint_text("Filtrer : nom, PID, commande, utilisateur (F3)")
                    .desired_width(320.0),
            );
            if app.focus_filter {
                r.request_focus();
                app.focus_filter = false;
            }
            if !app.filter.is_empty() && ui.button("✖").clicked() {
                app.filter.clear();
            }
            ui.separator();
            ui.checkbox(&mut app.tree, "Arborescence (F5)");
            ui.label(RichText::new(format!("{} processus", g.snapshot.processes.len())).weak());
        });
        ui.separator();
        process_table(app, ui, &g);
    });
}

pub fn show_problems(app: &mut App, ui: &mut egui::Ui) {
    let shared = app.collector.shared.clone();
    let Ok(g) = shared.lock() else { return };
    let mut goto: Option<Pid> = None;
    let mut analyze: Option<Pid> = None;
    egui::CentralPanel::default().show(ui, |ui| {
        ui.heading("Processus problématiques (détection en temps réel)");
        ui.label(RichText::new("Règles : CPU soutenu, mémoire excessive, fuite mémoire (régression linéaire), zombie, blocage I/O, tempête d'I/O, boucle de crash, explosion d'enfants. Seuils réglables dans Paramètres.").weak());
        ui.separator();
        if g.analyzer.active.is_empty() {
            ui.label(RichText::new("✔ Aucune anomalie active.").color(Color32::from_rgb(90, 190, 100)).size(16.0));
            return;
        }
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .column(Column::initial(80.0))
            .column(Column::initial(200.0))
            .column(Column::initial(70.0))
            .column(Column::initial(160.0))
            .column(Column::initial(90.0))
            .column(Column::remainder().clip(true))
            .column(Column::initial(150.0))
            .header(20.0, |mut h| {
                for t in ["Gravité", "Anomalie", "PID", "Programme", "Depuis", "Détail", ""] {
                    h.col(|ui| {
                        ui.strong(t);
                    });
                }
            })
            .body(|mut body| {
                let now = g.snapshot.system.ts;
                for a in &g.analyzer.active {
                    body.row(22.0, |mut row| {
                        row.col(|ui| {
                            ui.label(RichText::new(a.severity.label()).color(severity_color(a.severity)).strong());
                        });
                        row.col(|ui| {
                            ui.label(a.kind.label());
                        });
                        row.col(|ui| {
                            ui.monospace(if a.pid == 0 { "—".into() } else { a.pid.to_string() });
                        });
                        row.col(|ui| {
                            ui.label(&a.name);
                        });
                        row.col(|ui| {
                            ui.monospace(fmt_duration((now - a.since).max(0.0) as u64));
                        });
                        row.col(|ui| {
                            ui.label(&a.message);
                        });
                        row.col(|ui| {
                            if a.pid != 0 {
                                if ui.small_button("Voir").clicked() {
                                    goto = Some(a.pid);
                                }
                                if ui.small_button("Analyser (IA)").clicked() {
                                    analyze = Some(a.pid);
                                }
                            }
                        });
                    });
                }
            });
    });
    drop(g);
    if let Some(pid) = goto {
        app.selected = Some(pid);
        app.filter.clear();
        app.tab = Tab::Processes;
    }
    if let Some(pid) = analyze {
        app.ai.target = Some(pid);
        app.ai.reset_for_target();
        app.tab = Tab::Ai;
    }
}
