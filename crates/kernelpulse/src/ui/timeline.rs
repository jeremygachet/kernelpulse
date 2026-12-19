//! Interactive timeline (M3): four small-multiple curves (CPU, memory, disk, network) over the
//! same period, with hatched idle periods (Windows only), a tooltip naming the application
//! behind what is under the pointer, a click that selects an instant and a drag that selects a
//! range and zooms on it (design guide, section 8).
//!
//! The timeline is a widget: the simple mode and the history tab call [`show`] with the data
//! they loaded ([`TimelineData`]), the state they keep between frames ([`TimelineState`]) and an
//! environment ([`TimelineEnv`]) that tells which mode is on and how to look up the application
//! behind a period. Nothing is drawn continuously: the widget only repaints on input.

use jiff::Timestamp;
use jiff::tz::TimeZone;

use eframe::egui::{
    self, Align2, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, Tooltip, WidgetInfo, pos2,
    vec2,
};

use super::icons;
use super::local_time::format_in;
use super::period::{CurveQuery, segments};
use super::theme::{self, Series, SeriesStyle, StrokeStyle, Tokens};
use super::widgets::{fmt_minutes_axis, fmt_num, fmt_rate, fmt_seconds_axis};
use crate::tr;
use kernelpulse_core::diag::CapStatus;
use kernelpulse_core::history::apps::AppUsage;
use kernelpulse_core::history::store::Store;

/// Height of one curve panel (points).
pub const PANEL_HEIGHT: f32 = 72.0;
const PANEL_GAP: f32 = 6.0;
/// Room kept at the top of a panel for its name and its maximum.
const PANEL_HEADER: f32 = 20.0;
const AXIS_HEIGHT: f32 = 18.0;
/// A drag shorter than this (seconds) does not zoom.
const MIN_ZOOM_SECS: f64 = 5.0;
/// Distance (pixels) the tooltip application lookup stays valid for.
const HOVER_PIXELS: f64 = 8.0;
/// Narrowest period (seconds) an application lookup looks at, so that a sparse sampling still
/// finds the application behind a spike.
const MIN_LOOKUP_RADIUS_SECS: f64 = 30.0;

/// The four curves of the timeline, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Metric {
    Cpu,
    Memory,
    Disk,
    Network,
}

impl Metric {
    pub const ALL: [Metric; 4] = [Metric::Cpu, Metric::Memory, Metric::Disk, Metric::Network];

    fn series(self) -> Series {
        match self {
            Metric::Cpu => Series::Cpu,
            Metric::Memory => Series::Memory,
            Metric::Disk => Series::Disk,
            Metric::Network => Series::Network,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Metric::Cpu => tr!("timeline.metric.cpu"),
            Metric::Memory => tr!("timeline.metric.memory"),
            Metric::Disk => tr!("timeline.metric.disk"),
            Metric::Network => tr!("timeline.metric.network"),
        }
    }

    /// Fixed top of the vertical axis, for the metrics that are percentages.
    fn fixed_max(self) -> Option<f64> {
        matches!(self, Metric::Cpu | Metric::Memory).then_some(100.0)
    }

