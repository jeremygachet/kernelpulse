//! Small reusable components: gauges, graphs, minimal Markdown rendering.

use eframe::egui::{self, CornerRadius, RichText, text::LayoutJob};
use egui_plot::{Legend, Line, LineStyle, Plot, PlotPoints};

use super::icons;
use super::theme::{self, Level, Series, StrokeStyle};
use crate::{i18n, tr};
use kernelpulse_ai::sheet::{clean_answer, closes_fence, opens_fence};
use kernelpulse_core::model;

/// Size in bytes, formatted for the current language.
pub fn fmt_bytes(b: u64) -> String {
    model::fmt_bytes(b, i18n::lang())
}

/// Throughput in bytes per second, formatted for the current language.
pub fn fmt_rate(bps: f64) -> String {
    model::fmt_rate(bps, i18n::lang())
}

/// Duration (htop format), formatted for the current language.
pub fn fmt_duration(secs: u64) -> String {
    model::fmt_duration(secs, i18n::lang())
}

/// Number with `decimals` fraction digits and the separators of the current language.
pub fn fmt_num(v: f64, decimals: usize) -> String {
    model::fmt_number(v, decimals, i18n::lang())
}

/// Level of a usage rate: below 50 % ok, 50 to 80 % warning, above 80 % critical.
pub fn usage_level(frac: f32) -> Level {
    if frac < 0.5 {
        Level::Ok
    } else if frac <= 0.8 {
        Level::Warn
    } else {
        Level::Crit
    }
}

/// Rectangles of a [`meter`], for layout checks.
#[derive(Debug, Clone, Copy)]
pub struct MeterRects {
    pub bar: egui::Rect,
    pub value: egui::Rect,
}

/// Horizontal gauge: label, 8 px bar, then the value written to the right of the bar (never over
/// it) with the icon of its level, so that the state is not carried by the colour alone.
pub fn meter(ui: &mut egui::Ui, label: &str, frac: f32, text: String, width: f32) -> MeterRects {
    let t = theme::current(ui.ctx());
    let frac = frac.clamp(0.0, 1.0);
    let level = usage_level(frac);
    ui.horizontal(|ui| {
        ui.add_sized(
            [46.0, 16.0],
            egui::Label::new(RichText::new(label).monospace().strong()),
        );
        let (bar, _) =
            ui.allocate_exact_size(egui::vec2(width, theme::GAUGE_HEIGHT), egui::Sense::hover());
        let radius = CornerRadius::same(theme::RADIUS_CONTROL.min(4));
        ui.painter().rect_filled(bar, radius, t.surface_alt);
        let mut filled = bar;
        filled.set_width((bar.width() * frac).max(if frac > 0.0 { 2.0 } else { 0.0 }));
        ui.painter().rect_filled(filled, radius, level.color(&t));
        ui.painter().rect_stroke(
            bar,
            radius,
            egui::Stroke::new(1.0, t.border_strong),
            egui::StrokeKind::Inside,
        );
        let value = ui
            .label(
                RichText::new(format!("{} {text}", level.icon()))
                    .monospace()
                    .color(level.color(&t)),
            )
            .rect;
        MeterRects { bar, value }
    })
    .inner
}

/// Horizontal axis label for a graph whose `x` values are seconds relative to now.
pub fn fmt_seconds_axis(v: f64) -> String {
    format!("{v:.0} s")
}

/// Horizontal axis label for a graph whose `x` values are minutes relative to now.
pub fn fmt_minutes_axis(v: f64) -> String {
    // Round to a tenth of a minute; never print "-0".
    let v = (v * 10.0).round() / 10.0;
    let v = if v == 0.0 { 0.0 } else { v };
    if v.fract() == 0.0 {
        format!("{v:.0} min")
    } else {
        format!("{v:.1} min")
    }
}

