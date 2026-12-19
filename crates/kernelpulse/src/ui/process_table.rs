//! Process table: sorting, filtering, tree layout, and the rows with their context menu.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};

use super::columns::ColumnId;
use super::confirm::{destructive_button, own_pid};
use super::help::{HelpTopic, TableTopic, help_icon};
use super::live::Shared;
use super::theme::{self, Level};
use super::tour::{steps, tour_anchor, tour_anchor_rect};
use super::widgets::{fmt_bytes, fmt_duration, fmt_num, fmt_rate, usage_level};
use super::{App, PendingAction, SortKey, Tab, icons};
use crate::tr;
use kernelpulse_ai::subject::AiSubject;
use kernelpulse_core::actions::{self, Action, ProcTarget, Scope, is_own_process};
use kernelpulse_core::analyzer::Severity;
use kernelpulse_core::config::Os;
use kernelpulse_core::model::{GpuUsage, GroupGpu, Pid, ProcInfo, ProcState};

/// How long a priority read stays valid.
pub const PRIORITY_TTL: Duration = Duration::from_secs(5);
/// A priority not looked at for this long is forgotten (it can no longer help to sort).
const PRIORITY_KEEP: Duration = Duration::from_secs(60);

/// Where the priority (`nice`) of a process comes from. The sampler does not read it for every
/// process (a system call each): the table asks for the rows it shows, through this trait so that
/// tests can count the calls.
pub trait PriorityProvider {
    fn priority(&self, pid: Pid) -> Option<i32>;
}

/// Reads the priority from the operating system.
pub struct SystemPriority;

impl PriorityProvider for SystemPriority {
    fn priority(&self, pid: Pid) -> Option<i32> {
        actions::get_priority(pid)
    }
}

/// Knows no priority and reads nothing: for tests, which never look at the real processes.
pub struct NoPriority;

impl PriorityProvider for NoPriority {
    fn priority(&self, _pid: Pid) -> Option<i32> {
        None
    }
}

/// Priorities read for the visible rows, valid for [`PRIORITY_TTL`]. The clock is a parameter.
pub struct PriorityCache {
    provider: Box<dyn PriorityProvider>,
    /// pid -> (priority, time of the read). An unreadable priority is cached too.
    entries: HashMap<Pid, (Option<i32>, Instant)>,
    last_prune: Option<Instant>,
}

impl PriorityCache {
    pub fn new(provider: Box<dyn PriorityProvider>) -> Self {
        Self {
            provider,
            entries: HashMap::new(),
            last_prune: None,
        }
    }

    /// Priority of `pid`: from the cache while it is fresh at `now`, read again otherwise.
    pub fn get(&mut self, pid: Pid, now: Instant) -> Option<i32> {
        match self.entries.get(&pid) {
            Some((value, at)) if now.saturating_duration_since(*at) < PRIORITY_TTL => *value,
            _ => self.refresh(pid, now),
        }
    }

    /// Reads the priority now, whatever the cache holds.
    pub fn refresh(&mut self, pid: Pid, now: Instant) -> Option<i32> {
        let value = self.provider.priority(pid);
        self.entries.insert(pid, (value, now));
        value
    }

    /// Like [`PriorityCache::get`], but a read costs one of `budget`: once it is spent, a priority
    /// that expired keeps showing its old value (`None` if it was never read) and is read in a
    /// later frame. Spreads the reads of a big group over several frames.
    pub fn get_within(&mut self, pid: Pid, now: Instant, budget: &mut usize) -> Option<i32> {
        match self.entries.get(&pid) {
            Some((value, at)) if now.saturating_duration_since(*at) < PRIORITY_TTL => *value,
            _ if *budget > 0 => {
                *budget -= 1;
                self.refresh(pid, now)
            }
            _ => self.peek(pid),
        }
    }

    /// What is known about `pid`, fresh or not; never reads. Used to sort.
    pub fn peek(&self, pid: Pid) -> Option<i32> {
        self.entries.get(&pid).and_then(|(value, _)| *value)
    }

    /// Forgets old entries (processes that are gone or no longer shown). Cheap to call on every
    /// frame: it only works once per [`PRIORITY_TTL`].
    pub fn prune(&mut self, now: Instant) {
        if self
            .last_prune
            .is_some_and(|at| now.saturating_duration_since(at) < PRIORITY_TTL)
        {
            return;
        }
        self.last_prune = Some(now);
        self.entries
            .retain(|_, (_, at)| now.saturating_duration_since(*at) < PRIORITY_KEEP);
    }
}

/// Order of two priorities for the sort: rows whose priority is known come first, in the chosen
/// direction; unknown ones go last in both directions.
pub fn compare_priority(a: Option<i32>, b: Option<i32>, desc: bool) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) if desc => y.cmp(&x),
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// Priority reads allowed per frame for the group rows on screen.
const PRIORITY_READS_PER_FRAME: usize = 24;

