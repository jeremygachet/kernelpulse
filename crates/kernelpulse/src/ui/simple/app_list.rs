//! Simple mode: list of the running applications. The processes are grouped by program name (the
//! same grouping as the "all instances" action), one row per application, heaviest first.

use std::collections::BTreeMap;

use eframe::egui::{self, RichText};

use super::super::confirm::destructive_button;
use super::super::icons;
use super::super::theme::{self, Level};
use super::super::widgets::fmt_num;
use super::app_card;
use crate::tr;
use kernelpulse_core::actions::ChildIndex;
use kernelpulse_core::config::Os;
use kernelpulse_core::identity::AppIdentity;
use kernelpulse_core::model::{Pid, ProcInfo, SystemStats};

/// Height of one row of the list (design guide: 44 px in simple mode).
pub const ROW_HEIGHT: f32 = theme::ROW_SIMPLE;
/// Size of the icon of a row.
const ICON_SIZE: f32 = 28.0;

/// CPU share of the machine (%) from which an application weighs a lot / somewhat.
pub(crate) const CPU_HIGH: f32 = 25.0;
pub(crate) const CPU_MEDIUM: f32 = 5.0;
/// Share of the RAM (%) from which an application weighs a lot / somewhat.
pub(crate) const MEM_HIGH: f32 = 10.0;
pub(crate) const MEM_MEDIUM: f32 = 3.0;

/// How much an application weighs on the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Impact {
    Low,
    Medium,
    High,
}

impl Impact {
    /// Impact of an application using `cpu_pct` % of the whole machine's CPU and `mem_pct` % of
    /// its RAM: high from 25 % / 10 %, medium from 5 % / 3 %, low otherwise.
    pub fn classify(cpu_pct: f32, mem_pct: f32) -> Self {
        if cpu_pct >= CPU_HIGH || mem_pct >= MEM_HIGH {
            Impact::High
        } else if cpu_pct >= CPU_MEDIUM || mem_pct >= MEM_MEDIUM {
            Impact::Medium
        } else {
            Impact::Low
        }
    }

    /// The level (icon and colour) the impact is shown with, next to its word.
    pub fn level(self) -> Level {
        match self {
            Impact::Low => Level::Ok,
            Impact::Medium => Level::Warn,
            Impact::High => Level::Crit,
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Impact::Low => "simple.impact.low",
            Impact::Medium => "simple.impact.medium",
            Impact::High => "simple.impact.high",
        }
    }
}

/// One application: every running process of the same program.
#[derive(Debug, Clone, PartialEq)]
pub struct AppRow {
    /// Name of the program (the process name shared by its instances).
    pub name: String,
    pub instances: usize,
    /// Processes the program is made of: its instances and all their descendants (of any name),
    /// each counted once. The confirmation window counts the same way.
    pub total: usize,
    /// `total` minus the instances.
    pub subprocesses: usize,
    pub pids: Vec<Pid>,
    /// The instance the actions and the identity are taken from: the oldest PID.
    pub rep_pid: Pid,
    pub rep_start_time: u64,
    /// Executable of the program, when one of its processes tells it and they all run the same
    /// file. `None` when the instances run different files: no single identity can speak for
    /// them (a look-alike must not borrow the signature of the genuine program).
    pub exe: Option<String>,
    /// The instances run from different files (see [`AppRow::exe`]).
    pub mixed_exe: bool,
    /// CPU used, in % of the whole machine.
    pub cpu_pct: f32,
    pub mem_bytes: u64,
    /// Memory used, in % of the RAM.
    pub mem_pct: f32,
    pub impact: Impact,
}

