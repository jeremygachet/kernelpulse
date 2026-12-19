//! Choice and persistence of the process table columns, and of the rest of the state the table
//! remembers between launches (sort, tab, details panel width, grouping).

use serde::{Deserialize, Serialize};

use super::{SortKey, Tab};

/// Key under which the table state is kept in the eframe storage.
pub const STORAGE_KEY: &str = "kernelpulse.table_state";

/// Width of the details panel when nothing was remembered.
pub const DEFAULT_PANEL_WIDTH: f32 = 420.0;
const MIN_PANEL_WIDTH: f32 = 240.0;
const MAX_PANEL_WIDTH: f32 = 1200.0;

/// A column of the process table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ColumnId {
    Pid,
    User,
    Nice,
    State,
    Cpu,
    Gpu,
    Mem,
    Threads,
    Read,
    Write,
    Time,
    Name,
    Command,
}

impl ColumnId {
    /// Every column, in the default order.
    pub const ALL: [ColumnId; 13] = [
        ColumnId::Pid,
        ColumnId::User,
        ColumnId::Nice,
        ColumnId::State,
        ColumnId::Cpu,
        ColumnId::Gpu,
        ColumnId::Mem,
        ColumnId::Threads,
        ColumnId::Read,
        ColumnId::Write,
        ColumnId::Time,
        ColumnId::Name,
        ColumnId::Command,
    ];

    /// Catalog key of the header text.
    pub fn label_key(self) -> &'static str {
        match self {
            ColumnId::Pid => "process.col.pid",
            ColumnId::User => "process.col.user",
            ColumnId::Nice => "process.col.nice",
            ColumnId::State => "process.col.state",
            ColumnId::Cpu => "process.col.cpu",
            ColumnId::Gpu => "process.col.gpu",
            ColumnId::Mem => "process.col.mem",
            ColumnId::Threads => "process.col.threads",
            ColumnId::Read => "process.col.read",
            ColumnId::Write => "process.col.write",
            ColumnId::Time => "process.col.time",
            ColumnId::Name => "process.col.name",
            ColumnId::Command => "process.col.command",
        }
    }

    /// What clicking the header sorts by (`None`: the column cannot be sorted).
    pub fn sort_key(self) -> Option<SortKey> {
        match self {
            ColumnId::Pid => Some(SortKey::Pid),
            ColumnId::User => Some(SortKey::User),
            ColumnId::Nice => Some(SortKey::Priority),
            ColumnId::State => Some(SortKey::State),
            ColumnId::Cpu => Some(SortKey::Cpu),
            ColumnId::Gpu => Some(SortKey::Gpu),
            ColumnId::Mem => Some(SortKey::Mem),
            ColumnId::Threads => Some(SortKey::Threads),
            ColumnId::Read => Some(SortKey::Read),
            ColumnId::Write => Some(SortKey::Write),
            ColumnId::Time => Some(SortKey::Time),
            ColumnId::Name => Some(SortKey::Name),
            ColumnId::Command => None,
        }
    }

    /// Initial width in points, and whether the text is clipped to it.
    pub fn initial_width(self) -> (f32, bool) {
        match self {
            ColumnId::Pid => (64.0, false),
            ColumnId::User => (90.0, true),
            ColumnId::Nice => (32.0, false),
            ColumnId::State => (22.0, false),
            ColumnId::Cpu | ColumnId::Gpu => (56.0, false),
            ColumnId::Mem => (78.0, false),
            ColumnId::Threads => (40.0, false),
            ColumnId::Read | ColumnId::Write => (76.0, false),
            ColumnId::Time => (80.0, false),
            ColumnId::Name | ColumnId::Command => (170.0, true),
        }
    }
}

/// Which columns are shown, and in which order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnConfig {
    /// The shown columns (a column absent from here is hidden).
    pub visible: Vec<ColumnId>,
    /// The order of every column, shown or not (so that a hidden column keeps its place).
    pub order: Vec<ColumnId>,
}

impl Default for ColumnConfig {
    fn default() -> Self {
        Self {
            visible: ColumnId::ALL.to_vec(),
            order: ColumnId::ALL.to_vec(),
        }
    }
}

impl ColumnConfig {
    /// The shown columns, in display order.
    pub fn shown(&self) -> Vec<ColumnId> {
        self.order
            .iter()
            .copied()
            .filter(|c| self.visible.contains(c))
            .collect()
    }