/// Order of two GPU figures for the sort: measured ones come first, in the chosen direction;
/// unmeasured ones go last in both directions.
pub fn compare_gpu(a: Option<f32>, b: Option<f32>, desc: bool) -> Ordering {
    match (a, b) {
        (Some(x), Some(y)) if desc => y.total_cmp(&x),
        (Some(x), Some(y)) => x.total_cmp(&y),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn compare(a: &ProcInfo, b: &ProcInfo, key: SortKey) -> Ordering {
    match key {
        SortKey::Pid => a.pid.cmp(&b.pid),
        SortKey::User => a.user.cmp(&b.user),
        // Needs the priority cache and the direction: see `build_rows`.
        SortKey::Priority => Ordering::Equal,
        SortKey::State => a.state.letter().cmp(b.state.letter()),
        // Needs the GPU figures: see `build_rows`.
        SortKey::Gpu => Ordering::Equal,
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

/// Whether `p` passes the filter; `f` is the filter in lower case.
fn matches_filter(p: &ProcInfo, f: &str) -> bool {
    f.is_empty()
        || p.name.to_lowercase().contains(f)
        || p.pid.to_string() == f
        || p.command_line().to_lowercase().contains(f)
        || p.user
            .as_deref()
            .is_some_and(|u| u.to_lowercase().contains(f))
}

/// Most values a grouped cell lists before it ends with an ellipsis.
pub const MAX_CELL_VALUES: usize = 5;

/// The values of the instances of a group in one cell (PID, user, priority, state).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CellValues {
    /// What the cell writes: the first [`MAX_CELL_VALUES`] values, then an ellipsis if there are more.
    pub shown: String,
    /// Every distinct value, for the tooltip.
    pub all: Vec<String>,
    /// Whether `shown` leaves values out.
    pub truncated: bool,
}

/// Joins the distinct values, in the order they first appear. A value that is unknown (`None`) is
/// ignored; the cell stays empty when none is known.
pub fn concat_values(
    values: impl IntoIterator<Item = Option<String>>,
    separator: &str,
) -> CellValues {
    let mut all: Vec<String> = Vec::new();
    for value in values.into_iter().flatten() {
        if !all.contains(&value) {
            all.push(value);
        }
    }
    let truncated = all.len() > MAX_CELL_VALUES;
    let mut shown = all
        .iter()
        .take(MAX_CELL_VALUES)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(separator);
    if truncated {
        shown.push_str(separator);
        shown.push('…');
    }
    CellValues {
        shown,
        all,
        truncated,
    }
}

/// GPU use of one process, in percent; `None` when it was not measured.
pub fn process_gpu(usage: Option<&GpuUsage>, pid: Pid) -> Option<f32> {
    usage?.of(pid)
}

/// GPU use of a group: the sum over its instances, which the GPU itself caps at 100 %, and
/// whether some instances were not measured (the sum is then a lower bound). `None` when no
/// instance has a figure.
pub fn group_gpu(usage: Option<&GpuUsage>, members: &[&ProcInfo]) -> Option<GroupGpu> {
    usage?.of_group(members.iter().map(|p| p.pid))
}

/// Name of the GPU curve of the header: it says "at least" while the reading is partial, as
/// the gauge does.
pub fn gpu_curve_name(usage: Option<&GpuUsage>) -> &'static str {
    if usage.is_some_and(|u| u.partial) {
        tr!("process.plot.gpu_partial")
    } else {
        tr!("process.plot.gpu")
    }
}

/// Every instance of one program (processes sharing a name), with the totals of the group.
#[derive(Debug, Clone)]
pub struct ProgramGroup<'a> {
    pub name: &'a str,
    /// Number of instances.
    pub count: usize,
    /// Sum of the CPU use of the instances (in % of one core, like a single process).
    pub cpu: f32,
    /// Sum of the resident memory, in bytes.
    pub mem: u64,
    pub threads: usize,
    pub read_bps: f64,
    pub write_bps: f64,
    /// Longest run time among the instances.
    pub run_time: u64,
    /// GPU use of the group; `None` without a source. Filled by the table, which has the snapshot.
    pub gpu: Option<f32>,
    /// Some instances were not measured: `gpu` is a lower bound.
    pub gpu_partial: bool,
    /// Lowest PID of the group.
    pub first_pid: Pid,
    /// The PIDs of the instances, in ascending order.
    pub pids: Arc<CellValues>,
    /// The users of the instances, in the order of their first PID.
    pub users: Arc<CellValues>,
    /// The state letters of the instances, in the order of their first PID.
    pub states: Arc<CellValues>,
    /// The instances, by PID.
    pub members: Vec<&'a ProcInfo>,
}

/// The cells of one program, built once per snapshot.
type Cells = [Arc<CellValues>; 3];

/// The PID, user and state cells of the groups, kept while the snapshot (and the language, which
/// gives the separator) stays the same: the table is drawn many times per snapshot.
#[derive(Default)]
pub struct GroupCells {
    key: Option<(u64, usize, &'static str)>,
    by_name: HashMap<String, Cells>,
}

/// [`group_programs`] with the cells of the groups taken from `cache` when the snapshot at
/// `snapshot_ts` has not changed.
pub fn group_programs_cached<'a>(
    procs: &'a [ProcInfo],
    filter: &str,
    snapshot_ts: f64,
    cache: &mut GroupCells,
) -> Vec<ProgramGroup<'a>> {
    let separator = tr!("process.group.separator");
    let key = Some((snapshot_ts.to_bits(), procs.len(), separator));
    if cache.key != key {
        cache.key = key;
        cache.by_name.clear();
    }
    group_programs_with(procs, filter, &mut cache.by_name)
}