    fn format(self, v: f64) -> String {
        match self {
            Metric::Cpu | Metric::Memory => tr!("common.percent", n = fmt_num(v, 0)),
            Metric::Disk | Metric::Network => fmt_rate(v),
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// What the timeline draws.
#[derive(Debug, Clone, Default)]
pub struct TimelineData {
    /// Whole period (Unix seconds); the view is this period unless the user zoomed.
    pub range: (f64, f64),
    /// `(ts, value)` points of each curve, in the order of [`Metric::ALL`]: CPU %, memory % of
    /// the RAM, disk bytes/s, network bytes/s. An empty curve shows "no data"; points without a
    /// value (NaN) mark a hole in the recording, which is left blank.
    pub curves: [Vec<[f64; 2]>; 4],
    /// Periods without user input `(start, end)`.
    pub idle: Vec<(f64, f64)>,
}

impl TimelineData {
    /// Reads the curves of `query`. CPU and memory come from the system samples, the disk from the
    /// recorded programs (a lower bound of the whole disk). The network is not recorded by lot 1
    /// and neither are the idle periods: its curve and the bands stay empty.
    pub fn load(query: &CurveQuery, store: Option<&Store>) -> anyhow::Result<Self> {
        let [cpu, memory] = query.system(store)?;
        Ok(Self {
            range: query.range,
            curves: [cpu, memory, query.disk(store)?, Vec::new()],
            idle: Vec::new(),
        })
    }
}

/// What the caller knows and the widget does not.
pub struct TimelineEnv<'a> {
    /// Simple mode: wall-clock axis labels. Advanced mode: relative ones.
    pub simple: bool,
    /// Whether the idle periods can be measured on this system (`user.idle` capability); when
    /// `Unavailable` no band is drawn and a note says why.
    pub idle_status: CapStatus,
    /// The time zone the clock labels are in. Each instant is shown with the offset the zone had
    /// then, so a window across a daylight saving change stays right.
    pub zone: TimeZone,
    /// The present instant (Unix seconds), the origin of the relative axis.
    pub now: f64,
    /// Application that weighed most over a period (`Store::top_app_in`). Not called again for a
    /// pointer position once it answered, never while the pointer is away.
    pub top_app: &'a dyn Fn((f64, f64)) -> Option<AppUsage>,
}

/// State kept between frames.
#[derive(Debug, Default)]
pub struct TimelineState {
    /// Instant chosen by a click.
    pub selected: Option<f64>,
    /// Range chosen by a drag.
    pub selected_range: Option<(f64, f64)>,
    /// Period the view is zoomed on; `None` shows the whole period.
    pub zoom: Option<(f64, f64)>,
    drag_from: Option<f64>,
    drag_to: Option<f64>,
    /// Application lookup of the last hovered position, with its key (see [`lookup_key`]).
    hover_cache: Option<((i64, i64), AppUsage)>,
}

/// What a frame of the timeline did, for callers and tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TimelineOutput {
    /// An idle band was painted in this frame.
    pub idle_band_drawn: bool,
}

/// Label of an axis tick. Simple mode: the wall-clock time (`22:15`, with seconds when the ticks
/// are closer than a minute, with the day when they are half a day apart or more). Advanced mode:
/// the time relative to `now` (`-5 min`, `-30 s`).
pub fn axis_label(simple: bool, ts: f64, now: f64, zone: &TimeZone, step_secs: f64) -> String {
    if simple {
        let pattern = if step_secs < 60.0 {
            "%H:%M:%S"
        } else if step_secs < 43_200.0 {
            "%H:%M"
        } else if step_secs < 86_400.0 {
            "%d/%m %H:%M"
        } else {
            "%d/%m"
        };
        format_in(ts, zone, pattern)
    } else if step_secs < 60.0 {
        fmt_seconds_axis(ts - now)
    } else {
        fmt_minutes_axis((ts - now) / 60.0)
    }
}

/// An instant of a view of `span` seconds: the time, with the day when the view is longer than
/// one day.
fn instant(ts: f64, zone: &TimeZone, span: f64) -> String {
    let pattern = if span > 86_400.0 {
        "%d/%m %H:%M"
    } else {
        "%H:%M:%S"
    };
    format_in(ts, zone, pattern)
}

/// Distance between two ticks for a view of `span` seconds: about five ticks.
fn tick_step(span: f64) -> f64 {
    const DAY: f64 = 86_400.0;
    const STEPS: [f64; 17] = [
        10.0,
        30.0,
        60.0,
        120.0,
        300.0,
        600.0,
        900.0,
        1800.0,
        3600.0,
        7200.0,
        21_600.0,
        43_200.0,
        DAY,
        3.0 * DAY,
        7.0 * DAY,
        30.0 * DAY,
        90.0 * DAY,
    ];
    STEPS
        .into_iter()
        .find(|s| *s >= span / 5.0)
        .unwrap_or(90.0 * DAY)
}

/// Instants of the ticks of the view `[from, to]`: on round wall-clock times of `zone` in simple
/// mode, on round distances before `now` in advanced mode.
pub fn ticks(from: f64, to: f64, now: f64, simple: bool, zone: &TimeZone) -> (Vec<f64>, f64) {
    let step = tick_step(to - from);
    if simple {
        return (wall_clock_ticks(from, to, step, zone), step);
    }
    let mut t = now - ((now - from) / step).floor() * step;
    if t < from {
        t += step;
    }
    let mut out = Vec::new();
    while t <= to && out.len() < 64 {
        out.push(t);
        t += step;
    }
    (out, step)
}

/// The instants of `[from, to]` at which the clock of `zone` reads a multiple of `step` seconds
/// since midnight of 1 January 1970, so a day tick is a local midnight whatever the offset was
/// then. A reading that does not exist (the hour skipped in spring) falls on the instant just
/// after it.
fn wall_clock_ticks(from: f64, to: f64, step: f64, zone: &TimeZone) -> Vec<f64> {
    let offset_at = |ts: f64| {
        Timestamp::from_second(ts.floor() as i64).map_or(0, |t| zone.to_offset(t).seconds())
    };
    let instant_of = |wall: f64| -> Option<f64> {
        let clock = Timestamp::from_second(wall as i64)
            .ok()?
            .to_zoned_datetime(TimeZone::UTC)
            .datetime();
        let at = zone.to_zoned_datetime(clock).ok()?;
        Some(at.timestamp().as_second() as f64)
    };
    let mut out: Vec<f64> = Vec::new();
    let mut n = ((from + f64::from(offset_at(from))) / step).ceil();
    // Bounded: a view holds a few ticks, and a fold repeats an hour at most once.
    for _ in 0..256 {
        let Some(t) = instant_of(n * step) else { break };
        if t > to || out.len() >= 64 {
            break;
        }
        if t >= from && out.last().is_none_or(|last| t > *last) {
            out.push(t);
        }
        n += 1.0;
    }
    out
}

pub(super) fn stroke_line(painter: &egui::Painter, points: &[Pos2], style: SeriesStyle) {
    if points.len() < 2 {
        if let Some(p) = points.first() {
            painter.circle_filled(*p, 2.0, style.color);
        }
        return;
    }
    let stroke = Stroke::new(1.5, style.color);
    match style.stroke {
        StrokeStyle::Solid => {
            painter.add(Shape::line(points.to_vec(), stroke));
        }
        StrokeStyle::LongDash => {
            painter.extend(Shape::dashed_line(points, stroke, 10.0, 5.0));
        }
        StrokeStyle::ShortDash => {
            painter.extend(Shape::dashed_line(points, stroke, 4.0, 3.0));
        }
        StrokeStyle::Dotted => {
            painter.extend(Shape::dotted_line(points, style.color, 4.0, 0.9));
        }
    }
}

/// Diagonal hatching of `rect`, with a border: the idle periods carry a pattern, not only a tint.
fn hatch(painter: &egui::Painter, rect: Rect, t: &Tokens) {
    let painter = painter.with_clip_rect(rect);
    let stroke = Stroke::new(1.0, t.text_muted.gamma_multiply(0.5));
    let mut x = rect.min.x - rect.height();
    while x < rect.max.x {
        painter.line_segment(
            [pos2(x, rect.max.y), pos2(x + rect.height(), rect.min.y)],
            stroke,
        );
        x += 8.0;
    }
    for x in [rect.min.x, rect.max.x] {
        painter.line_segment(
            [pos2(x, rect.min.y), pos2(x, rect.max.y)],
            Stroke::new(1.0, t.text_muted),
        );
    }
}

/// The view: the zoom if any, else the whole period; never narrower than one second.
fn visible_range(zoom: Option<(f64, f64)>, whole: (f64, f64)) -> (f64, f64) {
    let (from, to) = zoom.unwrap_or(whole);
    (from, to.max(from + 1.0))
}

/// Key under which the application lookup of a position is cached: the lookup radius and the
/// slot of that width the position falls into.
fn lookup_key(ts: f64, radius: f64) -> (i64, i64) {
    ((ts / radius).round() as i64, radius.round() as i64)
}

/// Value of the curve nearest to `ts`, if anything was measured there: none in a hole of the
/// recording, nor further than `beyond` seconds from an end of the curve.
fn value_at(points: &[[f64; 2]], ts: f64, beyond: f64) -> Option<f64> {
    let next = points.partition_point(|p| p[0] < ts);
    let around = [next.checked_sub(1), Some(next)].map(|i| points.get(i?));
    let reach = if around.iter().all(Option::is_some) {
        f64::INFINITY
    } else {
        beyond
    };
    let distance = |p: &[f64; 2]| (p[0] - ts).abs();
    around
        .into_iter()
        .flatten()
        .filter(|p| !p[1].is_nan() && distance(p) <= reach)
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .map(|p| p[1])
}

/// Draws the timeline and handles its interactions.
pub fn show(
    ui: &mut egui::Ui,
    state: &mut TimelineState,
    data: &TimelineData,
    env: &TimelineEnv<'_>,
) -> TimelineOutput {
    let t = theme::current(ui.ctx());
    let idle_available = env.idle_status != CapStatus::Unavailable;
    let (from, to) = visible_range(state.zoom, data.range);
    let time = |ts: f64| instant(ts, &env.zone, to - from);

    ui.horizontal(|ui| {
        if state.zoom.is_some()
            && ui
                .button(format!(
                    "{} {}",
                    icons::ARROWS_CLOCKWISE,
                    tr!("timeline.reset_zoom")
                ))
                .clicked()
        {
            state.zoom = None;
        }
        if let Some(ts) = state.selected {
            ui.label(tr!("timeline.selected_instant", time = time(ts)));
        }
        if let Some((a, b)) = state.selected_range {
            ui.label(tr!("timeline.selected_range", from = time(a), to = time(b)));
        }
        let note = if idle_available {
            tr!("timeline.idle_legend")
        } else {
            tr!("timeline.idle_unavailable")
        };
        ui.label(RichText::new(note).small().color(t.text_muted));
    });

    let (from, to) = visible_range(state.zoom, data.range);
    let span = to - from;
    let width = ui.available_width().max(120.0);
    let count = Metric::ALL.len() as f32;
    let height = count * PANEL_HEIGHT + (count - 1.0) * PANEL_GAP;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Canvas, true, tr!("timeline.chart")));
    let response = response.on_hover_cursor(egui::CursorIcon::Crosshair);

    let to_x = |ts: f64| rect.min.x + ((ts - from) / span) as f32 * rect.width();
    let to_ts = |x: f32| from + f64::from(((x - rect.min.x) / rect.width()).clamp(0.0, 1.0)) * span;

    // Interactions first, so that this frame already draws their result.
    if response.double_clicked() {
        state.zoom = None;
    } else if response.clicked()
        && let Some(pos) = response.interact_pointer_pos()
    {
        state.selected = Some(to_ts(pos.x));
        state.selected_range = None;
    }
    if response.drag_started() {
        let origin = ui.input(|i| i.pointer.press_origin());
        state.drag_from = origin.map(|p| to_ts(p.x));
        state.drag_to = state.drag_from;
    }
    if response.dragged()
        && let (Some(from_ts), Some(pos)) = (state.drag_from, response.interact_pointer_pos())
    {
        let end = to_ts(pos.x);
        state.drag_to = Some(end);
        state.selected_range = Some((from_ts.min(end), from_ts.max(end)));
    }
    if response.drag_stopped()
        && let (Some(a), Some(b)) = (state.drag_from.take(), state.drag_to.take())
    {
        let (lo, hi) = (a.min(b), a.max(b));
        if hi - lo >= MIN_ZOOM_SECS {
            state.selected_range = Some((lo, hi));
            state.selected = None;
            state.zoom = Some((lo, hi));
        } else {
            // A drag too short to mean anything: neither a range nor a zoom.
            state.selected_range = None;
        }
    }

    let mut out = TimelineOutput::default();
    let selection = state.selected_range;
    for metric in Metric::ALL {
        let top = rect.min.y + metric.index() as f32 * (PANEL_HEIGHT + PANEL_GAP);
        let panel = Rect::from_min_size(pos2(rect.min.x, top), vec2(rect.width(), PANEL_HEIGHT));
        let clipped = ui.painter().with_clip_rect(panel);
        clipped.rect_filled(panel, theme::RADIUS_CONTROL, t.surface);
        // Discreet horizontal grid: the middle of the panel.
        let plot = Rect::from_min_max(
            pos2(panel.min.x, panel.min.y + PANEL_HEADER),
            pos2(panel.max.x, panel.max.y - 4.0),
        );
        clipped.line_segment(
            [plot.left_center(), plot.right_center()],
            Stroke::new(1.0, t.border.gamma_multiply(0.5)),
        );

        if idle_available {
            for &(a, b) in &data.idle {
                if b < from || a > to {
                    continue;
                }
                let band = Rect::from_min_max(
                    pos2(to_x(a.max(from)), panel.min.y),
                    pos2(to_x(b.min(to)), panel.max.y),
                );
                hatch(&clipped, band, &t);
                out.idle_band_drawn = true;
            }
        }
        if let Some((a, b)) = selection {
            let band = Rect::from_min_max(
                pos2(to_x(a.max(from)), panel.min.y),
                pos2(to_x(b.min(to)), panel.max.y),
            );
            clipped.rect_filled(band, 0.0, t.accent.gamma_multiply(0.12));
        }

        // Curve.
        let points = &data.curves[metric.index()];
        let in_view: Vec<[f64; 2]> = points
            .iter()
            .copied()
            .filter(|p| p[0] >= from - span && p[0] <= to + span)
            .collect();
        let style = theme::series_style(&t, metric.series());
        let y_max = metric
            .fixed_max()
            .unwrap_or_else(|| in_view.iter().map(|p| p[1]).fold(0.0, f64::max) * 1.1)
            .max(1.0);
        let no_data = segments(&in_view).next().is_none();
        if no_data {
            clipped.text(
                plot.center(),
                Align2::CENTER_CENTER,
                tr!("timeline.no_data"),
                FontId::proportional(theme::MIN_TEXT_SIZE),
                t.text_muted,
            );
        } else {
            for part in segments(&in_view) {
                let line: Vec<Pos2> = part
                    .iter()
                    .map(|p| {
                        let frac = (p[1] / y_max).clamp(0.0, 1.0) as f32;
                        pos2(to_x(p[0]), plot.max.y - frac * plot.height())
                    })
                    .collect();
                stroke_line(&clipped, &line, style);
            }
        }

        // Legend: a sample of the line style (the style carries the identity, not only the
        // colour), the name and the top of the axis.
        let font = FontId::proportional(theme::MIN_TEXT_SIZE);
        let sample_y = panel.min.y + PANEL_HEADER / 2.0 + 1.0;
        let sample = [
            pos2(panel.min.x + 8.0, sample_y),
            pos2(panel.min.x + 30.0, sample_y),
        ];
        stroke_line(&clipped, &sample, style);
        clipped.text(
            pos2(panel.min.x + 36.0, sample_y),
            Align2::LEFT_CENTER,
            metric.label(),
            font.clone(),
            t.text,
        );
        if !no_data {
            clipped.text(
                pos2(panel.max.x - 6.0, sample_y),
                Align2::RIGHT_CENTER,
                metric.format(y_max),
                font,
                t.text_muted,
            );
        }
    }

    // Selected instant.
    if let Some(ts) = state.selected
        && ts >= from
        && ts <= to
    {
        let x = to_x(ts);
        ui.painter().with_clip_rect(rect).line_segment(
            [pos2(x, rect.min.y), pos2(x, rect.max.y)],
            Stroke::new(2.0, t.accent),
        );
    }

    // Hover: guide line and tooltip.
    if !response.dragged()
        && let Some(pos) = response.hover_pos()
    {
        let ts = to_ts(pos.x);
        ui.painter().with_clip_rect(rect).line_segment(
            [pos2(pos.x, rect.min.y), pos2(pos.x, rect.max.y)],
            Stroke::new(1.0, t.text_muted),
        );
        let radius = (span / f64::from(rect.width()) * HOVER_PIXELS).max(MIN_LOOKUP_RADIUS_SECS);
        let key = lookup_key(ts, radius);
        if state.hover_cache.as_ref().map(|(k, _)| *k) != Some(key) {
            let center = key.0 as f64 * radius;
            let app = (env.top_app)((center - radius, center + radius));
            state.hover_cache = app.map(|app| (key, app));
        }
        let app = state.hover_cache.as_ref().map(|(_, app)| app);
        let panel_index = (((pos.y - rect.min.y) / (PANEL_HEIGHT + PANEL_GAP)) as usize)
            .min(Metric::ALL.len() - 1);
        let metric = Metric::ALL[panel_index];
        Tooltip::for_widget(&response).at_pointer().show(|ui| {
            ui.label(time(ts));
            let beyond = (span / 100.0).max(MIN_LOOKUP_RADIUS_SECS);
            if let Some(v) = value_at(&data.curves[metric.index()], ts, beyond) {
                ui.label(tr!(
                    "timeline.tooltip.value",
                    metric = metric.label(),
                    value = metric.format(v)
                ));
            }
            if let Some(app) = app {
                ui.label(tr!(
                    "timeline.caused_by",
                    app = app.name,
                    pct = tr!("common.percent", n = fmt_num(app.avg_cpu, 0))
                ));
            }
        });
    } else if response.hover_pos().is_none() {
        state.hover_cache = None;
    }

    // Time axis: labels are widgets, so that screen readers and tests can read them.
    let (axis, _) = ui.allocate_exact_size(vec2(width, AXIS_HEIGHT), Sense::hover());
    let (tick_list, step) = ticks(from, to, env.now, env.simple, &env.zone);
    for ts in tick_list {
        let x = to_x(ts).clamp(axis.min.x + 42.0, axis.max.x - 42.0);
        ui.put(
            Rect::from_center_size(pos2(x, axis.center().y), vec2(84.0, AXIS_HEIGHT)),
            egui::Label::new(
                RichText::new(axis_label(env.simple, ts, env.now, &env.zone, step))
                    .size(theme::MIN_TEXT_SIZE)
                    .color(t.text_muted),
            ),
        );
    }
    out
}