    pub fn is_visible(&self, column: ColumnId) -> bool {
        self.visible.contains(&column)
    }

    /// Shows or hides a column. The last shown column cannot be hidden: a table without any
    /// column would leave nothing to bring them back from.
    pub fn set_visible(&mut self, column: ColumnId, shown: bool) {
        if shown {
            if !self.is_visible(column) {
                self.visible.push(column);
            }
        } else if self.visible.len() > 1 {
            self.visible.retain(|c| *c != column);
        }
    }

    /// Moves a column to position `to` of the order (clamped).
    pub fn move_column(&mut self, column: ColumnId, to: usize) {
        if let Some(from) = self.order.iter().position(|c| *c == column) {
            self.order.remove(from);
            self.order.insert(to.min(self.order.len()), column);
        }
    }

    /// Repairs a configuration read from storage: no duplicate, no column missing from the
    /// order, at least one shown column.
    ///
    /// A column the saved order does not know (added by an update) takes its default place, after
    /// the column that precedes it by default. It is shown when the saved layout showed every
    /// column it knew, and left hidden, one click away in the columns menu, when the user had
    /// chosen what to see.
    pub fn sanitized(mut self) -> Self {
        dedup(&mut self.order);
        let known = self.order.clone();
        let all_known_shown = known.iter().all(|c| self.visible.contains(c));
        for (i, c) in ColumnId::ALL.into_iter().enumerate() {
            if known.contains(&c) {
                continue;
            }
            let after = i
                .checked_sub(1)
                .and_then(|prev| self.order.iter().position(|o| *o == ColumnId::ALL[prev]));
            self.order.insert(after.map_or(0, |at| at + 1), c);
            if all_known_shown {
                self.visible.push(c);
            }
        }
        dedup(&mut self.visible);
        if self.visible.is_empty() {
            self.visible = ColumnId::ALL.to_vec();
        }
        self
    }
}

fn dedup(columns: &mut Vec<ColumnId>) {
    let mut seen = Vec::new();
    columns.retain(|c| {
        let new = !seen.contains(c);
        seen.push(*c);
        new
    });
}

/// Everything the process table remembers between two launches.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableState {
    pub columns: ColumnConfig,
    pub sort: (SortKey, bool),
    pub tab: Tab,
    pub panel_width: f32,
    /// Whether the table groups the processes by program (`process_table`).
    pub group_by_program: bool,
}

impl Default for TableState {
    fn default() -> Self {
        Self {
            columns: ColumnConfig::default(),
            sort: (SortKey::Cpu, true),
            tab: Tab::Processes,
            panel_width: DEFAULT_PANEL_WIDTH,
            group_by_program: false,
        }
    }
}

/// The state as it is stored. An older version drops the whole state when it does not know the
/// name of the tab, so the Diagnostic tab is stored as `Processes` and a mark it ignores.
#[derive(Serialize, Deserialize)]
struct StoredState {
    #[serde(flatten)]
    state: TableState,
    #[serde(default)]
    diagnostic_tab: bool,
}

impl TableState {
    /// Reads the state from `storage`; anything missing or damaged gives the defaults.
    pub fn load(storage: &dyn eframe::Storage) -> Self {
        let Some(text) = storage.get_string(STORAGE_KEY) else {
            return Self::default();
        };
        match serde_json::from_str::<StoredState>(&text) {
            Ok(StoredState {
                mut state,
                diagnostic_tab,
            }) => {
                if diagnostic_tab {
                    state.tab = Tab::Diagnostic;
                }
                state.columns = state.columns.sanitized();
                state.panel_width = if state.panel_width.is_finite() {
                    state.panel_width.clamp(MIN_PANEL_WIDTH, MAX_PANEL_WIDTH)
                } else {
                    DEFAULT_PANEL_WIDTH
                };
                state
            }
            Err(e) => {
                log::warn!("ignoring the saved table state: {e}");
                Self::default()
            }
        }
    }

    pub fn save(&self, storage: &mut dyn eframe::Storage) {
        let mut stored = StoredState {
            state: self.clone(),
            diagnostic_tab: self.tab == Tab::Diagnostic,
        };
        if stored.diagnostic_tab {
            stored.state.tab = Tab::Processes;
        }
        match serde_json::to_string(&stored) {
            Ok(text) => storage.set_string(STORAGE_KEY, text),
            Err(e) => log::warn!("cannot save the table state: {e}"),
        }
    }
}
