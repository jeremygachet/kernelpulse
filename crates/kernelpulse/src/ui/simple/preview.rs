//! Preview of the consumption of an application in the list: the last minutes as a small curve
//! and the current value. The series are computed once per collection, never per frame.

use eframe::egui::{self, Mesh, Pos2, RichText, Shape};

use super::super::theme::{self, Level, Series};
use super::super::timeline::stroke_line;
use super::app_list::{AppRow, CPU_HIGH, MEM_HIGH, name_label, percent_text};
use super::list_layout::ListColumn;
use crate::tr;
use kernelpulse_core::history::{History, ProcSample};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{SnapshotExtras, fmt_bytes, fmt_rate};

/// Most points of a curve.
pub const MAX_POINTS: usize = 60;
/// Height of a curve (the value is written under it).
const CURVE_HEIGHT: f32 = 14.0;
/// Disk traffic from which the value is highlighted: a hard disk is saturated, an SSD is busy.
const DISK_HIGH: f64 = 50.0 * 1024.0 * 1024.0;
/// Smallest top of each scale: noise around zero must not look like a load.
const CPU_FLOOR: f32 = 5.0;
const MEM_FLOOR: f32 = 3.0;
const DISK_FLOOR: f32 = 1024.0 * 1024.0;

/// The last values of an application, oldest first: the sum over its running instances.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Preview {
    /// % of the whole machine.
    pub cpu: Vec<f32>,
    /// % of the RAM.
    pub mem: Vec<f32>,
    /// Bytes read and written per second.
    pub disk: Vec<f32>,
}

/// Fills in the curves and the connections of `rows`. `cores` and `mem_total` describe the
/// machine, as for the current values.
pub fn fill(
    rows: &mut [AppRow],
    history: &History,
    extras: &SnapshotExtras,
    cores: usize,
    mem_total: u64,
) {
    let times: Vec<f64> = history
        .system
        .iter()
        .rev()
        .take(MAX_POINTS)
        .map(|s| s.ts)
        .collect();
    let cores = cores.max(1) as f32;
    let mem_total = mem_total.max(1) as f64;
    for row in rows {
        let preview = &mut row.preview;
        for series in [&mut preview.cpu, &mut preview.mem, &mut preview.disk] {
            *series = vec![0.0; times.len()];
        }
        for process in row.pids.iter().filter_map(|pid| history.procs.get(pid)) {
            // Both sequences go back in time: the samples of a collection carry its time.
            let mut samples = process.samples.iter().rev().peekable();
            for (i, ts) in times.iter().enumerate() {
                while samples.next_if(|s| s.ts > *ts).is_some() {}
                let Some(ProcSample {
                    cpu,
                    mem,
                    read_bps,
                    write_bps,
                    ..
                }) = samples.next_if(|s| s.ts == *ts)
                else {
                    continue;
                };
                let at = times.len() - 1 - i;
                preview.cpu[at] += cpu / cores;
                preview.mem[at] += (*mem as f64 * 100.0 / mem_total) as f32;
                preview.disk[at] += (read_bps + write_bps) as f32;
            }
        }
        // The instances that were read; unknown when none of them was.
        row.connections = row
            .pids
            .iter()
            .filter_map(|pid| extras.connections_of(*pid))
            .reduce(|a, b| a + b);
    }
}

