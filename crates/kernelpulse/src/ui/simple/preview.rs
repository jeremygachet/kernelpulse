//! Preview of the consumption of an application in the list: the last minutes as a small curve
//! and the current value. The series are computed once per collection, never per frame.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use eframe::egui::{self, Mesh, Pos2, RichText, Shape};

use super::super::theme::{self, Level, Series};
use super::super::timeline::stroke_line;
use super::app_list::{AppRow, CPU_HIGH, MEM_HIGH, name_label, percent_text};
use super::list_layout::ListColumn;
use crate::tr;
use kernelpulse_core::history::{History, MIN_GAP_SECS, ProcSample};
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

/// The last values of an application, oldest first: the sum over its running instances at the
/// time of each point.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Preview {
    /// % of the whole machine.
    pub cpu: Vec<f32>,
    /// % of the RAM.
    pub mem: Vec<f32>,
    /// Bytes read and written per second.
    pub disk: Vec<f32>,
}

/// The curves of every program, kept from one collection to the next. The history forgets a
/// process the moment it ends, so a curve rebuilt from it would show only the instances that
/// are alive now: the past of a program that runs short-lived instances one after the other
/// would read as idle. Here each collection adds one point to the program's own series.
#[derive(Default)]
pub struct Curves {
    tracks: HashMap<String, Track>,
    last_ts: Option<f64>,
}

struct Track {
    preview: Preview,
    /// Collections since the program was last running; 0 while it runs.
    absent: usize,
}

/// Appends `value` to `series`, which keeps its last [`MAX_POINTS`] values.
fn push(series: &mut Vec<f32>, value: f32) {
    if series.len() >= MAX_POINTS {
        series.remove(0);
    }
    series.push(value);
}

impl Preview {
    fn push(&mut self, cpu: f32, mem: f32, disk: f32) {
        push(&mut self.cpu, cpu);
        push(&mut self.mem, mem);
        push(&mut self.disk, disk);
    }
}

/// Fills in the curves and the connections of `rows`, the applications of the collection made
/// at `ts`. `cores` and `mem_total` describe the machine, as for the current values.
///
/// A program seen for the first time starts from what the history knows of its running
/// instances; from then on its series only grows with the collections.
pub fn fill(
    curves: &mut Curves,
    rows: &mut [AppRow],
    ts: f64,
    history: &History,
    extras: &SnapshotExtras,
    cores: usize,
    mem_total: u64,
) {
    // A step back, or a long silence (the window was hidden, the machine slept): the old points
    // no longer lead to the new ones.
    if curves
        .last_ts
        .is_some_and(|last| ts < last || ts - last > MIN_GAP_SECS)
    {
        curves.tracks.clear();
    }
    curves.last_ts = Some(ts);
    for track in curves.tracks.values_mut() {
        track.absent += 1;
    }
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
        let now = (row.cpu_pct, row.mem_pct, row.disk_bps as f32);
        let track = match curves.tracks.entry(row.name.clone()) {
            Entry::Occupied(known) => {
                let track = known.into_mut();
                track.preview.push(now.0, now.1, now.2);
                track
            }
            Entry::Vacant(new) => {
                let mut preview = seed(row, history, &times, cores, mem_total);
                if preview.cpu.is_empty() {
                    preview.push(now.0, now.1, now.2);
                }
                new.insert(Track { preview, absent: 0 })
            }
        };
        track.absent = 0;
        row.preview = track.preview.clone();
        // The instances that were read; unknown when none of them was.
        row.connections = row
            .pids
            .iter()
            .filter_map(|pid| extras.connections_of(*pid))
            .reduce(|a, b| a + b);
    }
    // A program that is gone keeps its place in time (nothing) until its curve is all silence.
    for track in curves.tracks.values_mut().filter(|t| t.absent > 0) {
        track.preview.push(0.0, 0.0, 0.0);
    }
    curves.tracks.retain(|_, track| track.absent < MAX_POINTS);
}

/// The curves of `row` as far back as the history knows its running instances: the sum over
/// them, oldest first.
fn seed(row: &AppRow, history: &History, times: &[f64], cores: f32, mem_total: f64) -> Preview {
    let mut preview = Preview::default();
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
    preview
}

/// What a resource column shows for `row`: its colour, its curve, the smallest top of the
/// curve's scale, the value, and whether the value is a lot. `None` for the network.
fn reading<'a>(
    row: &'a AppRow,
    column: ListColumn,
    lang: Lang,
) -> Option<(Series, &'a [f32], f32, String, bool)> {
    let preview = &row.preview;
    Some(match column {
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
        _ => return None,
    })
}

/// The value of `column` for `row` in words ("Disk: 5.0 MiB/s"): the tooltip of the cell, the
/// name the screen reader gives it, and what the row says of a column that has no room.
pub fn spoken(row: &AppRow, column: ListColumn, title: &str, lang: Lang) -> String {
    match reading(row, column, lang) {
        Some((.., value, true)) => tr!("simple.apps.value_high", column = title, value = value),
        Some((.., value, false)) => tr!("simple.apps.value", column = title, value = value),
        None if row.connections.is_none() => connections_name(row, title),
        None => tr!(
            "simple.apps.value",
            column = title,
            value = connections_name(row, title)
        ),
    }
}

