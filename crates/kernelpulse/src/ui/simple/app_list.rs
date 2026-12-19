//! Simple mode: list of the running applications. The processes are grouped by program name (the
//! same grouping as the "all instances" action), one row per application, heaviest first unless
//! the user sorts by another column.

use std::collections::BTreeMap;

use eframe::egui::accesskit::SortDirection;
use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};

use super::super::confirm::destructive_button;
use super::super::icons;
use super::super::theme::{self, Level};
use super::super::widgets::fmt_num;
use super::access_icons::{self, RowAccess};
use super::app_card;
use super::list_layout::{ListColumn, ListLayout};
use super::preview::{self, Preview};
use super::row_menu::{self, RowAction};
use crate::tr;
use kernelpulse_core::actions::{ChildIndex, ProcTarget, is_own_process};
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
    /// Instances that closing the program reaches (`Scope::Group`): KernelPulse's own left out.
    pub closable: usize,
    pub pids: Vec<Pid>,
    /// PID and start time of each instance: a PID alone can belong to another process by the
    /// time an action reaches it.
    pub members: Vec<(Pid, u64)>,
    /// The instance the actions and the identity are taken from: the oldest PID.
    pub rep_pid: Pid,
    pub rep_start_time: u64,
    /// Executable of the program, when one of its processes tells it and they all run the same
    /// file. `None` when the instances run different files: no single identity can speak for
    /// them (a look-alike must not borrow the signature of the genuine program).
    pub exe: Option<String>,
    /// Every file the instances run from.
    pub exes: Vec<String>,
    /// The instances run from different files (see [`AppRow::exe`]).
    pub mixed_exe: bool,
    /// CPU used, in % of the whole machine.
    pub cpu_pct: f32,
    pub mem_bytes: u64,
    /// Memory used, in % of the RAM.
    pub mem_pct: f32,
    pub impact: Impact,
    /// Bytes read and written per second.
    pub disk_bps: f64,
    /// Network connections; `None` when they were not measured.
    pub connections: Option<u32>,
    /// Camera, microphone and location, in use or used lately (see [`access_icons::fill`]).
    pub accesses: Vec<RowAccess>,
    /// The last minutes (filled in from the history, see [`preview::fill`]).
    pub preview: Preview,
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
    let rows: Vec<AppRow> = groups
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
            let closable = members
                .iter()
                .filter(|p| !is_own_process(&ProcTarget::from_proc(p), Os::current(), own_pid))
                .count();
            AppRow {
                name: name.to_string(),
                instances: members.len(),
                total,
                closable,
                subprocesses: total.saturating_sub(members.len()),
                pids: members.iter().map(|p| p.pid).collect(),
                members: members.iter().map(|p| (p.pid, p.start_time)).collect(),
                rep_pid: rep.pid,
                rep_start_time: rep.start_time,
                exe: if mixed_exe {
                    None
                } else {
                    exes.first().map(|e| (*e).to_string())
                },
                exes: exes.iter().map(|e| (*e).to_string()).collect(),
                mixed_exe,
                cpu_pct,
                mem_bytes,
                mem_pct,
                impact: Impact::classify(cpu_pct, mem_pct),
                disk_bps: members.iter().map(|p| p.read_bps + p.write_bps).sum(),
                connections: None,
                accesses: Vec::new(),
                preview: Preview::default(),
            }
        })
        .collect();
    sort_rows(rows, ListSort::default(), |_| Default::default())
}

/// Key under which the order of the list is kept in the eframe storage.
const STORAGE_KEY: &str = "kernelpulse.simple_list";

/// The order of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListSort {
    pub column: ListColumn,
    pub desc: bool,
}

impl Default for ListSort {
    /// The applications that weigh most first.
    fn default() -> Self {
        Self {
            column: ListColumn::Impact,
            desc: true,
        }
    }
}

impl ListSort {
    /// The order after a click on the header of `column`: the other way round when it is already
    /// the sorted one, else the most useful way first (names from A, figures from the highest).
    fn clicked(self, column: ListColumn) -> Self {
        let first = Self { column, desc: true };
        Self {
            desc: if self.column == column {
                !self.desc
            } else {
                !first.by_identity()
            },
            ..first
        }
    }