/// Draws the cell of `column` (CPU, memory, disk or network), whose title is `title`.
pub fn cell(ui: &mut egui::Ui, row: &AppRow, column: ListColumn, title: &str, lang: Lang) {
    let preview = &row.preview;
    let (series, points, floor, value, high) = match column {
        ListColumn::Cpu => (
            Series::Cpu,
            &preview.cpu,
            CPU_FLOOR,
            percent_text(row.cpu_pct),
            row.cpu_pct >= CPU_HIGH,
        ),
        ListColumn::Memory => (
            Series::Memory,
            &preview.mem,
            MEM_FLOOR,
            fmt_bytes(row.mem_bytes, lang),
            row.mem_pct >= MEM_HIGH,
        ),
        ListColumn::Disk => (
            Series::Disk,
            &preview.disk,
            DISK_FLOOR,
            fmt_rate(row.disk_bps, lang),
            row.disk_bps >= DISK_HIGH,
        ),
        _ => return network_cell(ui, row, title),
    };
    let name = if high {
        tr!("simple.apps.value_high", column = title, value = value)
    } else {
        tr!("simple.apps.value", column = title, value = value)
    };
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.add_space(4.0);
        let size = egui::vec2(ui.available_width(), CURVE_HEIGHT);
        let (_, rect) = ui.allocate_space(size);
        curve(ui, rect, points, floor, series);
        let label = if high {
            let t = theme::current(ui.ctx());
            let level = Level::Warn;
            let text = RichText::new(format!("{} {value}", level.icon())).color(level.color(&t));
            egui::Frame::new()
                .fill(level.bg(&t))
                .corner_radius(theme::RADIUS_CONTROL)
                .inner_margin(egui::Margin::symmetric(4, 0))
                .show(ui, |ui| ui.add(egui::Label::new(text).truncate()))
                .inner
        } else {
            ui.add(egui::Label::new(value).truncate())
        };
        name_label(&label, &name);
    });
    hover(ui, &name);
}

/// The number of connections. No system tells the traffic of a program without administrator
/// rights: the tooltip says so, rather than showing a figure that looks like one.
fn network_cell(ui: &mut egui::Ui, row: &AppRow, title: &str) {
    let (text, name) = match row.connections {
        Some(1) => (
            RichText::new("1"),
            tr!("simple.apps.connections_one").to_string(),
        ),
        Some(n) => (
            RichText::new(n.to_string()),
            tr!("simple.apps.connections_other", n = n),
        ),
        None => (
            RichText::new("—").weak(),
            tr!(
                "simple.apps.value",
                column = title,
                value = tr!("simple.apps.not_measured")
            ),
        ),
    };
    let label = ui.add(egui::Label::new(text).truncate());
    name_label(&label, &name);
    hover(
        ui,
        &format!("{name}\n{}", tr!("simple.apps.network_tooltip")),
    );
}

/// A tooltip on the whole cell.
fn hover(ui: &egui::Ui, text: &str) {
    ui.interact(
        ui.max_rect(),
        ui.scope_id().with("hover"),
        egui::Sense::hover(),
    )
    .on_hover_text(text);
}

/// The curve, over an area of the same colour. One point says nothing about a trend.
fn curve(ui: &egui::Ui, rect: egui::Rect, values: &[f32], floor: f32, series: Series) {
    if values.len() < 2 || !ui.is_rect_visible(rect) {
        return;
    }
    let top = values.iter().copied().fold(floor, f32::max);
    let step = rect.width() / (values.len() - 1) as f32;
    let points: Vec<Pos2> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let share = (v / top).clamp(0.0, 1.0);
            Pos2::new(
                rect.min.x + i as f32 * step,
                rect.max.y - share * rect.height(),
            )
        })
        .collect();
    let style = theme::series_style(&theme::current(ui.ctx()), series);
    let fill = style.color.gamma_multiply(0.12);
    let mut area = Mesh::default();
    for (i, p) in points.iter().enumerate() {
        area.colored_vertex(*p, fill);
        area.colored_vertex(Pos2::new(p.x, rect.max.y), fill);
        if i > 0 {
            let n = 2 * i as u32;
            area.add_triangle(n - 2, n - 1, n);
            area.add_triangle(n - 1, n, n + 1);
        }
    }
    ui.painter().add(Shape::mesh(area));
    stroke_line(ui.painter(), &points, style);
}

#[cfg(test)]
mod tests {
    use super::super::app_list::build_rows;
    use super::*;
    use kernelpulse_core::model::{ProcInfo, ProcState, Snapshot, SystemStats};