/// Draws the cell of `column` (CPU, memory, disk or network), whose title is `title`. Without
/// `curves` it holds the value alone.
pub fn cell(
    ui: &mut egui::Ui,
    row: &AppRow,
    column: ListColumn,
    title: &str,
    lang: Lang,
    curves: bool,
) {
    let Some((series, points, floor, value, high)) = reading(row, column, lang) else {
        return network_cell(ui, row, title);
    };
    let name = spoken(row, column, title, lang);
    let value_label = |ui: &mut egui::Ui| {
        if high {
            let t = theme::current(ui.ctx());
            let level = Level::Warn;
            // The warning icon goes first, as long as the figure keeps its whole width: the
            // fill, the colour, the tooltip and the accessible name say "high" as well.
            let room = ui.available_width() - 2.0 * HIGH_MARGIN;
            let with_icon = format!("{} {value}", level.icon());
            let shown = if text_width(ui, &with_icon) <= room {
                with_icon
            } else {
                value.clone()
            };
            let text = RichText::new(shown).color(level.color(&t));
            egui::Frame::new()
                .fill(level.bg(&t))
                .corner_radius(theme::RADIUS_CONTROL)
                .inner_margin(egui::Margin::symmetric(HIGH_MARGIN as i8, 0))
                .show(ui, |ui| ui.add(egui::Label::new(text).truncate()))
                .inner
        } else {
            ui.add(egui::Label::new(value.clone()).truncate())
        }
    };
    if curves {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_space(4.0);
            let size = egui::vec2(ui.available_width(), CURVE_HEIGHT);
            let (_, rect) = ui.allocate_space(size);
            curve(ui, rect, points, floor, series);
            name_label(&value_label(ui), &name);
        });
    } else {
        name_label(&value_label(ui), &name);
    }
    hover(ui, &name);
}

/// Space between the fill of a highlighted value and its text.
const HIGH_MARGIN: f32 = 2.0;

/// Width `text` takes in the body font.
fn text_width(ui: &egui::Ui, text: &str) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    ui.ctx().fonts_mut(|fonts| {
        fonts
            .layout_no_wrap(text.to_string(), font, egui::Color32::PLACEHOLDER)
            .size()
            .x
    })
}

/// What is known of the connections of `row`, in words.
fn connections_name(row: &AppRow, title: &str) -> String {
    match row.connections {
        Some(1) => tr!("simple.apps.connections_one").to_string(),
        Some(n) => tr!("simple.apps.connections_other", n = n),
        None => tr!(
            "simple.apps.value",
            column = title,
            value = tr!("simple.apps.not_measured")
        ),
    }
}

/// The number of connections. No system tells the traffic of a program without administrator
/// rights: the tooltip says so, rather than showing a figure that looks like one.
fn network_cell(ui: &mut egui::Ui, row: &AppRow, title: &str) {
    let text = match row.connections {
        Some(n) => RichText::new(n.to_string()),
        None => RichText::new("—").weak(),
    };
    let name = connections_name(row, title);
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

    fn fill_from(curves: &mut Curves, history: &History, last: &Snapshot) -> Vec<AppRow> {
        let mut rows = build_rows(&last.processes, &last.system, 4_000_000_000);
        let (ts, mem_total) = (last.system.ts, last.system.mem_total);
        fill(curves, &mut rows, ts, history, &last.extras, 4, mem_total);
        rows
    }

    /// The rows of a program seen for the first time: what the history knows of it.
    fn filled(history: &History, last: &Snapshot) -> Vec<AppRow> {
        fill_from(&mut Curves::default(), history, last)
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
        let mut curves = Curves::default();
        let mut rows = Vec::new();
        for ts in 1..=6 {
            let pid = if ts <= 3 { 1 } else { 2 };
            let last = snapshot(f64::from(ts), vec![process(pid, "rustc", 360.0)]);
            history.push(&last);
            rows = fill_from(&mut curves, &history, &last);
        }
        assert_eq!(rows[0].preview.cpu, [90.0; 6]);
    }

    #[test]
    fn a_program_that_is_gone_is_silent_then_forgotten() {
        let mut history = History::new(3600.0);
        let mut curves = Curves::default();
        let first = snapshot(1.0, vec![process(1, "a", 40.0)]);
        history.push(&first);
        fill_from(&mut curves, &history, &first);
        for ts in 2..=(MAX_POINTS as i32 + 1) {
            let last = snapshot(f64::from(ts) * 0.5, vec![process(2, "b", 0.0)]);
            history.push(&last);
            fill_from(&mut curves, &history, &last);
            assert!(curves.tracks.len() <= 2);
        }
        assert_eq!(
            curves.tracks.len(),
            1,
            "a is forgotten once its curve is flat"
        );
        let back = snapshot(40.0, vec![process(1, "a", 40.0)]);
        history.push(&back);
        let rows = fill_from(&mut curves, &history, &back);
        assert_eq!(rows[0].preview.cpu.last(), Some(&10.0));
    }

    #[test]
    fn a_long_silence_starts_the_curves_again() {
        let mut history = History::new(3600.0);
        let mut curves = Curves::default();
        for ts in [1.0, 2.0, 3.0] {
            let last = snapshot(ts, vec![process(1, "a", 40.0)]);
            history.push(&last);
            fill_from(&mut curves, &history, &last);
        }
        let later = snapshot(1000.0, vec![process(1, "a", 40.0)]);
        history.push(&later);
        let rows = fill_from(&mut curves, &history, &later);
        assert_eq!(rows[0].preview.cpu, [10.0]);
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