    /// Whether the order depends on the identity of the programs (looked up in the background).
    pub fn by_identity(self) -> bool {
        matches!(self.column, ListColumn::App | ListColumn::Signature)
    }

    /// Reads the order from `storage`; anything missing or damaged gives the default.
    pub fn load(storage: &dyn eframe::Storage) -> Self {
        storage
            .get_string(STORAGE_KEY)
            .and_then(|text| serde_json::from_str::<Self>(&text).ok())
            .filter(|sort| header_key(sort.column).is_some_and(|(_, sortable)| sortable))
            .unwrap_or_default()
    }

    pub fn save(self, storage: &mut dyn eframe::Storage) {
        match serde_json::to_string(&self) {
            Ok(text) => storage.set_string(STORAGE_KEY, text),
            Err(e) => log::warn!("cannot save the order of the applications: {e}"),
        }
    }
}

/// Rank of a signature in the sort: the programs whose publisher is known first.
pub fn signature_rank(signature: &Signature) -> u8 {
    match signature {
        Signature::Verified { .. } => 0,
        Signature::Packaged { .. } => 1,
        Signature::Unsigned => 2,
        Signature::Unknown => 3,
    }
}

/// `rows` in the order of `sort`; equal rows are ordered by name, whatever the direction, in
/// lower case: the name a row is shown with when the order looks at the identities, else the
/// name of its program. `identity` gives that shown name and the rank of the signature; it is
/// only asked when the order needs it.
pub fn sort_rows(
    rows: Vec<AppRow>,
    sort: ListSort,
    mut identity: impl FnMut(&AppRow) -> (String, u8),
) -> Vec<AppRow> {
    let mut keyed: Vec<_> = rows
        .into_iter()
        .map(|row| {
            let (name, signature) = if sort.by_identity() {
                identity(&row)
            } else {
                (row.name.to_lowercase(), 0)
            };
            (name, signature, row)
        })
        .collect();
    keyed.sort_by(|(name_a, signature_a, a), (name_b, signature_b, b)| {
        let order = match sort.column {
            ListColumn::App => name_a.cmp(name_b),
            ListColumn::Signature => signature_a.cmp(signature_b),
            ListColumn::Processes => a.total.cmp(&b.total),
            ListColumn::Cpu => a.cpu_pct.total_cmp(&b.cpu_pct),
            ListColumn::Memory => a.mem_bytes.cmp(&b.mem_bytes),
            ListColumn::Disk => a.disk_bps.total_cmp(&b.disk_bps),
            ListColumn::Network => a.connections.cmp(&b.connections),
            ListColumn::Impact | ListColumn::Description | ListColumn::Actions => a
                .impact
                .cmp(&b.impact)
                .then(a.cpu_pct.total_cmp(&b.cpu_pct))
                .then(a.mem_bytes.cmp(&b.mem_bytes)),
        };
        let order = if sort.desc { order.reverse() } else { order };
        // What was not measured comes last in both directions.
        let unknown = |r: &AppRow| sort.column == ListColumn::Network && r.connections.is_none();
        unknown(a)
            .cmp(&unknown(b))
            .then(order)
            .then_with(|| name_a.cmp(name_b))
            .then_with(|| a.name.cmp(&b.name))
    });
    keyed.into_iter().map(|(_, _, row)| row).collect()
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

/// Smallest size of a click target (design guide: 32 px in simple mode).
const TARGET: f32 = 32.0;
/// Height of the row of headers.
const HEADER_HEIGHT: f32 = 32.0;
/// Margin at both ends of a row.
const ROW_MARGIN: f32 = 8.0;
/// Text size of the interface at 100 % (the widths of the columns are given for it).
const BODY_SIZE: f32 = 13.0;

/// Share of the machine, in the language of the interface.
pub fn percent_text(v: f32) -> String {
    tr!("common.percent", n = fmt_num(f64::from(v), 1))
}

/// The columns of a list that takes `width` (what its panel was given), at the current text
/// size.
pub fn layout_for(ui: &egui::Ui, width: f32) -> ListLayout {
    let scale = egui::TextStyle::Body.resolve(ui.style()).size / BODY_SIZE;
    let bar = ui.spacing().scroll.allocated_width();
    ListLayout::new(width - bar - 2.0 * ROW_MARGIN, scale)
}

/// Catalog key of the header of a column, and whether a click sorts by it.
fn header_key(column: ListColumn) -> Option<(&'static str, bool)> {
    match column {
        ListColumn::App => Some(("simple.apps.col.app", true)),
        ListColumn::Processes => Some(("simple.apps.col.processes", true)),
        ListColumn::Signature => Some(("simple.apps.col.signature", true)),
        ListColumn::Impact => Some(("simple.apps.col.impact", true)),
        ListColumn::Cpu => Some(("simple.apps.col.cpu", true)),
        ListColumn::Memory => Some(("simple.apps.col.memory", true)),
        ListColumn::Disk => Some(("simple.apps.col.disk", true)),
        ListColumn::Network => Some(("simple.apps.col.network", true)),
        ListColumn::Description => Some(("simple.apps.col.description", false)),
        ListColumn::Actions => None,
    }
}

/// Draws the headers, on the same columns as the rows. Returns the new order after a click.
///
/// `access_measured` tells whether the system keeps a record of the accesses: without one, a list
/// without icons must not read as "no access".
pub fn show_headers(
    ui: &mut egui::Ui,
    layout: &ListLayout,
    sort: ListSort,
    access_measured: bool,
) -> Option<ListSort> {
    let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width(), HEADER_HEIGHT));
    let border = theme::current(ui.ctx()).border;
    ui.painter()
        .hline(rect.x_range(), rect.max.y, egui::Stroke::new(1.0, border));
    let mut clicked = None;
    for &(column, range) in layout.cells() {
        let Some((key, sortable)) = header_key(column) else {
            continue;
        };
        let title = tr!(key);
        let mut cell = cell_ui(ui, rect, range, ("header", column));
        let ui = &mut cell;
        if !sortable {
            ui.add(egui::Label::new(RichText::new(title).small().strong()).truncate());
            continue;
        }
        // The reduced columns have no room for a word.
        let icon = match column {
            ListColumn::Processes => Some(icons::TREE_STRUCTURE),
            ListColumn::Signature => Some(icons::SHIELD_CHECK),
            ListColumn::Impact => Some(icons::HEARTBEAT),
            _ => None,
        }
        .filter(|_| layout.compact);
        // The column the list is sorted by has no room: the header of the application says it.
        let folded = match header_key(sort.column) {
            Some((key, true))
                if column == ListColumn::App && layout.range(sort.column).is_none() =>
            {
                Some(tr!(key))
            }
            _ => None,
        };
        let sorted = sort.column == column;
        let arrow = match (sorted || folded.is_some(), sort.desc) {
            (false, _) => "",
            (true, true) => icons::CARET_DOWN,
            (true, false) => icons::CARET_UP,
        };
        let name = match (folded, sorted, sort.desc) {
            (Some(by), _, true) => tr!("simple.apps.sorted_by_desc", column = title, by = by),
            (Some(by), _, false) => tr!("simple.apps.sorted_by_asc", column = title, by = by),
            (None, false, _) => title.to_string(),
            (None, true, true) => tr!("simple.apps.sorted_desc", column = title),
            (None, true, false) => tr!("simple.apps.sorted_asc", column = title),
        };
        let space = if icon.is_some() || arrow.is_empty() {
            ""
        } else {
            " "
        };
        let text = match folded {
            Some(by) => format!("{title}{space}{arrow} {by}"),
            None => format!("{}{space}{arrow}", icon.unwrap_or(title)),
        };
        ui.spacing_mut().button_padding.x = 0.0;
        // The click target is the whole column, the text stays at its left.
        let button = ui.add(
            egui::Button::new((RichText::new(text).small().strong(), egui::Atom::grow()))
                .frame(false)
                .truncate()
                .min_size(egui::vec2(range.span(), HEADER_HEIGHT)),
        );
        ui.ctx().accesskit_node_builder(button.id, |node| {
            node.set_label(name);
            // The sort direction is the one of the column the header names.
            if sorted {
                node.set_sort_direction(if sort.desc {
                    SortDirection::Descending
                } else {
                    SortDirection::Ascending
                });
            }
        });
        if button.clicked() {
            clicked = Some(sort.clicked(column));
        }
        if column == ListColumn::App {
            let note = if access_measured {
                tr!("simple.access.measured")
            } else {
                tr!("simple.access.not_measured")
            };
            ui.ctx().accesskit_node_builder(button.id, |node| {
                node.set_description(note);
            });
            button.on_hover_text(note);
        } else if icon.is_some() {
            button.on_hover_text(title);
        }
    }
    clicked
}