/// Groups the processes by program name. A group is kept when at least one of its instances
/// passes `filter`; its totals and its instances are then those of the whole program, which is
/// what "terminate all instances" reaches. Sorted by name.
pub fn group_programs<'a>(procs: &'a [ProcInfo], filter: &str) -> Vec<ProgramGroup<'a>> {
    group_programs_with(procs, filter, &mut HashMap::new())
}

fn group_programs_with<'a>(
    procs: &'a [ProcInfo],
    filter: &str,
    cells: &mut HashMap<String, Cells>,
) -> Vec<ProgramGroup<'a>> {
    let f = filter.to_lowercase();
    let separator = tr!("process.group.separator");
    let mut by_name: BTreeMap<&str, Vec<&ProcInfo>> = BTreeMap::new();
    for p in procs {
        by_name.entry(p.name.as_str()).or_default().push(p);
    }
    by_name
        .into_iter()
        .filter(|(_, members)| members.iter().any(|p| matches_filter(p, &f)))
        .map(|(name, mut members)| {
            members.sort_by_key(|p| p.pid);
            let [pids, users, states] = cells
                .entry(name.to_string())
                .or_insert_with(|| {
                    [
                        Arc::new(concat_values(
                            members.iter().map(|p| Some(p.pid.to_string())),
                            separator,
                        )),
                        Arc::new(concat_values(
                            members.iter().map(|p| p.user.clone()),
                            separator,
                        )),
                        Arc::new(concat_values(
                            members.iter().map(|p| Some(p.state.letter().to_string())),
                            separator,
                        )),
                    ]
                })
                .clone();
            ProgramGroup {
                name,
                count: members.len(),
                cpu: members.iter().map(|p| p.cpu).sum(),
                mem: members.iter().map(|p| p.mem).sum(),
                threads: members.iter().filter_map(|p| p.threads).sum(),
                read_bps: members.iter().map(|p| p.read_bps).sum(),
                write_bps: members.iter().map(|p| p.write_bps).sum(),
                run_time: members.iter().map(|p| p.run_time).max().unwrap_or(0),
                gpu: None,
                gpu_partial: false,
                first_pid: members[0].pid,
                pids,
                users,
                states,
                members,
            }
        })
        .collect()
}

/// Order of two groups for the sort. Columns that have no meaning for a program as a whole
/// (user, state, priority) fall back to the name.
fn compare_groups(a: &ProgramGroup, b: &ProgramGroup, key: SortKey) -> Ordering {
    let by_name = || a.name.to_lowercase().cmp(&b.name.to_lowercase());
    match key {
        SortKey::Pid => a.first_pid.cmp(&b.first_pid),
        SortKey::Cpu => a.cpu.total_cmp(&b.cpu),
        // Needs the direction: see `build_group_rows`.
        SortKey::Gpu => Ordering::Equal,
        SortKey::Mem => a.mem.cmp(&b.mem),
        SortKey::Threads => a.threads.cmp(&b.threads),
        SortKey::Read => a.read_bps.total_cmp(&b.read_bps),
        SortKey::Write => a.write_bps.total_cmp(&b.write_bps),
        SortKey::Time => a.run_time.cmp(&b.run_time),
        SortKey::User | SortKey::Priority | SortKey::State | SortKey::Name => by_name(),
    }
    .then_with(by_name)
}

