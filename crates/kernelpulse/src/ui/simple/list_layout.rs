//! Columns of the application list: one pure function turns a width into the place of every
//! cell. The headers and the rows both use it, so they always line up and nothing overlaps.

use eframe::egui::Rangef;
use serde::{Deserialize, Serialize};

/// Gap between two columns.
const GAP: f32 = 8.0;
/// Width of the column of the application (icon, name, publisher) from which names are readable
/// in full most of the time. Below it, the rest of the row gives way first.
const APP_FULL: f32 = 206.0;
/// The name is cut with an ellipsis down to this width; then whole columns are left out.
const APP_MIN: f32 = 104.0;
/// A description narrower than this says nothing.
const DESCRIPTION_MIN: f32 = 120.0;

/// A column of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ListColumn {
    App,
    Processes,
    Signature,
    Impact,
    Cpu,
    Memory,
    Disk,
    /// Number of connections.
    Network,
    Description,
    /// The buttons at the right end of the row.
    Actions,
}

impl ListColumn {
    /// Every column, from left to right.
    pub const ALL: [ListColumn; 10] = [
        ListColumn::App,
        ListColumn::Processes,
        ListColumn::Signature,
        ListColumn::Impact,
        ListColumn::Cpu,
        ListColumn::Memory,
        ListColumn::Disk,
        ListColumn::Network,
        ListColumn::Description,
        ListColumn::Actions,
    ];

    /// The columns left out one after the other when even the shortest name does not fit: the
    /// ones that say least about what the program does to the machine go first.
    const DROPPED: [ListColumn; 7] = [
        ListColumn::Network,
        ListColumn::Disk,
        ListColumn::Signature,
        ListColumn::Processes,
        ListColumn::Memory,
        ListColumn::Cpu,
        ListColumn::Impact,
    ];

    /// Width at a text size of 100 %, for the columns whose width is fixed. Without `curves` the
    /// resource columns only hold their value: the memory and the disk are wide enough for their
    /// longest highlighted figure ("1,020.4 MiB", "123.4 MiB/s").
    fn width(self, compact: bool, curves: bool) -> f32 {
        match self {
            ListColumn::Cpu if !curves => 56.0,
            ListColumn::Memory if !curves => 76.0,
            ListColumn::Disk if !curves => 80.0,
            ListColumn::Network if !curves => 48.0,
            ListColumn::App | ListColumn::Description => 0.0,
            ListColumn::Processes if compact => 36.0,
            ListColumn::Processes => 148.0,
            ListColumn::Signature | ListColumn::Impact if compact => 32.0,
            ListColumn::Signature => 96.0,
            ListColumn::Impact => 84.0,
            ListColumn::Cpu => 80.0,
            ListColumn::Memory => 92.0,
            ListColumn::Disk => 92.0,
            ListColumn::Network => 64.0,
            ListColumn::Actions => 112.0,
        }
    }
}

/// Where the cells of one row go, for a given width. Positions start at 0.
#[derive(Debug, Clone, PartialEq)]
pub struct ListLayout {
    /// The badges are reduced to their icon and the number of processes to its digits (the words
    /// stay in the tooltips and for the screen reader).
    pub compact: bool,
    /// The resource columns draw their last minutes as a curve above the value; without room
    /// they keep the value alone.
    pub curves: bool,
    cells: Vec<(ListColumn, Rangef)>,
}

impl ListLayout {
    /// The layout of a row of `width` points, with the text at `scale` (1.0 = 100 %).
    ///
    /// What gives way when the row gets narrower: the description, then the words of the badges
    /// and the curves, then the end of the name, and last whole columns. The buttons always keep
    /// their place.
    pub fn new(width: f32, scale: f32) -> Self {
        let mut columns = ListColumn::ALL.to_vec();
        let mut compact = false;
        let mut curves = true;
        // What the columns of fixed width leave to the others.
        let left = |columns: &[ListColumn], compact: bool, curves: bool| {
            let fixed: f32 = columns
                .iter()
                .map(|c| c.width(compact, curves) * scale)
                .sum();
            width - fixed - GAP * (columns.len() - 1) as f32
        };
        let mut app = APP_FULL * scale;
        let mut description = left(&columns, compact, curves) - app;
        if description < DESCRIPTION_MIN * scale {
            description = 0.0;
            columns.retain(|c| *c != ListColumn::Description);
            compact = left(&columns, false, true) < app;
            curves = !compact || left(&columns, true, true) >= app;
            for dropped in ListColumn::DROPPED {
                if left(&columns, compact, curves) >= APP_MIN * scale {
                    break;
                }
                columns.retain(|c| *c != dropped);
            }
            app = left(&columns, compact, curves).max(0.0);
        }
        let mut x = 0.0;
        let mut cells = Vec::with_capacity(columns.len());
        for column in columns {
            let w = match column {
                ListColumn::App => app,
                ListColumn::Description => description,
                // Even a row narrower than its buttons never lets them out of it.
                _ => (column.width(compact, curves) * scale).min((width - x).max(0.0)),
            };
            if w > 0.0 {
                cells.push((column, Rangef::new(x, x + w)));
                x += w + GAP;
            }
        }
        Self {
            compact,
            curves,
            cells,
        }
    }

    /// The shown columns, from left to right.
    pub fn cells(&self) -> &[(ListColumn, Rangef)] {
        &self.cells
    }

    /// The place of `column`, when it is shown.
    pub fn range(&self, column: ListColumn) -> Option<Rangef> {
        self.cells
            .iter()
            .find(|(c, _)| *c == column)
            .map(|(_, range)| *range)
    }
}