/// Draws one row. A click anywhere on it selects the application, a right click opens its menu.
pub fn show_row(
    ui: &mut egui::Ui,
    layout: &ListLayout,
    row: &AppRow,
    identity: &AppIdentity,
    lang: kernelpulse_core::lang::Lang,
    selected: bool,
) -> Option<RowAction> {
    let t = theme::current(ui.ctx());
    let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width(), ROW_HEIGHT));
    // Not focusable: the name, a button, is the stop of the keyboard on the row.
    let background = ui.interact(
        rect,
        ui.scope_id().with((&row.name, "row")),
        egui::Sense::CLICK,
    );
    if !selected && ui.rect_contains_pointer(rect) {
        ui.painter().rect_filled(rect, 0.0, t.surface_alt);
    }
    if selected {
        ui.painter().rect_filled(rect, 0.0, t.selection);
        let bar = egui::Rect::from_min_size(
            rect.min,
            egui::vec2(theme::SELECTION_BAR_WIDTH, rect.height()),
        );
        ui.painter().rect_filled(bar, 0.0, t.accent);
    }
    let mut action = None;
    let mut whole = background;
    // The cells are drawn from left to right, so the tab order follows the visual order.
    for &(column, range) in layout.cells() {
        let mut cell = cell_ui(ui, rect, range, (&row.name, column));
        let ui = &mut cell;
        match column {
            ListColumn::App => {
                let folded = folded_text(layout, row, identity, lang);
                whole = whole.union(app_cell(ui, row, identity, folded.as_deref()));
            }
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
            ListColumn::Cpu | ListColumn::Memory | ListColumn::Disk | ListColumn::Network => {
                if let Some((key, _)) = header_key(column) {
                    preview::cell(ui, row, column, tr!(key), lang, layout.curves);
                }
            }
            ListColumn::Actions => action = actions_cell(ui, row, identity),
        }
    }
    if whole.clicked() {
        action = Some(RowAction::Select);
    }
    whole.context_menu(|ui| {
        if let Some(chosen) = row_menu::show(ui, row, &identity.display_name) {
            action = Some(chosen);
        }
    });
    action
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
    // A text that can be selected would take the clicks meant for the row.
    cell.style_mut().interaction.selectable_labels = false;
    cell
}