/// The applications behind `procs`, the ones that weigh most first.
///
/// `own_pid` is the interface's own PID: it and the collector are left out of the counts, as in
/// the confirmation, so a row and its confirmation never show two different numbers.
pub fn build_rows(procs: &[ProcInfo], system: &SystemStats, own_pid: u32) -> Vec<AppRow> {
    let cores = system.per_core.len().max(1) as f32;
    // The parent -> children map is built once for the whole list, not once per program.
    let index = ChildIndex::new(procs);
    let mut groups: BTreeMap<&str, Vec<&ProcInfo>> = BTreeMap::new();
    for p in procs {
        groups.entry(p.name.as_str()).or_default().push(p);
    }
    let mut rows: Vec<AppRow> = groups
        .into_iter()
        .map(|(name, members)| {
            let rep = members.iter().min_by_key(|p| p.pid).expect("a member");
            let cpu_pct = members.iter().map(|p| p.cpu).sum::<f32>() / cores;
            let mem_bytes: u64 = members.iter().map(|p| p.mem).sum();
            let mem_pct = if system.mem_total > 0 {
                (mem_bytes as f64 * 100.0 / system.mem_total as f64) as f32
            } else {
                0.0
            };
            let mut exes: Vec<&str> = members.iter().filter_map(|p| p.exe.as_deref()).collect();
            exes.sort_unstable();
            exes.dedup();
            let mixed_exe = exes.len() > 1;
            let total = index
                .group_tree_foreign(name, procs, Os::current(), own_pid)
                .len();
            AppRow {
                name: name.to_string(),
                instances: members.len(),
                total,
                subprocesses: total.saturating_sub(members.len()),
                pids: members.iter().map(|p| p.pid).collect(),
                rep_pid: rep.pid,
                rep_start_time: rep.start_time,
                exe: if mixed_exe {
                    None
                } else {
                    exes.first().map(|e| (*e).to_string())
                },
                mixed_exe,
                cpu_pct,
                mem_bytes,
                mem_pct,
                impact: Impact::classify(cpu_pct, mem_pct),
            }
        })
        .collect();
    rows.sort_by(|a, b| {
        b.impact
            .cmp(&a.impact)
            .then(b.cpu_pct.total_cmp(&a.cpu_pct))
            .then(b.mem_bytes.cmp(&a.mem_bytes))
            .then_with(|| a.name.cmp(&b.name))
    });
    rows
}

/// "1 process" / "3 processes".
pub fn instances_text(n: usize) -> String {
    if n == 1 {
        tr!("simple.apps.instances_one").to_string()
    } else {
        tr!("simple.apps.instances_other", n = n)
    }
}

/// "including 1 subprocess" / "including 5 subprocesses" (nothing to say for 0).
pub fn subprocesses_text(n: usize) -> Option<String> {
    match n {
        0 => None,
        1 => Some(tr!("simple.apps.including_one").to_string()),
        n => Some(tr!("simple.apps.including_other", n = n)),
    }
}

/// Visible text of the Kill button of a row: the icon and the word, never the colour alone.
pub fn kill_button_text() -> String {
    format!("{} {}", icons::SKULL, tr!("common.verb.kill"))
}

/// Accessible name of the Kill button: what it stops, with the counts.
pub fn kill_accessible_name(name: &str, subprocesses: usize) -> String {
    match subprocesses {
        0 => tr!("simple.apps.kill_label_none", name = name),
        1 => tr!("simple.apps.kill_label_one", name = name),
        n => tr!("simple.apps.kill_label_other", name = name, n = n),
    }
}

/// Width reserved at the right of a row for its Kill button.
const KILL_WIDTH: f32 = 96.0;

/// What the user did on a row.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RowResponse {
    /// The name was clicked (the application gets selected).
    pub clicked: bool,
    /// The Kill button was clicked (a confirmation follows).
    pub kill: bool,
}

/// Share of the machine, in the language of the interface.
pub fn percent_text(v: f32) -> String {
    tr!("common.percent", n = fmt_num(f64::from(v), 1))
}