/// Time graph; `x` is expressed relative to now (negative values), in the unit that `x_fmt`
/// labels.
pub fn time_plot(
    ui: &mut egui::Ui,
    id: &str,
    height: f32,
    series: Vec<(&str, Vec<[f64; 2]>, Series)>,
    y_max: Option<f64>,
    x_fmt: fn(f64) -> String,
    y_fmt: fn(f64) -> String,
) {
    let mut plot = Plot::new(id)
        .height(height)
        .allow_drag(false)
        .allow_zoom(false)
        .allow_scroll(false)
        .show_axes([true, true])
        .legend(Legend::default())
        .x_axis_formatter(move |m, _| x_fmt(m.value))
        .y_axis_formatter(move |m, _| y_fmt(m.value))
        .include_y(0.0);
    if let Some(m) = y_max {
        plot = plot.include_y(m);
    }
    let tokens = theme::current(ui.ctx());
    plot.show(ui, |p| {
        for (name, pts, series) in series {
            let style = theme::series_style(&tokens, series);
            let line = match style.stroke {
                StrokeStyle::Solid => LineStyle::Solid,
                StrokeStyle::LongDash => LineStyle::Dashed { length: 10.0 },
                StrokeStyle::ShortDash => LineStyle::Dashed { length: 4.0 },
                StrokeStyle::Dotted => LineStyle::Dotted { spacing: 4.0 },
            };
            p.line(
                Line::new(name, PlotPoints::from(pts))
                    .color(style.color)
                    .style(line)
                    .width(1.5),
            );
        }
    });
}

pub fn relative(points: Vec<[f64; 2]>, now: f64) -> Vec<[f64; 2]> {
    points.into_iter().map(|[t, v]| [t - now, v]).collect()
}

/// One block of the simplified Markdown of an AI answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    /// Heading of level 1 to 6.
    Heading(usize, String),
    /// A line of text, at the depth of the list it continues (0 outside a list).
    Text(usize, String),
    /// A list line: depth (from 0), marker to draw, text.
    Item(usize, String, String),
    /// Content of a fenced block, as written.
    Code(String),
    Gap,
}

/// Splits an AI answer into blocks. It is untrusted text: it is cleaned first ([`clean_answer`]),
/// and links and images have no block: they stay plain text. A code block keeps its tabs; elsewhere
/// a tab is one space.
pub fn markdown_blocks(text: &str) -> Vec<Block> {
    let clean = clean_answer(text);
    let mut blocks = Vec::new();
    // Indentation of each open list level.
    let mut levels: Vec<usize> = Vec::new();
    let mut lines = clean.lines();
    while let Some(line) = lines.next() {
        let line = &line.replace('\t', " ");
        let body = line.trim_start();
        // In characters: a space may take several bytes.
        let indent = line.chars().take_while(|c| c.is_whitespace()).count();
        let body = body.trim_end();
        if opens_fence(line) {
            let code: Vec<&str> = lines
                .by_ref()
                .take_while(|l| !closes_fence(l))
                // The block may be indented under a list line.
                .map(|l| unindent(l, indent).trim_end())
                .collect();
            blocks.push(Block::Code(code.join("\n")));
        } else if body.is_empty() {
            blocks.push(Block::Gap);
        } else if let Some((level, title)) = heading(body) {
            levels.clear();
            blocks.push(Block::Heading(level, title.replace("**", "")));
        } else if let Some((marker, item)) = list_marker(body) {
            while levels.last().is_some_and(|open| *open > indent) {
                levels.pop();
            }
            if levels.last() != Some(&indent) {
                levels.push(indent);
            }
            blocks.push(Block::Item(levels.len() - 1, marker, item.to_string()));
        } else {
            if indent == 0 {
                levels.clear();
            }
            blocks.push(Block::Text(levels.len(), body.to_string()));
        }
    }
    blocks
}

/// Removes the spaces at the start of `line`, `max` at most. Only plain spaces, one at a time.
fn unindent(mut line: &str, max: usize) -> &str {
    for _ in 0..max {
        let Some(rest) = line.strip_prefix(' ') else {
            break;
        };
        line = rest;
    }
    line
}

fn heading(body: &str) -> Option<(usize, &str)> {
    let title = body.trim_start_matches('#');
    let level = body.len() - title.len();
    ((1..=6).contains(&level) && title.starts_with(' ')).then(|| (level, title.trim()))
}

/// `- x`, `* x`, `+ x` (drawn with a bullet) or `1. x`, `1) x` (the number is kept).
fn list_marker(body: &str) -> Option<(String, &str)> {
    let (marker, item) = body.split_once(' ')?;
    let marker = match marker {
        "-" | "*" | "+" => "•".to_string(),
        _ => {
            let number = marker.strip_suffix(['.', ')'])?;
            let is_number =
                (1..=3).contains(&number.len()) && number.bytes().all(|b| b.is_ascii_digit());
            is_number.then(|| marker.to_string())?
        }
    };
    Some((marker, item.trim_start()))
}