/// A row of the table.
enum Row<'a> {
    /// A process, at a depth of the tree (an instance of an expanded group has depth 1).
    Proc(usize, &'a ProcInfo),
    /// A program with all its instances (grouping mode).
    Group(Box<ProgramGroup<'a>>, bool),
}

/// Groups expanded by the user (kept in the memory of the interface, not saved).
#[derive(Clone, Default)]
struct ExpandedGroups(HashSet<String>);

/// Memory key: the data is told apart by its type, so a null id is enough.
fn expanded_id() -> egui::Id {
    egui::Id::NULL
}

/// Rows of the grouping mode: one row per program, followed by its instances when expanded.
fn build_group_rows<'a>(
    app: &App,
    procs: &'a [ProcInfo],
    gpu: Option<&GpuUsage>,
    expanded: &ExpandedGroups,
    snapshot_ts: f64,
    cells: &mut GroupCells,
) -> Vec<Row<'a>> {
    let mut groups = group_programs_cached(procs, &app.filter, snapshot_ts, cells);
    for group in &mut groups {
        let figure = group_gpu(gpu, &group.members);
        group.gpu = figure.map(|g| g.pct);
        group.gpu_partial = figure.is_some_and(|g| g.partial);
    }
    groups.sort_by(|a, b| {
        if app.sort == SortKey::Gpu {
            return compare_gpu(a.gpu, b.gpu, app.sort_desc)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        }
        let o = compare_groups(a, b, app.sort);
        if app.sort_desc { o.reverse() } else { o }
    });
    let mut out = Vec::new();
    for group in groups {
        let open = expanded.0.contains(group.name);
        let members = if open {
            group.members.clone()
        } else {
            Vec::new()
        };
        out.push(Row::Group(Box::new(group), open));
        out.extend(members.into_iter().map(|p| Row::Proc(1, p)));
    }
    out
}