/// What the columns that have no room would have said about `row`, one line each.
fn folded_text(
    layout: &ListLayout,
    row: &AppRow,
    identity: &AppIdentity,
    lang: kernelpulse_core::lang::Lang,
) -> Option<String> {
    let lines: Vec<String> = ListColumn::ALL
        .into_iter()
        .filter(|column| layout.range(*column).is_none())
        .filter_map(|column| {
            let (key, _) = header_key(column)?;
            let title = tr!(key);
            Some(match column {
                ListColumn::Processes => format!("{title}: {}", instances_text(row.total)),
                ListColumn::Signature => {
                    format!(
                        "{title}: {}",
                        app_card::signature_badge(&identity.signature).1
                    )
                }
                ListColumn::Impact => format!("{title}: {}", tr!(row.impact.label_key())),
                ListColumn::Cpu | ListColumn::Memory | ListColumn::Disk | ListColumn::Network => {
                    preview::spoken(row, column, title, lang)
                }
                ListColumn::App | ListColumn::Description | ListColumn::Actions => return None,
            })
        })
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Icon, name (a button, returned: it selects the application), accesses and publisher. The
/// tooltip and the description of the button carry `folded`, what the row could not show.
fn app_cell(
    ui: &mut egui::Ui,
    row: &AppRow,
    identity: &AppIdentity,
    folded: Option<&str>,
) -> egui::Response {
    super::super::app_icon::show(
        ui,
        identity.icon_key.as_deref(),
        &identity.display_name,
        ICON_SIZE,
    );
    lines(ui, true, |ui| {
        let name = RichText::new(&identity.display_name).family(theme::semibold_family());
        let mut button = ui.add(egui::Button::new(name).frame(false).truncate());
        keep_in_view(&button);
        if let Some(folded) = folded {
            ui.ctx().accesskit_node_builder(button.id, |node| {
                node.set_description(folded);
            });
            button = button.on_hover_text(folded);
        }
        let publisher = identity
            .publisher
            .clone()
            .unwrap_or_else(|| tr!("simple.apps.unknown_publisher").to_string());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            access_icons::show(ui, &row.accesses);
            ui.add(egui::Label::new(RichText::new(publisher).weak().small()).truncate());
        });
        button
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

/// The Kill button, then the button of the menu at the right end.
fn actions_cell(ui: &mut egui::Ui, row: &AppRow, identity: &AppIdentity) -> Option<RowAction> {
    ui.spacing_mut().interact_size.y = TARGET;
    let rect = ui.max_rect();
    let menu_left = (rect.max.x - TARGET).max(rect.min.x);
    let mut action = None;
    let kill_rect = rect.with_max_x((menu_left - 8.0).max(rect.min.x));
    let builder = egui::UiBuilder::new()
        .max_rect(kill_rect)
        .layout(egui::Layout::right_to_left(egui::Align::Center));
    ui.scope_builder(builder, |ui| {
        let unavailable = row_menu::kill_unavailable(row);
        let response = destructive_button(ui, kill_button_text(), unavailable.is_none());
        keep_in_view(&response);
        // The button was named after its icon and word: name it after what it stops instead.
        name_button(
            &response,
            &kill_accessible_name(&identity.display_name, row.subprocesses),
        );
        if response.clicked() {
            action = Some(RowAction::Kill);
        }
        if let Some(reason) = unavailable {
            response.on_disabled_hover_text(reason);
        }
    });
    let builder = egui::UiBuilder::new()
        .max_rect(rect.with_min_x(menu_left))
        .layout(egui::Layout::right_to_left(egui::Align::Center));
    ui.scope_builder(builder, |ui| {
        let button = ui.add(
            egui::Button::new(RichText::new(icons::DOTS_THREE).size(20.0))
                .min_size(egui::Vec2::splat(TARGET))
                .frame(false),
        );
        keep_in_view(&button);
        let label = tr!("simple.menu.button", name = &identity.display_name);
        name_button(&button, &label);
        egui::Popup::menu(&button).show(|ui| {
            if let Some(chosen) = row_menu::show(ui, row, &identity.display_name) {
                action = Some(chosen);
            }
        });
        button.on_hover_text(label);
    });
    action
}

/// Scrolls the list to a button the keyboard has just reached.
fn keep_in_view(button: &egui::Response) {
    if button.gained_focus() {
        button.scroll_to_me(None);
    }
}

/// Names a button for the screen reader.
fn name_button(button: &egui::Response, name: &str) {
    let enabled = button.enabled();
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
    button.ctx.accesskit_node_builder(button.id, |node| {
        node.set_label(name);
    });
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
pub(super) fn name_label(label: &egui::Response, name: &str) {
    // The name of a text is its value.
    label.ctx.accesskit_node_builder(label.id, |node| {
        node.set_value(name);
    });
}