/// A run of text of one style inside a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span<'a> {
    pub text: &'a str,
    pub bold: bool,
    pub code: bool,
}

/// Splits a line at its `**bold**` and `` `code` `` markers; a marker that is never closed stays in
/// the text.
pub fn inline_spans(line: &str) -> Vec<Span<'_>> {
    let mut spans = Vec::new();
    let mut push = |text, bold, code| {
        if !str::is_empty(text) {
            spans.push(Span { text, bold, code });
        }
    };
    let mut bold = false;
    let (mut start, mut at) = (0, 0);
    while at < line.len() {
        let rest = &line[at..];
        if let Some(after) = rest.strip_prefix('`')
            && let Some(len) = after.find('`')
        {
            push(&line[start..at], bold, false);
            push(&after[..len], bold, true);
            at += len + 2;
            start = at;
        } else if let Some(after) = rest.strip_prefix("**")
            && (bold || after.contains("**"))
        {
            push(&line[start..at], bold, false);
            bold = !bold;
            at += 2;
            start = at;
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    push(&line[start..], bold, false);
    spans
}

/// Width of one list level, marker included.
const LIST_INDENT: f32 = 20.0;

/// Simplified Markdown rendering (headings, lists, bold, code), enough for AI answers. Nothing in
/// it is ever active: no link, no image; the only control is the "Copy" button of a code block.
pub fn markdown(ui: &mut egui::Ui, text: &str) {
    for block in markdown_blocks(text) {
        match block {
            Block::Heading(level, title) => {
                let size = [19.0, 17.0, 15.0][level.min(3) - 1];
                ui.add_space(4.0);
                ui.label(theme::semibold(title).size(size));
            }
            Block::Gap => {
                ui.add_space(4.0);
            }
            Block::Text(depth, line) => list_row(ui, depth, "", &line),
            Block::Item(depth, marker, line) => list_row(ui, depth + 1, &marker, &line),
            Block::Code(code) => code_block(ui, &code),
        }
    }
}

/// A line whose text starts at the column of list `depth`, its marker in the column before: the
/// wrapped lines of the text stay aligned with its first one.
fn list_row(ui: &mut egui::Ui, depth: usize, marker: &str, line: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        // Deep nesting must not push the text out of the page.
        let depth = depth.min(6) as f32;
        if marker.is_empty() {
            ui.add_space(LIST_INDENT * depth);
        } else {
            ui.add_space(LIST_INDENT * (depth - 1.0));
            let height = ui.text_style_height(&egui::TextStyle::Body);
            ui.allocate_ui(egui::vec2(LIST_INDENT, height), |ui| {
                ui.set_min_width(LIST_INDENT);
                ui.label(marker);
            });
        }
        ui.add(egui::Label::new(inline_job(ui, line)).wrap());
    });
}

/// The whole line as one text, so that the styles add no space between the words.
fn inline_job(ui: &egui::Ui, line: &str) -> LayoutJob {
    let mut job = LayoutJob::default();
    for span in inline_spans(line) {
        let mut text = if span.code {
            RichText::new(span.text)
                .monospace()
                .background_color(ui.visuals().extreme_bg_color)
        } else if span.bold {
            theme::semibold(span.text)
        } else {
            RichText::new(span.text)
        };
        if span.bold {
            text = text.strong();
        }
        text.append_to(
            &mut job,
            ui.style(),
            egui::FontSelection::Default,
            egui::Align::Center,
        );
    }
    job
}

fn code_block(ui: &mut egui::Ui, code: &str) {
    egui::Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .corner_radius(CornerRadius::same(theme::RADIUS_CONTROL))
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            if ui
                .small_button(format!("{} {}", icons::COPY, tr!("ai.copy_code")))
                .clicked()
            {
                ui.ctx().copy_text(code.to_string());
            }
            // A tab has no width of its own in a label; the copy keeps it.
            let shown = code.replace('\t', "    ");
            ui.add(egui::Label::new(RichText::new(shown).monospace()).wrap());
        });
}