/// Rows to display: (depth in the tree, process).
fn build_rows<'a>(
    app: &App,
    procs: &'a [ProcInfo],
    gpu: Option<&GpuUsage>,
) -> Vec<(usize, &'a ProcInfo)> {
    let f = app.filter.to_lowercase();
    let matches = |p: &ProcInfo| matches_filter(p, &f);
    let known_nice = |p: &ProcInfo| p.nice.or_else(|| app.priority_cache.peek(p.pid));
    let cmp = |a: &&ProcInfo, b: &&ProcInfo| {
        if app.sort == SortKey::Priority {
            // Only the rows whose priority was read (the ones shown lately) can be ordered.
            let o = compare_priority(known_nice(a), known_nice(b), app.sort_desc);
            return o.then(if app.sort_desc {
                b.pid.cmp(&a.pid)
            } else {
                a.pid.cmp(&b.pid)
            });
        }
        if app.sort == SortKey::Gpu {
            return compare_gpu(
                process_gpu(gpu, a.pid),
                process_gpu(gpu, b.pid),
                app.sort_desc,
            )
            .then(a.pid.cmp(&b.pid));
        }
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

/// The row above the table: the "Terminate" button, which acts on the selected process.
fn action_bar(app: &mut App, ui: &mut egui::Ui, g: &Shared) {
    let selected = app
        .selected
        .and_then(|pid| g.snapshot.processes.iter().find(|p| p.pid == pid));
    ui.horizontal(|ui| {
        let label = format!("{} {}", icons::STOP, tr!(Action::Terminate.verb_key()));
        let terminate = destructive_button(ui, label, selected.is_some());
        tour_anchor_rect(ui, steps::ANCHOR_KILL, terminate.rect);
        if terminate.clicked()
            && let Some(p) = selected
            && app.pending.is_none()
        {
            app.pending = Some(PendingAction::from_proc(
                p,
                Action::Terminate,
                Scope::Single,
            ));
        }
        if let Some(p) = selected {
            ui.label(RichText::new(format!("{} ({})", p.name, p.pid)).weak());
        }
        ui.separator();
        ui.checkbox(&mut app.group_by_program, tr!("process.group_by_program"));
    });
}

pub fn show(app: &mut App, ui: &mut egui::Ui, g: &Shared) {
    // What is drawn so far is the filter bar: the table step points at it.
    tour_anchor(ui, steps::ANCHOR_TABLE);
    action_bar(app, ui, g);
    let expanded: ExpandedGroups = ui
        .ctx()
        .data_mut(|d| d.get_temp(expanded_id()))
        .unwrap_or_default();
    let gpu = g.snapshot.extras.gpu.as_ref();
    let cells: Arc<Mutex<GroupCells>> = ui
        .ctx()
        .data_mut(|d| d.get_temp(expanded_id()))
        .unwrap_or_default();
    ui.ctx()
        .data_mut(|d| d.insert_temp(expanded_id(), cells.clone()));
    let rows: Vec<Row> = if app.group_by_program {
        let mut cache = cells.lock().unwrap_or_else(|e| e.into_inner());
        build_group_rows(
            app,
            &g.snapshot.processes,
            gpu,
            &expanded,
            g.snapshot.system.ts,
            &mut cache,
        )
    } else {
        build_rows(app, &g.snapshot.processes, gpu)
            .into_iter()
            .map(|(depth, p)| Row::Proc(depth, p))
            .collect()
    };
    let mut toggled: Option<String> = None;
    let anomalous: HashMap<Pid, Severity> =
        g.analyzer
            .active
            .iter()
            .filter(|a| a.pid != 0)
            .fold(HashMap::new(), |mut m, a| {
                let e = m.entry(a.pid).or_insert(a.severity);
                *e = (*e).max(a.severity);
                m
            });
    let ncores = g.snapshot.system.per_core.len().max(1) as f32;
    let row_h = theme::row_height(app.settings.read().ok().and_then(|s| s.ui_mode));
    let t = theme::current(ui.ctx());
    let mut selected_row: Option<egui::Rect> = None;
    let now = Instant::now();
    app.priority_cache.prune(now);

    let shown = app.columns.shown();

    let mut clicked: Option<Pid> = None;
    let mut ctx_action: Option<PendingAction> = None;
    let mut analyze: Option<Pid> = None;
    let own_only = own_only_names(&g.snapshot.processes);

    // egui_extras stores the widths by column position: keying the state by the shown columns, in
    // order, gives every layout its own widths, so hiding or moving a column does not hand its
    // width to the column that takes its place.
    let mut builder = TableBuilder::new(ui)
        .id_salt(("process_table", &shown))
        .striped(true)
        .resizable(true)
        .sense(egui::Sense::click())
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
    for (i, id) in shown.iter().enumerate() {
        let (width, clip) = id.initial_width();
        builder = builder.column(if i + 1 == shown.len() {
            // The last shown column takes what is left.
            Column::remainder().clip(true)
        } else {
            let mut column = Column::initial(width).clip(clip);
            if matches!(id, ColumnId::Pid | ColumnId::User) {
                column = column.at_least(40.0);
            }
            column
        });
    }
    let table = builder
        .header(theme::ROW_ADVANCED, |mut h| {
            for id in &shown {
                let label = tr!(id.label_key());
                let key = id.sort_key();
                h.col(|ui| {
                    // One icon per header, never one per row: the rows cost nothing more.
                    let topic = HelpTopic::Table(TableTopic::Column(*id));
                    let Some(key) = key else {
                        ui.strong(label);
                        help_icon(ui, topic);
                        return;
                    };
                    let arrow = if app.sort == key {
                        if app.sort_desc {
                            format!(" {}", icons::CARET_DOWN)
                        } else {
                            format!(" {}", icons::CARET_UP)
                        }
                    } else {
                        String::new()
                    };
                    let mut button = ui.add(
                        egui::Button::new(RichText::new(format!("{label}{arrow}")).strong())
                            .frame(false),
                    );
                    if key == SortKey::Priority {
                        button = button.on_hover_text(tr!("common.priority_tooltip"));
                    }
                    if button.clicked() {
                        if app.sort == key {
                            app.sort_desc = !app.sort_desc;
                        } else {
                            app.sort = key;
                            app.sort_desc =
                                !matches!(key, SortKey::Pid | SortKey::Name | SortKey::User);
                        }
                    }
                    help_icon(ui, topic);
                });
            }
        })
        .body(|body| {
            let mut priority_budget = PRIORITY_READS_PER_FRAME;
            body.rows(row_h, rows.len(), |mut row| {
                let (depth, p) = match &rows[row.index()] {
                    Row::Proc(depth, p) => (*depth, *p),
                    Row::Group(group, open) => {
                        group_row(
                            &mut row,
                            group,
                            *open,
                            &shown,
                            &mut toggled,
                            &mut ctx_action,
                            &mut app.priority_cache,
                            now,
                            &mut priority_budget,
                        );
                        return;
                    }
                };
                row.set_selected(app.selected == Some(p.pid));
                let sev = anomalous.get(&p.pid).copied();
                let level = sev.map(Level::from);
                for id in &shown {
                    row.col(|ui| {
                        plain_cell(ui);
                        match id {
                            ColumnId::Pid => {
                                ui.monospace(p.pid.to_string());
                            }
                            ColumnId::User => {
                                ui.label(p.user.as_deref().unwrap_or("?"));
                            }
                            ColumnId::Nice => {
                                // The sampler does not read the priority: read it for the displayed rows only,
                                // at most every few seconds.
                                let nice = p.nice.or_else(|| app.priority_cache.get(p.pid, now));
                                ui.monospace(nice.map(|n| n.to_string()).unwrap_or_default());
                            }
                            ColumnId::State => {
                                let c = match p.state {
                                    ProcState::Running => t.ok,
                                    ProcState::Zombie | ProcState::DiskSleep => t.crit,
                                    ProcState::Stopped => t.warn,
                                    _ => t.text_muted,
                                };
                                ui.label(RichText::new(p.state.letter()).monospace().color(c))
                                    .on_hover_text(tr!(p.state.label_key()));
                            }
                            ColumnId::Cpu => {
                                let frac = p.cpu / 100.0;
                                let rt =
                                    RichText::new(format!("{:>5}", fmt_num(f64::from(p.cpu), 1)))
                                        .monospace();
                                ui.label(if frac > 0.5 {
                                    rt.color(usage_level(frac.min(1.0)).color(&t))
                                } else {
                                    rt
                                })
                                .on_hover_text(tr!(
                                    "process.cpu_hover",
                                    pct = fmt_num(f64::from(p.cpu / ncores), 1)
                                ));
                            }
                            ColumnId::Gpu => gpu_cell(ui, process_gpu(gpu, p.pid), false, &t),
                            ColumnId::Mem => {
                                ui.monospace(fmt_bytes(p.mem));
                            }
                            ColumnId::Threads => {
                                ui.monospace(p.threads.map(|t| t.to_string()).unwrap_or_default());
                            }
                            ColumnId::Read => {
                                ui.monospace(fmt_rate(p.read_bps));
                            }
                            ColumnId::Write => {
                                ui.monospace(fmt_rate(p.write_bps));
                            }
                            ColumnId::Time => {
                                ui.monospace(fmt_duration(p.run_time));
                            }
                            ColumnId::Name => {
                                let prefix = if depth > 0 {
                                    format!(
                                        "{}{} ",
                                        "  ".repeat(depth - 1),
                                        icons::ARROW_ELBOW_DOWN_RIGHT
                                    )
                                } else {
                                    String::new()
                                };
                                // A process with an anomaly also gets the icon of its level in front of its
                                // name: the colour is never the only signal.
                                let flag =
                                    level.map(|l| format!("{} ", l.icon())).unwrap_or_default();
                                let mut rt = RichText::new(format!("{prefix}{flag}{}", p.name));
                                if let Some(l) = level {
                                    rt = rt.color(l.color(&t)).strong();
                                }
                                ui.label(rt);
                            }
                            ColumnId::Command => {
                                ui.label(RichText::new(p.command_line()).weak());
                            }
                        }
                    });
                }
                let resp = row.response();
                if app.selected == Some(p.pid) {
                    selected_row = Some(resp.rect);
                }
                if resp.clicked() {
                    clicked = Some(p.pid);
                }
                resp.context_menu(|ui| {
                    ui.label(RichText::new(format!("{} ({})", p.name, p.pid)).strong());
                    ui.separator();
                    for a in Action::all() {
                        if ui.button(tr!(a.label_key())).clicked() {
                            ctx_action = Some(PendingAction::from_proc(p, *a, Scope::Single));
                            ui.close();
                        }
                    }
                    ui.separator();
                    for (label, action, scope) in [
                        (
                            tr!("common.menu.terminate_tree").to_string(),
                            Action::Terminate,
                            Scope::Tree,
                        ),
                        (
                            tr!("common.menu.kill_tree").to_string(),
                            Action::Kill,
                            Scope::Tree,
                        ),
                        (
                            tr!("common.menu.terminate_group", name = &p.name),
                            Action::Terminate,
                            Scope::Group,
                        ),
                        (
                            tr!("common.menu.kill_group", name = &p.name),
                            Action::Kill,
                            Scope::Group,
                        ),
                    ] {
                        // KernelPulse's own processes are never stopped: a group made of them
                        // only has nothing to reach, and says so instead of opening a
                        // confirmation that fails.
                        let unavailable = (scope == Scope::Group && own_only.contains(&p.name))
                            .then(|| tr!("common.protection.reason.own"));
                        if menu_entry(ui, label, unavailable) {
                            ctx_action = Some(PendingAction::from_proc(p, action, scope));
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui
                        .button(format!("{} {}", icons::SPARKLE, tr!("process.analyze")))
                        .clicked()
                    {
                        analyze = Some(p.pid);
                        ui.close();
                    }
                });
            });
        });

    // Accent bar at the left of the selected row (the row fill alone would be colour only).
    if let Some(row) = selected_row {
        let bar = egui::Rect::from_min_size(
            row.min,
            egui::vec2(theme::SELECTION_BAR_WIDTH, row.height()),
        );
        ui.painter_at(table.inner_rect)
            .rect_filled(bar, 0.0, t.accent);
    }

    if let Some(name) = toggled {
        let mut set = expanded;
        if !set.0.remove(&name) {
            set.0.insert(name);
        }
        ui.ctx().data_mut(|d| d.insert_temp(expanded_id(), set));
    }
    if let Some(pid) = clicked {
        app.selected = if app.selected == Some(pid) {
            None
        } else {
            Some(pid)
        };
        app.nice_value = app.priority_cache.refresh(pid, now).unwrap_or(0);
    }
    if ctx_action.is_some() {
        app.pending = ctx_action;
    }
    if let Some(pid) = analyze {
        app.ai.open(AiSubject::Process(pid));
        app.tab = Tab::Ai;
    }
}

/// A table cell never selects its text: the click belongs to the row, the name included.
fn plain_cell(ui: &mut egui::Ui) {
    ui.style_mut().interaction.selectable_labels = false;
}

/// The GPU cell: the value, or a dash that says "not measured" when the machine has no source.
/// A `partial` value (a group with instances that were not measured) is a lower bound, and says so.
fn gpu_cell(ui: &mut egui::Ui, value: Option<f32>, partial: bool, t: &theme::Tokens) {
    let Some(pct) = value else {
        ui.label("—").on_hover_text(tr!("process.gpu.not_measured"));
        return;
    };
    let number = fmt_num(f64::from(pct), 1);
    let text = if partial {
        RichText::new(tr!("process.gpu.at_least", value = number))
    } else {
        RichText::new(format!("{number:>5}"))
    }
    .monospace();
    let frac = pct / 100.0;
    let label = ui.label(if frac > 0.5 {
        text.color(usage_level(frac.min(1.0)).color(t))
    } else {
        text
    });
    if partial {
        label.on_hover_text(tr!("process.gpu.partial_hint"));
    }
}

/// How long the pointer must rest on a cell before the tooltip with all its values appears. It is
/// timed here, per cell: the delay of the other tooltips is the one of the style.
const CELL_TOOLTIP_DELAY: f64 = 1.0;

/// The cell the pointer rests on, with the time it arrived and the last frame it was seen.
#[derive(Clone, Copy)]
struct CellHover {
    cell: egui::Id,
    since: f64,
    frame: u64,
}

/// Seconds the pointer has been on `cell`, counted from the first of the frames in a row.
fn hovered_for(ctx: &egui::Context, cell: egui::Id) -> f64 {
    let now = ctx.input(|i| i.time);
    let frame = ctx.cumulative_frame_nr();
    // Memory is keyed by type as well: a null id is enough, like for the expanded groups.
    let key = egui::Id::NULL;
    let mut hover = ctx
        .data(|d| d.get_temp::<CellHover>(key))
        .filter(|h| h.cell == cell && frame <= h.frame + 1)
        .unwrap_or(CellHover {
            cell,
            since: now,
            frame,
        });
    hover.frame = frame;
    ctx.data_mut(|d| d.insert_temp(key, hover));
    now - hover.since
}

/// A cell that lists the values of the instances of a group. When it leaves values out, by count
/// or because the column is too narrow, resting the pointer on it for a second lists them all, and
/// so does the keyboard focus (only such a cell is a Tab stop). `key` names the group and the
/// column: the hover timer follows them, not the position of the row.
fn values_cell(ui: &mut egui::Ui, cell: &CellValues, column: &str, key: egui::Id) {
    if cell.shown.is_empty() {
        return;
    }
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let full_width = ui
        .painter()
        .layout_no_wrap(cell.shown.clone(), font, egui::Color32::TRANSPARENT)
        .size()
        .x;
    let cut = cell.truncated || full_width > ui.available_width();
    let response = ui.add(egui::Label::new(RichText::new(&cell.shown).monospace()).truncate());
    if !cut {
        return;
    }
    let all = format!(
        "{}\n{}",
        tr!(
            "process.group.cell_head",
            n = cell.all.len(),
            column = column
        ),
        cell.all.join("\n")
    );
    // The screen reader announces every value, not the shortened text.
    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_description(all.as_str());
    });
    // A Tab stop over the text, named by all the values (the tooltip adds the count). It takes no click from the row.
    let stop = ui.interact(
        response.rect,
        key.with("focus"),
        egui::Sense::focusable_noninteractive(),
    );
    let name = cell.all.join(", ");
    stop.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, name.clone()));
    if stop.has_focus() && !stop.hovered() {
        stop.show_tooltip_text(all);
    } else if stop.hovered() {
        let waited = hovered_for(ui.ctx(), key);
        if waited >= CELL_TOOLTIP_DELAY {
            stop.show_tooltip_text(all);
        } else {
            ui.ctx()
                .request_repaint_after_secs((CELL_TOOLTIP_DELAY - waited) as f32);
        }
    }
}