    fn process(pid: u32, name: &str, cpu: f32) -> ProcInfo {
        ProcInfo {
            pid,
            ppid: None,
            name: name.into(),
            exe: None,
            cmd: vec![],
            user: None,
            state: ProcState::Running,
            cpu,
            mem: 10,
            vmem: 0,
            threads: None,
            read_bps: 3.0,
            write_bps: 4.0,
            start_time: 1,
            run_time: 0,
            nice: None,
        }
    }

    fn snapshot(ts: f64, processes: Vec<ProcInfo>) -> Snapshot {
        Snapshot {
            system: SystemStats {
                ts,
                per_core: vec![0.0; 4],
                mem_total: 1000,
                ..Default::default()
            },
            processes,
            extras: SnapshotExtras::default(),
        }
    }

    fn filled(history: &History, last: &Snapshot) -> Vec<AppRow> {
        let mut rows = build_rows(&last.processes, &last.system, 4_000_000_000);
        fill(&mut rows, history, &last.extras, 4, last.system.mem_total);
        rows
    }

    #[test]
    fn the_curve_is_the_sum_of_the_instances() {
        let mut history = History::new(3600.0);
        history.push(&snapshot(1.0, vec![process(1, "a", 40.0)]));
        // The second instance starts later: it counts from there.
        let last = snapshot(2.0, vec![process(1, "a", 40.0), process(2, "a", 20.0)]);
        history.push(&last);
        let rows = filled(&history, &last);
        assert_eq!(rows[0].preview.cpu, [10.0, 15.0]);
        assert_eq!(rows[0].preview.mem, [1.0, 2.0]);
        assert_eq!(rows[0].preview.disk, [7.0, 14.0]);
        assert_eq!(rows[0].disk_bps, 14.0);
    }

    #[test]
    fn the_past_of_a_program_is_not_rewritten_when_its_instances_change() {
        // Back-to-back instances of one program, each ending as the next starts: the curve
        // keeps the load the program had, not only what the running instance did.
        let mut history = History::new(3600.0);
        let mut last = snapshot(0.0, vec![]);
        for ts in 1..=6 {
            let pid = if ts <= 3 { 1 } else { 2 };
            last = snapshot(f64::from(ts), vec![process(pid, "rustc", 360.0)]);
            history.push(&last);
        }
        let rows = filled(&history, &last);
        assert_eq!(rows[0].preview.cpu, [90.0; 6]);
    }

    #[test]
    fn the_curve_is_bounded_whatever_the_length_of_the_history() {
        let mut history = History::new(1e9);
        let mut last = snapshot(0.0, vec![]);
        for ts in 0..500 {
            last = snapshot(f64::from(ts), vec![process(1, "a", ts as f32)]);
            history.push(&last);
        }
        let rows = filled(&history, &last);
        assert_eq!(rows[0].preview.cpu.len(), MAX_POINTS);
        assert_eq!(rows[0].preview.cpu.last(), Some(&(499.0 / 4.0)));
    }

    #[test]
    fn connections_that_were_not_measured_are_not_zero() {
        let history = History::new(60.0);
        let mut last = snapshot(1.0, vec![process(1, "a", 0.0), process(2, "a", 0.0)]);
        assert_eq!(filled(&history, &last)[0].connections, None);
        last.extras.connections = Some([(2, 5), (9, 7)].into());
        assert_eq!(filled(&history, &last)[0].connections, Some(5));
        last.extras.connections = Some(Default::default());
        assert_eq!(filled(&history, &last)[0].connections, Some(0));
        // Some processes could not be read: the ones without a count are unknown, not idle.
        last.extras.connections_partial = true;
        assert_eq!(filled(&history, &last)[0].connections, None);
        last.extras.connections = Some([(2, 5)].into());
        assert_eq!(filled(&history, &last)[0].connections, Some(5));
    }
}