/// Draws one row: what was clicked, the name and/or the Kill button.
pub fn show_row(
    ui: &mut egui::Ui,
    row: &AppRow,
    identity: &AppIdentity,
    lang: kernelpulse_core::lang::Lang,
    selected: bool,
) -> RowResponse {
    let t = theme::current(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), ROW_HEIGHT),
        egui::Sense::hover(),
    );
    if selected {
        ui.painter().rect_filled(rect, 0.0, t.selection);
        let bar = egui::Rect::from_min_size(
            rect.min,
            egui::vec2(theme::SELECTION_BAR_WIDTH, rect.height()),
        );
        ui.painter().rect_filled(bar, 0.0, t.accent);
    }
    let mut clicked = false;
    let inner = rect.shrink2(egui::vec2(8.0, 0.0));
    let content = egui::Rect::from_min_max(
        inner.min,
        egui::pos2(
            (inner.max.x - KILL_WIDTH - 8.0).max(inner.min.x),
            inner.max.y,
        ),
    );
    let builder = egui::UiBuilder::new()
        .max_rect(content)
        .layout(egui::Layout::left_to_right(egui::Align::Center));
    ui.scope_builder(builder, |ui| {
        super::super::app_icon::show(
            ui,
            identity.icon_key.as_deref(),
            &identity.display_name,
            ICON_SIZE,
        );
        column(ui, rect.min.y, 200.0, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let name = RichText::new(&identity.display_name).family(theme::semibold_family());
                clicked = ui
                    .add(egui::Button::new(name).frame(false).truncate())
                    .clicked();
                let publisher = identity
                    .publisher
                    .clone()
                    .unwrap_or_else(|| tr!("simple.apps.unknown_publisher").to_string());
                ui.add(egui::Label::new(RichText::new(publisher).weak().small()).truncate());
            });
        });
        column(ui, rect.min.y, 170.0, |ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(instances_text(row.total));
                if let Some(text) = subprocesses_text(row.subprocesses) {
                    ui.add(egui::Label::new(RichText::new(text).weak().small()).truncate());
                }
            });
        });
        column(ui, rect.min.y, 130.0, |ui| {
            app_card::verified_badge(ui, &identity.signature);
        });
        column(ui, rect.min.y, 100.0, |ui| {
            theme::badge(ui, row.impact.level(), tr!(row.impact.label_key()));
        });
        if let Some(description) = &identity.description {
            ui.add(egui::Label::new(RichText::new(description.get(lang)).weak()).truncate());
        }
    });
    // Last, so that the tab order follows the visual order (name first, Kill at the right end).
    let button_rect = egui::Rect::from_min_max(
        egui::pos2(inner.max.x - KILL_WIDTH, rect.min.y),
        egui::pos2(inner.max.x, rect.max.y),
    );
    let mut kill = false;
    let builder = egui::UiBuilder::new()
        .max_rect(button_rect)
        .layout(egui::Layout::right_to_left(egui::Align::Center));
    ui.scope_builder(builder, |ui| {
        let response = destructive_button(ui, kill_button_text(), true);
        let enabled = ui.is_enabled();
        let label = kill_accessible_name(&identity.display_name, row.subprocesses);
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label.clone()));
        // The button was named after its icon and word: name it after what it stops instead.
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_label(label.clone());
        });
        kill = response.clicked();
    });
    RowResponse { clicked, kill }
}

/// A fixed-width cell of a row.
fn column(ui: &mut egui::Ui, top: f32, width: f32, add: impl FnOnce(&mut egui::Ui)) {
    let rect = egui::Rect::from_min_size(
        egui::pos2(ui.next_widget_position().x, top),
        egui::vec2(width, ROW_HEIGHT),
    );
    let builder = egui::UiBuilder::new()
        .max_rect(rect)
        .layout(egui::Layout::left_to_right(egui::Align::Center));
    ui.scope_builder(builder, |ui| {
        // The cell takes its whole width, whatever it holds: the next one starts after it.
        ui.set_min_size(rect.size());
        add(ui);
    });
}