/// The row of a program: totals of its instances, the values of its instances in the first
/// columns, a click to expand or collapse it, and a menu to stop every instance.
#[allow(clippy::too_many_arguments)]
fn group_row(
    row: &mut egui_extras::TableRow<'_, '_>,
    group: &ProgramGroup,
    open: bool,
    shown: &[ColumnId],
    toggled: &mut Option<String>,
    ctx_action: &mut Option<PendingAction>,
    priorities: &mut PriorityCache,
    now: Instant,
    priority_budget: &mut usize,
) {
    let label = tr!("process.group.label", name = group.name, n = group.count);
    for id in shown {
        row.col(|ui| {
            plain_cell(ui);
            let key = egui::Id::NULL.with(("group_cell", group.name, *id));
            match id {
                ColumnId::Name => {
                    let caret = if open {
                        icons::CARET_DOWN
                    } else {
                        icons::LIST_BULLETS
                    };
                    ui.label(RichText::new(format!("{caret} {label}")).strong());
                }
                ColumnId::Pid => values_cell(ui, &group.pids, tr!(id.label_key()), key),
                ColumnId::User => values_cell(ui, &group.users, tr!(id.label_key()), key),
                ColumnId::State => values_cell(ui, &group.states, tr!(id.label_key()), key),
                ColumnId::Nice => {
                    // The priorities are read for the rows on screen only, a few dozen per frame:
                    // the ones not read yet keep their old value, or none, until a later frame.
                    let values = group
                        .members
                        .iter()
                        .map(|p| {
                            p.nice
                                .or_else(|| priorities.get_within(p.pid, now, priority_budget))
                                .map(|n| n.to_string())
                        })
                        .collect::<Vec<_>>();
                    if *priority_budget == 0 {
                        ui.ctx().request_repaint();
                    }
                    let cell = concat_values(values, tr!("process.group.separator"));
                    values_cell(ui, &cell, tr!(id.label_key()), key);
                }
                ColumnId::Cpu => {
                    ui.monospace(format!("{:>5}", fmt_num(f64::from(group.cpu), 1)));
                }
                ColumnId::Gpu => {
                    gpu_cell(ui, group.gpu, group.gpu_partial, &theme::current(ui.ctx()))
                }
                ColumnId::Mem => {
                    ui.monospace(fmt_bytes(group.mem));
                }
                ColumnId::Threads => {
                    ui.monospace(group.threads.to_string());
                }
                ColumnId::Read => {
                    ui.monospace(fmt_rate(group.read_bps));
                }
                ColumnId::Write => {
                    ui.monospace(fmt_rate(group.write_bps));
                }
                ColumnId::Time => {
                    ui.monospace(fmt_duration(group.run_time));
                }
                // Command lines concatenated would not be readable.
                ColumnId::Command => {}
            }
        });
    }
    let resp = row.response();
    if resp.clicked() {
        *toggled = Some(group.name.to_string());
    }
    resp.context_menu(|ui| {
        ui.label(RichText::new(&label).strong());
        ui.separator();
        let Some(first) = group.members.first() else {
            return;
        };
        let unavailable = group
            .members
            .iter()
            .all(|m| is_own_process(&ProcTarget::from_proc(m), Os::current(), own_pid()))
            .then(|| tr!("common.protection.reason.own"));
        for (text, action) in [
            (
                tr!("common.menu.terminate_group", name = group.name),
                Action::Terminate,
            ),
            (
                tr!("common.menu.kill_group", name = group.name),
                Action::Kill,
            ),
        ] {
            if menu_entry(ui, text, unavailable) {
                *ctx_action = Some(PendingAction::from_proc(first, action, Scope::Group));
                ui.close();
            }
        }
    });
}

/// A menu entry that says why it is unavailable instead of opening something that fails.
fn menu_entry(ui: &mut egui::Ui, label: String, unavailable: Option<&'static str>) -> bool {
    let button = ui.add_enabled(unavailable.is_none(), egui::Button::new(label));
    match unavailable {
        Some(reason) => {
            ui.ctx().accesskit_node_builder(button.id, |node| {
                node.set_description(reason);
            });
            button.on_disabled_hover_text(reason);
            false
        }
        None => button.clicked(),
    }
}

/// The programs made of KernelPulse's own processes only: their group actions reach nothing.
fn own_only_names(procs: &[ProcInfo]) -> HashSet<String> {
    let (os, own) = (Os::current(), own_pid());
    let mut names: HashSet<&str> = HashSet::new();
    let mut foreign: HashSet<&str> = HashSet::new();
    for p in procs {
        names.insert(&p.name);
        if !is_own_process(&ProcTarget::from_proc(p), os, own) {
            foreign.insert(&p.name);
        }
    }
    names
        .difference(&foreign)
        .map(|n| (*n).to_string())
        .collect()
}
