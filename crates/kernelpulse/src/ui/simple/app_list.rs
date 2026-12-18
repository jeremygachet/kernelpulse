//! Simple mode: list of the running applications. The processes are grouped by program name (the
//! same grouping as the "all instances" action), one row per application, heaviest first.

use std::collections::BTreeMap;

use eframe::egui::{self, RichText};

use super::super::confirm::destructive_button;
use super::super::icons;
use super::super::theme::{self, Level};
use super::super::widgets::fmt_num;
use super::app_card;
use super::list_layout::{ListColumn, ListLayout};
use crate::tr;
use kernelpulse_core::actions::ChildIndex;
use kernelpulse_core::config::Os;
use kernelpulse_core::identity::{AppIdentity, Signature};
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

/// Margin at both ends of a row.
const ROW_MARGIN: f32 = 8.0;
/// Text size of the interface at 100 % (the widths of the columns are given for it).
const BODY_SIZE: f32 = 13.0;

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

/// The columns of a list that takes the width left in `ui`, at the current text size.
pub fn layout_for(ui: &egui::Ui) -> ListLayout {
    let scale = egui::TextStyle::Body.resolve(ui.style()).size / BODY_SIZE;
    let bar = ui.spacing().scroll.allocated_width();
    ListLayout::new(ui.available_width() - bar - 2.0 * ROW_MARGIN, scale)
}

/// Draws one row: what was clicked, the name and/or the Kill button.
pub fn show_row(
    ui: &mut egui::Ui,
    layout: &ListLayout,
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
    let mut response = RowResponse::default();
    // The cells are drawn from left to right, so the tab order follows the visual order.
    for &(column, range) in layout.cells() {
        let mut cell = cell_ui(ui, rect, range, (&row.name, column));
        let ui = &mut cell;
        match column {
            ListColumn::App => response.clicked = app_cell(ui, identity),
            ListColumn::Processes => processes_cell(ui, row, layout.compact),
            ListColumn::Signature if layout.compact => {
                let (level, word) = app_card::signature_badge(&identity.signature);
                let tip = match identity.signature {
                    Signature::Verified { .. } => {
                        format!("{word}\n{}", tr!("safety.verified_tooltip"))
                    }
                    _ => word.to_string(),
                };
                badge_line(ui, |ui| icon_badge(ui, level, word)).on_hover_text(tip);
            }
            ListColumn::Signature => {
                badge_line(ui, |ui| app_card::verified_badge(ui, &identity.signature));
            }
            ListColumn::Impact => {
                let (level, word) = (row.impact.level(), tr!(row.impact.label_key()));
                if layout.compact {
                    badge_line(ui, |ui| icon_badge(ui, level, word)).on_hover_text(word);
                } else {
                    badge_line(ui, |ui| theme::badge(ui, level, word));
                }
            }
            ListColumn::Description => {
                if let Some(description) = &identity.description {
                    let text = RichText::new(description.get(lang)).weak();
                    ui.add(egui::Label::new(text).truncate());
                }
            }
            ListColumn::Actions => response.kill = kill_button(ui, row, identity),
        }
    }
    response
}

/// The part of a row that `range` gives to a cell. What does not fit in it is never painted over
/// its neighbours. `salt` keeps the identity of the widgets when the order of the rows changes.
fn cell_ui(
    ui: &mut egui::Ui,
    row: egui::Rect,
    range: egui::Rangef,
    salt: impl egui::AsIdSalt,
) -> egui::Ui {
    let left = row.min.x + ROW_MARGIN;
    let rect = egui::Rect::from_x_y_ranges(left + range.min..=left + range.max, row.y_range());
    let mut cell = ui.new_child(
        egui::UiBuilder::new()
            .scope_id(ui.scope_id().with(salt))
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    cell.shrink_clip_rect(rect);
    cell
}

/// Icon, name (a button: it selects the application) and publisher.
fn app_cell(ui: &mut egui::Ui, identity: &AppIdentity) -> bool {
    super::super::app_icon::show(
        ui,
        identity.icon_key.as_deref(),
        &identity.display_name,
        ICON_SIZE,
    );
    lines(ui, true, |ui| {
        let name = RichText::new(&identity.display_name).family(theme::semibold_family());
        let clicked = ui
            .add(egui::Button::new(name).frame(false).truncate())
            .clicked();
        let publisher = identity
            .publisher
            .clone()
            .unwrap_or_else(|| tr!("simple.apps.unknown_publisher").to_string());
        ui.add(egui::Label::new(RichText::new(publisher).weak().small()).truncate());
        clicked
    })
}

/// Number of processes, and how many of them are subprocesses.
fn processes_cell(ui: &mut egui::Ui, row: &AppRow, compact: bool) {
    let total = instances_text(row.total);
    let subprocesses = subprocesses_text(row.subprocesses);
    if compact {
        let tip = match &subprocesses {
            Some(text) => format!("{total}\n{text}"),
            None => total.clone(),
        };
        let label = ui.add(egui::Label::new(row.total.to_string()).truncate());
        name_label(&label, &total);
        label.on_hover_text(tip);
        return;
    }
    lines(ui, subprocesses.is_some(), |ui| {
        ui.add(egui::Label::new(total).truncate());
        if let Some(text) = subprocesses {
            ui.add(egui::Label::new(RichText::new(text).weak().small()).truncate());
        }
    });
}

fn kill_button(ui: &mut egui::Ui, row: &AppRow, identity: &AppIdentity) -> bool {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let response = destructive_button(ui, kill_button_text(), true);
        let enabled = ui.is_enabled();
        let label = kill_accessible_name(&identity.display_name, row.subprocesses);
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label.clone()));
        // The button was named after its icon and word: name it after what it stops instead.
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_label(label);
        });
        response.clicked()
    })
    .inner
}

/// One line of text, or two with the second one smaller, centred in the height of the row.
fn lines<R>(ui: &mut egui::Ui, two: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let small = ui.text_style_height(&egui::TextStyle::Small);
    let text = ui.text_style_height(&egui::TextStyle::Body) + if two { small } else { 0.0 };
    ui.vertical(|ui| {
        let spacing = ui.spacing_mut();
        spacing.item_spacing.y = 0.0;
        // As high as the text: the click target is the whole row.
        spacing.interact_size.y = small;
        spacing.button_padding.y = 0.0;
        ui.add_space(((ui.available_height() - text) / 2.0).max(0.0));
        add(ui)
    })
    .inner
}

/// Room for a badge in the middle of the row: its frame would fill the whole height otherwise.
fn badge_line<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let height = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
    let cell = ui.max_rect();
    let rect = egui::Rect::from_center_size(cell.center(), egui::vec2(cell.width(), height));
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), add)
        .inner
}

/// A badge reduced to its icon. The word goes to the screen reader; the caller adds the tooltip.
fn icon_badge(ui: &mut egui::Ui, level: Level, word: &str) -> egui::Response {
    let t = theme::current(ui.ctx());
    let icon = RichText::new(level.icon()).color(level.color(&t));
    let label = egui::Frame::new()
        .fill(level.bg(&t))
        .corner_radius(theme::RADIUS_CONTROL)
        .inner_margin(egui::Margin::symmetric(4, 2))
        .show(ui, |ui| ui.add(egui::Label::new(icon).extend()))
        .inner;
    name_label(&label, word);
    label
}

/// Makes the screen reader say `name` instead of the text drawn by `label`.
fn name_label(label: &egui::Response, name: &str) {
    // The name of a text is its value.
    label.ctx.accesskit_node_builder(label.id, |node| {
        node.set_value(name);
    });
}
