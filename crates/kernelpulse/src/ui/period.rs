//! The displayed period, common to the simple mode, the Processes tab and the History tab: the
//! list of periods, the overview band whose window moves and resizes, and the reading of the
//! curves for that window.
//!
//! * The choice is one for the whole interface and is remembered between launches; until the user
//!   chooses, every view shows its own default.
//! * A window the samples in memory cover is drawn from them ([`source`]). A longer one is read
//!   from the recorded history, on a worker thread ([`Load`]): the interface thread runs no SQL.
//! * A curve has [`MAX_POINTS`] measured points at most, whatever the period. A hole in the
//!   recording stays a hole: [`drawable`] separates the two sides with points without a value.
//! * The rows still waiting in the collector's write buffer are part of the curves
//!   ([`PendingPoll`]). They are only asked for while a view needs them.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Key, Rect, RichText, Sense, Stroke, WidgetInfo};
use egui_plot::{Legend, Line, LineStyle, Plot, PlotPoints};
use jiff::tz::TimeZone;
use kernelpulse_core::history::History;
use kernelpulse_core::history::apps::AppUsage;
use kernelpulse_core::history::buffer::PendingRow;
use kernelpulse_core::history::curve::{CurvePoint, Measure, Sample, curve_of};
use kernelpulse_core::history::gap_threshold;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::ipc::{PendingRows, WriteControl};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::retention::Tiers;
use serde::{Deserialize, Serialize};

use super::local_time::format_in;
use super::theme::{self, Series, StrokeStyle};
use super::widgets::{fmt_minutes_axis, fmt_num, fmt_seconds_axis};
use super::{App, icons};
use crate::tr;

/// Most measured points of a curve.
pub const MAX_POINTS: usize = 500;
/// Points of the curve drawn in the overview band.
const OVERVIEW_POINTS: usize = 200;
/// Narrowest window the overview band can make (s).
pub const MIN_SPAN: f64 = 60.0;
const HOUR: f64 = 3_600.0;
const DAY: f64 = 86_400.0;
/// Lengths the overview band can have (s): the first one at least eight windows long is used.
const EXTENTS: [f64; 6] = [HOUR, DAY, 14.0 * DAY, 30.0 * DAY, 90.0 * DAY, 365.0 * DAY];
/// Height of the band when the text is at 100 %: it grows with the dates it carries.
const BAND_HEIGHT: f32 = 26.0;
/// Size of the small text at a text scale of 100 %.
const SMALL_SIZE: f32 = 12.0;
/// Reach of the mouse around an edge of the window (points).
const HANDLE: f32 = 6.0;
/// What the list and the dates take on a line at the default text size, until they have been
/// measured: [`PeriodUi::controls_width`] is what counts afterwards.
const CONTROLS_WIDTH: f32 = 520.0;
/// The band is not put on the line of the controls when it would be narrower than this.
const MIN_BAND_WIDTH: f32 = 200.0;
/// Size of the body text at a text scale of 100 %.
const BODY_SIZE: f32 = 13.0;
const STORAGE_KEY: &str = "kernelpulse.period";

// ---------------------------------------------------------------------------------------------
// Periods and windows
// ---------------------------------------------------------------------------------------------

/// The periods offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Period {
    FiveMinutes,
    Hour,
    ThreeHours,
    Day,
    ThreeDays,
    FourteenDays,
    ThirtyDays,
}

impl Period {
    pub const ALL: [Period; 7] = [
        Period::FiveMinutes,
        Period::Hour,
        Period::ThreeHours,
        Period::Day,
        Period::ThreeDays,
        Period::FourteenDays,
        Period::ThirtyDays,
    ];

    pub fn secs(self) -> f64 {
        match self {
            Period::FiveMinutes => 300.0,
            Period::Hour => HOUR,
            Period::ThreeHours => 3.0 * HOUR,
            Period::Day => DAY,
            Period::ThreeDays => 3.0 * DAY,
            Period::FourteenDays => 14.0 * DAY,
            Period::ThirtyDays => 30.0 * DAY,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Period::FiveMinutes => tr!("period.five_minutes"),
            Period::Hour => tr!("period.hour"),
            Period::ThreeHours => tr!("period.three_hours"),
            Period::Day => tr!("period.day"),
            Period::ThreeDays => tr!("period.three_days"),
            Period::FourteenDays => tr!("period.fourteen_days"),
            Period::ThirtyDays => tr!("period.thirty_days"),
        }
    }
}

/// Where the oldest part of a window comes from, finest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The samples the interface keeps in memory cover the whole window.
    Memory,
    Raw,
    Minute,
    Hour,
}

/// The source of a window that starts `age` seconds ago, when the samples in memory go back
/// `memory_age` seconds and the recorded ones are kept as `tiers` says.
pub fn source(age: f64, memory_age: f64, tiers: &Tiers) -> Source {
    if age <= memory_age {
        Source::Memory
    } else if age <= f64::from(tiers.raw_hours) * HOUR {
        Source::Raw
    } else if age <= f64::from(tiers.minute_days) * DAY {
        Source::Minute
    } else {
        Source::Hour
    }
}

/// How long the measures are kept, whatever their detail (s).
pub fn reach(tiers: &Tiers) -> f64 {
    (f64::from(tiers.raw_hours) * HOUR)
        .max(f64::from(tiers.minute_days) * DAY)
        .max(f64::from(tiers.hour_days) * DAY)
}

/// A window that changes under a drag is read once it has stayed the same this long: the
/// readings of the windows in between would be thrown away.
pub const SETTLE: Duration = Duration::from_millis(300);

/// The days the measures of the programs are kept, when `window` begins further back than that:
/// the disk curve, the curves of the programs and the top consumers are blank before. At least
/// one day, so that the text never says "0 days".
pub fn programs_kept_days(window: &Window, env: &Env) -> Option<u32> {
    let kept = reach(&env.process_tiers);
    (window.from < env.now - kept).then(|| (kept / DAY).ceil().max(1.0) as u32)
}

/// A line that says why what concerns the programs is blank at the far end of `window`.
pub fn programs_note(ui: &mut egui::Ui, window: &Window, env: &Env) {
    if let Some(days) = programs_kept_days(window, env) {
        let text = if days == 1 {
            tr!("period.programs_kept_one").to_string()
        } else {
            tr!("period.programs_kept_other", n = days)
        };
        ui.label(RichText::new(text).small().weak());
    }
}

/// A live window (or any curve) is read again this often: the longer the window, the less a new
/// measure changes it.
pub fn refresh_every(span: f64) -> Duration {
    Duration::from_secs_f64((span / 120.0).clamp(5.0, 300.0))
}

/// What identifies a reading: the length of the window and its end (none while it follows the
/// present), in milliseconds, and what else the answer depends on.
pub type LoadKey = (i64, Option<i64>, String);

/// Whether two keys are for the same window: what else the answer depends on does not count.
fn same_window(a: &LoadKey, b: &LoadKey) -> bool {
    a.0 == b.0 && a.1 == b.1
}

/// What a view has to show of a reading, for the window it displays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    /// The last answer is for this window.
    Fresh,
    /// Nothing was read for this window yet: what was read before is not drawn under it.
    Reading,
    /// The reading of this window failed, for this reason.
    Failed(String),
}

/// The displayed window (Unix seconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    pub from: f64,
    pub to: f64,
    /// Follows the present.
    pub live: bool,
}

impl Window {
    pub fn range(&self) -> (f64, f64) {
        (self.from, self.to)
    }

    pub fn span(&self) -> f64 {
        self.to - self.from
    }

    pub fn key(&self, extra: impl Into<String>) -> LoadKey {
        let ms = |secs: f64| (secs * 1000.0).round() as i64;
        let end = (!self.live).then(|| ms(self.to));
        (ms(self.span()), end, extra.into())
    }
}

/// The stretch of history the overview band shows around `window`. It ends now when it can, and
/// otherwise steps back by half its length until the window fits. `oldest` is the oldest measure
/// recorded: the band shows nothing before it, unless the window does.
pub fn overview_range(window: (f64, f64), now: f64, reach: f64, oldest: Option<f64>) -> (f64, f64) {
    let span = window.1 - window.0;
    let kept = oldest.map_or(reach, |t| (now - t).min(reach));
    let limit = kept.max(now - window.0);
    let wanted = EXTENTS
        .into_iter()
        .find(|e| *e >= span * 8.0)
        .unwrap_or(reach);
    let extent = wanted.min(limit).max(span);
    // A little room before the window, so that it can be dragged further back.
    let room = extent * 0.02;
    let half_steps = ((window.0 - (now - extent + room)) / (extent / 2.0))
        .floor()
        .min(0.0);
    let from = (now - extent + half_steps * extent / 2.0).max(now - limit);
    (from, from + extent)
}

// ---------------------------------------------------------------------------------------------
// Curves to draw
// ---------------------------------------------------------------------------------------------

/// `[instant, value]` points of the value number `index` of a curve whose measures are expected
/// every `every` seconds. A hole in the recording is marked by two points without a value (NaN),
/// at its start and its end: no line is drawn between them.
pub fn drawable(curve: &[CurvePoint], index: usize, every: f64) -> Vec<[f64; 2]> {
    let hole = gap_threshold(every);
    let joined = |a: &CurvePoint, b: &CurvePoint| b.first - a.last <= hole;
    let mut out = Vec::with_capacity(curve.len());
    for (i, p) in curve.iter().enumerate() {
        let after_hole = i == 0 || !joined(&curve[i - 1], p);
        let before_hole = curve.get(i + 1).is_none_or(|next| !joined(p, next));
        if i > 0 && after_hole {
            out.push([curve[i - 1].last, f64::NAN]);
            out.push([p.first, f64::NAN]);
        }
        let value = p.values[index];
        if after_hole && before_hole && p.last - p.first >= 60.0 {
            // Alone between two holes: drawn over the instants it stands for.
            out.push([p.first, value]);
            out.push([p.last, value]);
        } else {
            out.push([p.ts, value]);
        }
    }
    out
}

/// `[instant, value]` points kept in memory, measured every `every` seconds, with a hole marked
/// (as by [`drawable`]) where measures are missing.
pub fn with_holes(points: &[[f64; 2]], every: f64) -> Vec<[f64; 2]> {
    let hole = gap_threshold(every);
    let mut out = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate() {
        if let Some(before) = i.checked_sub(1).map(|j| points[j])
            && p[0] - before[0] > hole
        {
            out.push([before[0], f64::NAN]);
            out.push([p[0], f64::NAN]);
        }
        out.push(*p);
    }
    out
}

/// The unbroken parts of a curve made by [`drawable`] or [`with_holes`].
pub fn segments(points: &[[f64; 2]]) -> impl Iterator<Item = &[[f64; 2]]> {
    points
        .split(|p| p[1].is_nan())
        .filter(|part| !part.is_empty())
}

/// What the curves of a window are read from.
#[derive(Clone)]
pub struct CurveQuery {
    pub range: (f64, f64),
    pub source: Source,
    /// Size of the memory of the machine: the curves show a percentage of it.
    pub mem_total: u64,
    /// Expected time between two recorded measures (s), of the system and of the programs.
    pub system_every: f64,
    pub process_every: f64,
    /// The answer about the rows that wait to be written, if any.
    pub pending: Option<Arc<PendingRows>>,
    /// The system samples in memory, oldest first.
    pub live: Vec<Sample>,
}

impl CurveQuery {
    /// The curves of `window`, from what `env`, the collector (`pending`) and the memory of the
    /// interface (`live`) offer.
    pub fn new(
        env: &Env,
        window: &Window,
        pending: Option<Arc<PendingRows>>,
        live: &[Sample],
    ) -> Self {
        let age = env.now - window.from;
        Self {
            range: window.range(),
            source: source(age, memory_age(live, env.now), &env.tiers),
            mem_total: env.mem_total,
            system_every: env.system_every,
            process_every: env.process_every,
            pending,
            live: live.to_vec(),
        }
    }

    fn pending(&self) -> &[PendingRow] {
        self.pending.as_ref().map_or(&[], |p| &p.rows)
    }

    fn system_points(
        &self,
        store: Option<&Store>,
        points: usize,
    ) -> anyhow::Result<Vec<CurvePoint>> {
        match store {
            Some(store) if self.source != Source::Memory => store.curve(
                Measure::System,
                self.range,
                points,
                self.pending(),
                &self.live,
            ),
            _ => Ok(curve_of(&self.live, self.range, points)),
        }
    }

    /// CPU (%) and memory (% of the RAM) of the machine.
    pub fn system(&self, store: Option<&Store>) -> anyhow::Result<[Vec<[f64; 2]>; 2]> {
        let curve = self.system_points(store, MAX_POINTS)?;
        let cpu = drawable(&curve, 0, self.system_every);
        let mut memory = Vec::new();
        if self.mem_total > 0 {
            memory = drawable(&curve, 1, self.system_every);
            for p in &mut memory {
                p[1] *= 100.0 / self.mem_total as f64;
            }
        }
        Ok([cpu, memory])
    }

    /// Disk activity of the recorded programs (bytes/s). The samples in memory do not have it.
    pub fn disk(&self, store: Option<&Store>) -> anyhow::Result<Vec<[f64; 2]>> {
        let Some(store) = store else {
            return Ok(Vec::new());
        };
        let curve = store.curve(Measure::Disk, self.range, MAX_POINTS, self.pending(), &[])?;
        Ok(drawable(&curve, 0, self.process_every))
    }

    /// CPU (% of one core) and memory (bytes) of the program `name`.
    pub fn program(&self, store: Option<&Store>, name: &str) -> anyhow::Result<[Vec<[f64; 2]>; 2]> {
        let Some(store) = store else {
            return Ok(Default::default());
        };
        let measure = Measure::Program(name);
        let curve = store.curve(measure, self.range, MAX_POINTS, self.pending(), &[])?;
        Ok([0, 1].map(|i| drawable(&curve, i, self.process_every)))
    }
}

/// The system samples the interface keeps in memory, oldest first.
pub fn live_samples(history: &History) -> Vec<Sample> {
    history
        .system
        .iter()
        .map(|s| (s.ts, [f64::from(s.cpu), s.mem_used as f64]))
        .collect()
}

/// How far back the samples in memory go (s).
fn memory_age(live: &[Sample], now: f64) -> f64 {
    live.first().map_or(0.0, |s| now - s.0)
}

/// The unit of a relative time axis over `span` seconds: its length (s) and its labels.
fn axis_unit(span: f64) -> (f64, fn(f64) -> String) {
    /// Whole numbers without a decimal, and never "-0".
    fn number(v: f64) -> String {
        let v = (v * 10.0).round() / 10.0 + 0.0;
        fmt_num(v, usize::from(v.fract() != 0.0))
    }
    if span <= 600.0 {
        (1.0, fmt_seconds_axis)
    } else if span <= 3.0 * HOUR {
        (60.0, fmt_minutes_axis)
    } else if span <= 3.0 * DAY {
        (HOUR, |v| tr!("period.axis.hours", n = number(v)))
    } else {
        (DAY, |v| tr!("period.axis.days", n = number(v)))
    }
}

/// Time graph of a window. The `x` of the points and of `range` are seconds relative to now; the
/// horizontal axis always shows the whole window, so that missing measures leave a blank.
pub fn window_plot(
    ui: &mut egui::Ui,
    id: &str,
    height: f32,
    series: Vec<(&str, Vec<[f64; 2]>, Series)>,
    range: (f64, f64),
    y_max: Option<f64>,
    y_fmt: fn(f64) -> String,
) {
    let (unit, x_fmt) = axis_unit(range.1 - range.0);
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
        p.set_plot_bounds_x(range.0 / unit..=range.1 / unit);
        for (name, points, series) in series {
            let style = theme::series_style(&tokens, series);
            let line_style = match style.stroke {
                StrokeStyle::Solid => LineStyle::Solid,
                StrokeStyle::LongDash => LineStyle::Dashed { length: 10.0 },
                StrokeStyle::ShortDash => LineStyle::Dashed { length: 4.0 },
                StrokeStyle::Dotted => LineStyle::Dotted { spacing: 4.0 },
            };
            for part in segments(&points) {
                let part: Vec<[f64; 2]> = part.iter().map(|[t, v]| [t / unit, *v]).collect();
                p.line(
                    Line::new(name, PlotPoints::from(part))
                        .color(style.color)
                        .style(line_style)
                        .width(1.5),
                );
            }
        }
    });
}

/// `points` with their instants relative to `now`.
pub fn relative_to(points: &[[f64; 2]], now: f64) -> Vec<[f64; 2]> {
    points.iter().map(|[t, v]| [t - now, *v]).collect()
}

// ---------------------------------------------------------------------------------------------
// Reading, off the interface thread
// ---------------------------------------------------------------------------------------------

/// A reading of the history made on a worker thread, one at a time. While one runs, what is
/// asked next waits. While a window is dragged, its key changes at every frame: it is read once
/// it has held still for [`SETTLE`] (see [`Env::settle`]), or when the mouse is let go.
pub struct Load<T> {
    key: Option<LoadKey>,
    started: Option<Instant>,
    rx: Option<Receiver<anyhow::Result<T>>>,
    /// The key asked for since the last reading, and since when it has not changed.
    waiting: Option<(LoadKey, Instant)>,
    /// How long until the key waited for has held still long enough.
    wake: Option<Duration>,
    /// The key of the last answer, and why it failed if it did.
    answered: Option<(LoadKey, Option<String>)>,
}

impl<T> Default for Load<T> {
    fn default() -> Self {
        Self {
            key: None,
            started: None,
            rx: None,
            waiting: None,
            wake: None,
            answered: None,
        }
    }
}

impl<T: Send + 'static> Load<T> {
    /// Whether `key` must be read now (see [`Load::is_due_at`]). When it must wait for the window
    /// to hold still, a frame is asked for when the wait is over.
    pub fn is_due(
        &mut self,
        ctx: &egui::Context,
        env: &Env,
        key: &LoadKey,
        every: Duration,
    ) -> bool {
        let due = self.is_due_at(Instant::now(), key, every, env.settle);
        if let Some(left) = self.wake.take() {
            ctx.request_repaint_after(left);
        }
        due
    }

    /// Whether `key` must be read at `now`. Never while a reading is under way. The key read last
    /// is read again after `every`. Another one is read at once the first time, or when `settle`
    /// is zero; else once it has been asked for, unchanged, for `settle`.
    pub fn is_due_at(
        &mut self,
        now: Instant,
        key: &LoadKey,
        every: Duration,
        settle: Duration,
    ) -> bool {
        if self.rx.is_some() {
            return false;
        }
        if self.key.as_ref() == Some(key) {
            self.waiting = None;
            return self
                .started
                .is_none_or(|at| now.saturating_duration_since(at) >= every);
        }
        if self.key.is_none() || settle.is_zero() {
            return true;
        }
        let since = match &self.waiting {
            Some((waited, since)) if waited == key => *since,
            _ => {
                self.waiting = Some((key.clone(), now));
                now
            }
        };
        let left = settle.saturating_sub(now.saturating_duration_since(since));
        if !left.is_zero() {
            self.wake = Some(left);
        }
        left.is_zero()
    }

    /// What to show of this reading for the window `key` stands for.
    pub fn shown(&self, key: &LoadKey) -> Shown {
        match &self.answered {
            Some((answered, failure)) if same_window(answered, key) => match failure {
                Some(why) => Shown::Failed(why.clone()),
                None => Shown::Fresh,
            },
            _ => Shown::Reading,
        }
    }

    /// Makes the next [`Load::is_due`] true, once the reading under way is over.
    pub fn again(&mut self) {
        self.key = None;
    }

    /// Runs `job` on a worker thread (tests: on this one, when `env` says so), with the database
    /// open read-only, or without it while nothing was recorded yet. Never creates it.
    pub fn start(
        &mut self,
        ctx: &egui::Context,
        env: &Env,
        key: LoadKey,
        job: impl FnOnce(Option<&Store>) -> anyhow::Result<T> + Send + 'static,
    ) {
        self.key = Some(key);
        self.started = Some(Instant::now());
        self.waiting = None;
        let (tx, rx) = channel();
        self.rx = Some(rx);
        let db_path = env.db_path.clone();
        if env.inline {
            let _ = tx.send(read(&db_path, job));
            return;
        }
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("history-read".into())
            .spawn(move || {
                let _ = tx.send(read(&db_path, job));
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            log::warn!("cannot start a history thread: {e}");
        }
    }

    /// The answer, once.
    pub fn poll(&mut self) -> Option<Result<T, String>> {
        let answer = match self.rx.as_ref()?.try_recv() {
            Ok(answer) => answer.map_err(|e| format!("{e:#}")),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("the reading thread stopped".to_string()),
        };
        self.rx = None;
        if let Some(key) = &self.key {
            self.answered = Some((key.clone(), answer.as_ref().err().cloned()));
        }
        Some(answer)
    }
}

fn read<T>(
    db_path: &Path,
    job: impl FnOnce(Option<&Store>) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    if !db_path.exists() {
        return job(None);
    }
    job(Some(&Store::open_read_only(db_path)?))
}

/// The program behind a period, looked up for a tooltip: nothing until the worker has answered.
#[derive(Default)]
pub struct TopAppLookup {
    load: Load<Option<AppUsage>>,
    known: Option<(LoadKey, Option<AppUsage>)>,
}

impl TopAppLookup {
    pub fn get(&mut self, ctx: &egui::Context, env: &Env, range: (f64, f64)) -> Option<AppUsage> {
        let key = Window {
            from: range.0,
            to: range.1,
            live: false,
        }
        .key("");
        self.take();
        if self.load.is_due(ctx, env, &key, Duration::MAX) {
            self.load
                .start(ctx, env, key.clone(), move |store| match store {
                    Some(store) => store.top_app_in(range),
                    None => Ok(None),
                });
            self.take();
        }
        let (of, app) = self.known.as_ref()?;
        app.clone().filter(|_| *of == key)
    }

    fn take(&mut self) {
        if let Some(Ok(app)) = self.load.poll() {
            self.known = self.load.key.clone().map(|key| (key, app));
        }
    }
}

/// The rows waiting in the collector's write buffer, asked for on a worker thread: the first time
/// a view needs them, then at a new sample, at most every [`PendingPoll::every`].
pub struct PendingPoll {
    /// Last answer; `Err` = nobody could answer.
    pub answer: Option<Result<Arc<PendingRows>, String>>,
    pub every: Duration,
    rx: Option<Receiver<anyhow::Result<PendingRows>>>,
    last_poll: Option<Instant>,
    /// Timestamp of the sample shown when the rows were last asked for.
    last_sample_ts: Option<f64>,
}

impl PendingPoll {
    pub fn new(every: Duration) -> Self {
        Self {
            answer: None,
            every,
            rx: None,
            last_poll: None,
            last_sample_ts: None,
        }
    }

    /// The waiting rows as last received (none without a collector).
    pub fn rows(&self) -> Option<Arc<PendingRows>> {
        match &self.answer {
            Some(Ok(p)) => Some(p.clone()),
            _ => None,
        }
    }

    /// Takes in the answer about the waiting rows and asks again when due. Returns true when the
    /// answer changed. Without a collector nothing is asked.
    pub fn poll(
        &mut self,
        control: &Arc<dyn WriteControl>,
        since: f64,
        sample_ts: f64,
        ctx: &egui::Context,
    ) -> bool {
        let mut changed = false;
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(answer) => {
                    self.answer = Some(answer.map(Arc::new).map_err(|e| format!("{e:#}")));
                    self.rx = None;
                    changed = true;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.answer = Some(Err("the status thread stopped".to_string()));
                    self.rx = None;
                    changed = true;
                }
            }
        }
        if !control.is_available() {
            self.rx = None;
            if !matches!(self.answer, Some(Err(_))) {
                self.answer = Some(Err("no collector".to_string()));
                changed = true;
            }
            return changed;
        }
        if self.rx.is_some() {
            return changed;
        }
        let new_sample = self.last_sample_ts != Some(sample_ts);
        let throttled = self.last_poll.is_some_and(|t| t.elapsed() < self.every);
        if self.last_poll.is_some() && (!new_sample || throttled) {
            return changed;
        }
        self.last_poll = Some(Instant::now());
        self.last_sample_ts = Some(sample_ts);
        let control = control.clone();
        let ctx = ctx.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(control.pending_rows(since));
            ctx.request_repaint();
        });
        self.rx = Some(rx);
        changed
    }
}

// ---------------------------------------------------------------------------------------------
// The component
// ---------------------------------------------------------------------------------------------

/// What the component and the readings need from the application, for one frame.
pub struct Env {
    /// Period of the view until the user chooses one.
    pub default: Period,
    /// The present instant (Unix seconds).
    pub now: f64,
    /// Size of the memory of the machine (0 until the first sample).
    pub mem_total: u64,
    /// How long the system measures are kept.
    pub tiers: Tiers,
    /// How long the measures of the programs are kept (the disk, the programs, the top
    /// consumers): it can be less than the system's.
    pub process_tiers: Tiers,
    /// Expected time between two recorded measures (s).
    pub system_every: f64,
    pub process_every: f64,
    /// Longest time a measure normally waits before it is written (s).
    pub flush_secs: f64,
    /// How long a window must stay the same before it is read: [`SETTLE`] while the mouse holds
    /// the band, nothing otherwise.
    pub settle: Duration,
    /// The zone of the clock labels: each instant is shown with the offset it had then.
    pub zone: TimeZone,
    pub db_path: PathBuf,
    pub control: Arc<dyn WriteControl>,
    inline: bool,
}

impl Env {
    pub fn new(app: &App, default: Period, now: f64, mem_total: u64) -> Self {
        let s = app.settings.read().map(|s| s.clone()).unwrap_or_default();
        // The collector cannot record more often than it samples.
        let cycle = s.background_interval_ms as f64 / 1000.0;
        Self {
            default,
            now,
            mem_total,
            tiers: s.retention.system,
            process_tiers: s.retention.process,
            system_every: s.persist_every_secs.max(cycle),
            process_every: (s.persist_process_secs as f64).max(cycle),
            flush_secs: f64::from(s.flush_interval_secs),
            settle: if app.period.holds_window() {
                SETTLE
            } else {
                Duration::ZERO
            },
            zone: app.simple.zone.clone(),
            db_path: app.db_path.clone(),
            control: app.retention_ui.write_control.clone(),
            inline: app.period.read_inline,
        }
    }
}

/// A window the user moved or resized: it replaces the one of the period.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Moved {
    span: f64,
    /// `None` follows the present.
    end: Option<f64>,
}

/// The part of the window the mouse holds.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Grip {
    Body,
    Start,
    End,
}

/// A drag on the overview band. The band itself does not move while the mouse holds the window.
#[derive(Debug, Clone, Copy)]
struct Drag {
    grip: Grip,
    band: (f64, f64),
    /// The window and the instant under the pointer when the drag started.
    window: (f64, f64),
    at: f64,
}

struct Overview {
    cpu: Vec<[f64; 2]>,
    /// The oldest measure recorded, if any.
    oldest: Option<f64>,
}

/// State of the displayed period, kept between frames.
pub struct PeriodUi {
    /// The period the user chose, remembered between launches.
    chosen: Option<Period>,
    moved: Option<Moved>,
    drag: Option<Drag>,
    /// The mouse button was down when the frame began. The band only sees the release later in
    /// the frame, after the readings were asked for.
    button_down: bool,
    /// `None` until the history was read once.
    overview: Option<Overview>,
    overview_load: Load<Overview>,
    /// Why the history could not be read for the band, if so.
    overview_error: Option<String>,
    /// CPU and memory curves of the Processes tab.
    curves: [Vec<[f64; 2]>; 2],
    curves_load: Load<[Vec<[f64; 2]>; 2]>,
    curves_shown: Shown,
    /// The waiting rows, for the simple mode and the Processes tab (the History tab asks for its
    /// own, more often).
    pending: PendingPoll,
    /// Number of times the waiting rows became known: the curves are then read again at once.
    pending_found: usize,
    /// The width the controls took on a line, with what it depends on (text size, language): the
    /// widest one seen. The band starts after it and stays where it is while the dates change.
    controls_width: Option<((u32, Lang), f32)>,
    /// The history is read on the calling thread (tests only: it makes the first frame
    /// deterministic). The application always uses a worker.
    pub read_inline: bool,
}

impl Default for PeriodUi {
    fn default() -> Self {
        Self {
            chosen: None,
            moved: None,
            drag: None,
            button_down: false,
            overview: None,
            overview_load: Load::default(),
            overview_error: None,
            curves: Default::default(),
            curves_load: Load::default(),
            curves_shown: Shown::Fresh,
            pending: PendingPoll::new(Duration::from_secs(30)),
            pending_found: 0,
            controls_width: None,
            read_inline: false,
        }
    }
}

impl PeriodUi {
    /// Tells whether the mouse button is down at the start of a frame.
    pub fn note_button(&mut self, down: bool) {
        self.button_down = down;
    }

    /// Whether the mouse holds the window: what it is changing is not worth reading yet. Not in
    /// the frame of the release, so that the window is read at once.
    fn holds_window(&self) -> bool {
        self.drag.is_some() && self.button_down
    }

    /// Writes the chosen period to `storage`.
    pub fn save(&self, storage: &mut dyn eframe::Storage) {
        match serde_json::to_string(&self.chosen) {
            Ok(text) => storage.set_string(STORAGE_KEY, text),
            Err(e) => log::warn!("cannot save the period: {e}"),
        }
    }

    /// Restores the chosen period; anything missing or damaged means nothing was chosen.
    pub fn restore(&mut self, storage: &dyn eframe::Storage) {
        self.chosen = storage
            .get_string(STORAGE_KEY)
            .and_then(|text| serde_json::from_str(&text).ok())
            .flatten();
    }

    pub fn chosen(&self) -> Option<Period> {
        self.chosen
    }

    /// Shows the last `period`, in every view, from now on.
    pub fn choose(&mut self, period: Period) {
        self.chosen = Some(period);
        self.moved = None;
    }

    /// The period in use: the chosen one, else the default of the view; the longest one the
    /// retention allows when it is longer.
    fn period(&self, env: &Env) -> Period {
        let wanted = self.chosen.unwrap_or(env.default);
        let reach = reach(&env.tiers);
        Period::ALL
            .into_iter()
            .rev()
            .find(|p| p.secs() <= reach && p.secs() <= wanted.secs())
            .unwrap_or(Period::FiveMinutes)
    }

    /// The displayed window.
    pub fn window(&self, env: &Env) -> Window {
        let (span, end) = match self.moved {
            Some(m) => (m.span, m.end),
            None => (self.period(env).secs(), None),
        };
        let reach = reach(&env.tiers);
        let span = span.min(reach);
        // Time passes: a window left at the far end of the history moves with what is kept.
        let to = end
            .unwrap_or(env.now)
            .max(env.now - reach + span)
            .min(env.now);
        Window {
            from: to - span,
            to,
            live: end.is_none(),
        }
    }

    /// Displays `from..to`, kept inside what the retention keeps. A window that ends (almost) now
    /// follows the present.
    pub fn set_window(&mut self, from: f64, to: f64, env: &Env) {
        let reach = reach(&env.tiers);
        let span = (to - from).max(MIN_SPAN).min(reach);
        let to = to.max(env.now - reach + span).min(env.now);
        let live = env.now - to <= span * 0.01;
        self.moved = Some(Moved {
            span,
            end: (!live).then_some(to),
        });
        if live && (span - self.period(env).secs()).abs() < 1.0 {
            self.moved = None;
        }
    }

    /// Asks the collector for the rows that wait to be written, when a curve needs them: the disk
    /// activity (`disk`) is only known from them, and the samples in memory stand for the system
    /// rows once they go back further than the write delay.
    pub fn poll_waiting(&mut self, ctx: &egui::Context, env: &Env, live: &[Sample], disk: bool) {
        if env.now <= 0.0 {
            return;
        }
        if !disk && memory_age(live, env.now) > env.flush_secs + 60.0 {
            self.pending.answer = None;
            return;
        }
        self.pending.every = refresh_every(self.window(env).span()).max(Duration::from_secs(30));
        let known = self.pending.rows().is_some();
        let since = self.band(env).0;
        if self.pending.poll(&env.control, since, env.now, ctx)
            && !known
            && self.pending.rows().is_some()
        {
            self.pending_found += 1;
        }
    }

    /// The waiting rows as last received.
    pub fn waiting(&self) -> Option<Arc<PendingRows>> {
        self.pending.rows()
    }

    /// The key of a reading of `window` that uses the waiting rows.
    pub fn key(&self, window: &Window) -> LoadKey {
        window.key(self.pending_found.to_string())
    }

    /// The CPU and memory curves of the displayed window (%), for the Processes tab.
    pub fn system_curves(
        &mut self,
        ctx: &egui::Context,
        env: &Env,
        live: &[Sample],
    ) -> &[Vec<[f64; 2]>; 2] {
        self.poll_waiting(ctx, env, live, false);
        let window = self.window(env);
        let query = CurveQuery::new(env, &window, self.waiting(), live);
        if query.source == Source::Memory || env.now <= 0.0 {
            self.curves = query.system(None).unwrap_or_default();
            self.curves_load = Load::default();
            self.curves_shown = Shown::Fresh;
            return &self.curves;
        }
        let key = self.key(&window);
        if self
            .curves_load
            .is_due(ctx, env, &key, refresh_every(window.span()))
        {
            self.curves_load
                .start(ctx, env, key.clone(), move |store| query.system(store));
        }
        match self.curves_load.poll() {
            Some(Ok(curves)) => self.curves = curves,
            Some(Err(e)) => log::warn!("cannot read the history: {e}"),
            None => {}
        }
        // What was read for another window, or not at all, is not drawn under this one.
        self.curves_shown = self.curves_load.shown(&key);
        if self.curves_shown != Shown::Fresh {
            self.curves = Default::default();
        }
        &self.curves
    }

    /// What the curves of [`PeriodUi::system_curves`] stand for.
    pub fn curves_shown(&self) -> &Shown {
        &self.curves_shown
    }

    /// A line under the controls when the view `own` stands for is not read yet, or when the
    /// history could not be read (for it or for the band).
    pub fn note(&self, ui: &mut egui::Ui, own: &Shown) {
        let failure = match own {
            Shown::Failed(why) => Some(why),
            _ => self.overview_error.as_ref(),
        };
        if let Some(why) = failure {
            let crit = theme::current(ui.ctx()).crit;
            let text = format!(
                "{} {}",
                theme::Level::Crit.icon(),
                tr!("period.read_error", error = why)
            );
            ui.label(RichText::new(text).small().color(crit));
        } else if *own == Shown::Reading {
            ui.label(RichText::new(tr!("period.reading")).small().weak());
        }
    }

    /// No measure was ever recorded, as far as is known. False while the first reading is under
    /// way: the answer comes at once, and a message about a missing history would only flash.
    pub fn nothing_recorded(&self) -> bool {
        if self.overview_error.is_some() {
            // Not that nothing is recorded: it cannot be read.
            return false;
        }
        match &self.overview {
            Some(overview) => overview.oldest.is_none(),
            None => self.overview_load.rx.is_none(),
        }
    }

    /// Reads the history again at the next frame.
    pub fn read_again(&mut self) {
        self.overview_load.again();
        self.curves_load.again();
    }

    /// The stretch of history shown by the overview band.
    fn band(&self, env: &Env) -> (f64, f64) {
        match self.drag {
            Some(drag) => drag.band,
            None => overview_range(
                self.window(env).range(),
                env.now,
                reach(&env.tiers),
                self.overview.as_ref().and_then(|o| o.oldest),
            ),
        }
    }

    fn refresh_overview(&mut self, ctx: &egui::Context, env: &Env, live: &[Sample]) {
        // Before the first sample the clock of the view is not known.
        if env.now <= 0.0 {
            return;
        }
        let (from, to) = self.band(env);
        let band = Window {
            from,
            to,
            live: to >= env.now,
        };
        let key = self.key(&band);
        if self
            .overview_load
            .is_due(ctx, env, &key, refresh_every(band.span()))
        {
            let query = CurveQuery::new(env, &band, self.waiting(), live);
            self.overview_load.start(ctx, env, key, move |store| {
                let curve = query.system_points(store, OVERVIEW_POINTS)?;
                Ok(Overview {
                    cpu: drawable(&curve, 0, query.system_every),
                    oldest: store.map(Store::oldest_ts).transpose()?.flatten(),
                })
            });
        }
        match self.overview_load.poll() {
            Some(Ok(overview)) => {
                self.overview = Some(overview);
                self.overview_error = None;
            }
            Some(Err(e)) => {
                log::warn!("cannot read the history: {e}");
                self.overview_error = Some(e);
            }
            None => {}
        }
    }

    /// Draws the list of periods and the overview band. Returns true when the user asked for the
    /// retention settings.
    pub fn show(&mut self, ui: &mut egui::Ui, env: &Env, live: &[Sample]) -> bool {
        self.show_with(ui, env, live, |_| {})
    }

    /// [`PeriodUi::show`], with `extra` drawn right after the list of periods, on the same row
    /// (it wraps with the controls when the panel is narrow).
    pub fn show_with(
        &mut self,
        ui: &mut egui::Ui,
        env: &Env,
        live: &[Sample],
        extra: impl FnOnce(&mut egui::Ui),
    ) -> bool {
        self.refresh_overview(ui.ctx(), env, live);
        if !self.fits_one_line(ui) {
            let open_retention = ui
                .horizontal_wrapped(|ui| self.controls(ui, env, extra))
                .inner;
            self.overview_band(ui, env);
            return open_retention;
        }
        ui.horizontal(|ui| {
            let left = ui.cursor().min.x;
            let open_retention = self.controls(ui, env, extra);
            let key = controls_key(ui);
            let taken = ui.cursor().min.x - left;
            let width = match self.controls_width {
                Some((k, w)) if k == key => w.max(taken),
                _ => taken,
            };
            self.controls_width = Some((key, width));
            ui.add_space((left + width - ui.cursor().min.x).max(0.0));
            self.overview_band(ui, env);
            open_retention
        })
        .inner
    }

    /// Whether the controls and a usable band fit on the line `ui` is at.
    pub fn fits_one_line(&self, ui: &egui::Ui) -> bool {
        room(ui) >= self.controls_width(ui) + MIN_BAND_WIDTH
    }

    /// What the controls take on a line: as measured for this text size and language, else an
    /// estimate that grows with the text.
    fn controls_width(&self, ui: &egui::Ui) -> f32 {
        match self.controls_width {
            Some((key, width)) if key == controls_key(ui) => width,
            _ => CONTROLS_WIDTH * f32::from_bits(controls_key(ui).0) / BODY_SIZE,
        }
    }

    /// The list of periods, the way back to now, and what is displayed. Returns true when the
    /// user asked for the retention settings.
    fn controls(
        &mut self,
        ui: &mut egui::Ui,
        env: &Env,
        extra: impl FnOnce(&mut egui::Ui),
    ) -> bool {
        let open_retention = self.list(ui, env);
        extra(ui);
        let window = self.window(env);
        ui.add_enabled_ui(!window.live, |ui| {
            let back = tr!("period.back_to_now");
            if theme::icon_button(ui, icons::CLOCK_COUNTER_CLOCKWISE, back).clicked() {
                self.moved = None;
            }
        });
        ui.label(window_text(&window, &env.zone));
        let detail = match source(env.now - window.from, 0.0, &env.tiers) {
            Source::Memory | Source::Raw => None,
            Source::Minute => Some(tr!("period.per_minute")),
            Source::Hour => Some(tr!("period.per_hour")),
        };
        if let Some(text) = detail {
            ui.label(RichText::new(text).small().weak())
                .on_hover_text(tr!("period.detail_hint"));
        }
        open_retention
    }

    fn list(&mut self, ui: &mut egui::Ui, env: &Env) -> bool {
        let reach = reach(&env.tiers);
        let span = self.window(env).span();
        let shown = Period::ALL
            .into_iter()
            .find(|p| (p.secs() - span).abs() < 1.0);
        let too_long = tr!("period.too_long", n = fmt_num((reach / DAY).round(), 0));
        let mut open_retention = false;
        let combo = egui::ComboBox::from_id_salt("displayed_period")
            .selected_text(shown.map_or(tr!("period.custom"), Period::label))
            .height(360.0)
            .show_ui(ui, |ui| {
                for period in Period::ALL {
                    let item = egui::Button::selectable(shown == Some(period), period.label());
                    let kept = period.secs() <= reach;
                    if ui
                        .add_enabled(kept, item)
                        .on_disabled_hover_text(&too_long)
                        .clicked()
                    {
                        self.choose(period);
                    }
                }
                if Period::ThirtyDays.secs() > reach {
                    ui.separator();
                    ui.label(RichText::new(&too_long).small());
                    open_retention = ui.link(tr!("period.open_retention")).clicked();
                }
            });
        let name = tr!("period.list");
        ui.ctx()
            .accesskit_node_builder(combo.response.id, |node| node.set_label(name));
        combo.response.on_hover_text(name);
        open_retention
    }

    /// The band: the CPU curve of a longer stretch of history, and the displayed window on it.
    fn overview_band(&mut self, ui: &mut egui::Ui, env: &Env) {
        let font = egui::TextStyle::Small.resolve(ui.style());
        let size = egui::vec2(room(ui).max(60.0), BAND_HEIGHT * font.size / SMALL_SIZE);
        let (_, rect) = ui.allocate_space(size);
        // An identity of its own: what is drawn before the band changes while it is used, and an
        // automatic one would lose the focus and the drag.
        let id = ui.scope_id().with("overview_band");
        let response = ui.interact(rect, id, Sense::click_and_drag());
        let band = self.band(env);
        let length = band.1 - band.0;
        let to_x = |ts: f64| rect.min.x + ((ts - band.0) / length) as f32 * rect.width();
        let to_ts = |x: f32| {
            let share = (x - rect.min.x) / rect.width();
            band.0 + f64::from(share.clamp(0.0, 1.0)) * length
        };
        let frame_of = |w: &Window| {
            let (a, b) = (to_x(w.from), to_x(w.to));
            // A window too short for the band keeps a visible width.
            let missing = ((HANDLE - (b - a)) / 2.0).max(0.0);
            Rect::from_x_y_ranges(a - missing..=b + missing, rect.y_range()).intersect(rect)
        };
        let grip_at = |x: f32, frame: Rect| {
            // Edges close to each other leave the middle to move the window.
            let inside = HANDLE.min(frame.width() / 4.0);
            if (frame.min.x - HANDLE..=frame.min.x + inside).contains(&x) {
                Grip::Start
            } else if (frame.max.x - inside..=frame.max.x + HANDLE).contains(&x) {
                Grip::End
            } else {
                Grip::Body
            }
        };

        // Interactions first, so that this frame already draws their result.
        let before = self.window(env);
        let centred = |ts: f64| (ts - before.span() / 2.0, ts + before.span() / 2.0);
        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            response.request_focus();
            let (from, to) = centred(to_ts(pos.x));
            self.set_window(from, to, env);
        }
        if response.drag_started()
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            let at = to_ts(origin.x);
            let frame = frame_of(&before);
            let grip = grip_at(origin.x, frame);
            let on_window = grip != Grip::Body || frame.x_range().contains(origin.x);
            self.drag = Some(Drag {
                grip,
                band,
                window: if on_window {
                    before.range()
                } else {
                    centred(at)
                },
                at,
            });
        }
        if let Some(drag) = self.drag
            && let Some(pos) = response.interact_pointer_pos()
        {
            let by = to_ts(pos.x) - drag.at;
            let (from, to) = drag.window;
            let (from, to) = match drag.grip {
                Grip::Start => ((from + by).min(to - MIN_SPAN), to),
                Grip::End => (from, (to + by).min(env.now).max(from + MIN_SPAN)),
                Grip::Body => {
                    let from = (from + by).min(band.1 - (to - from)).max(band.0);
                    (from, from + drag.window.1 - drag.window.0)
                }
            };
            self.set_window(from, to, env);
        }
        if !response.is_pointer_button_down_on() {
            self.drag = None;
        }
        if response.has_focus() {
            self.keyboard(ui, &response, env, band);
        }

        // Drawing.
        let window = self.window(env);
        let frame = frame_of(&window);
        let t = theme::current(ui.ctx());
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, theme::RADIUS_CONTROL, t.surface_alt);
        let [start, end] = band_labels(band, env.now, &env.zone);
        let stroke = Stroke::new(1.0, theme::series_style(&t, Series::Cpu).color);
        let cpu = self.overview.as_ref().map_or(&[][..], |o| &o.cpu);
        for part in segments(cpu) {
            let to_pos = |p: &[f64; 2]| {
                let up = (p[1] / 100.0).clamp(0.0, 1.0) as f32 * (rect.height() - 4.0);
                egui::pos2(to_x(p[0]), rect.max.y - 2.0 - up)
            };
            if let [alone] = part {
                painter.circle_filled(to_pos(alone), 1.0, stroke.color);
            } else {
                let line = part.iter().map(to_pos).collect();
                painter.add(egui::Shape::line(line, stroke));
            }
        }
        for (x, align, text) in [
            (rect.min.x + 6.0, Align2::LEFT_CENTER, start),
            (rect.max.x - 6.0, Align2::RIGHT_CENTER, end),
        ] {
            let at = egui::pos2(x, rect.center().y);
            let galley = painter.layout_no_wrap(text, font.clone(), t.text_muted);
            let place = align.anchor_size(at, galley.size());
            // Above the curve, on a ground that keeps the text readable.
            painter.rect_filled(place.expand(1.0), 2.0, t.surface_alt.gamma_multiply(0.85));
            painter.galley(place.min, galley, t.text_muted);
        }
        painter.rect_filled(frame, 2.0, t.accent.gamma_multiply(0.18));
        painter.rect_stroke(
            frame,
            2.0,
            Stroke::new(2.0, t.accent),
            egui::StrokeKind::Inside,
        );

        let text = tr!("period.overview", window = window_text(&window, &env.zone));
        let position = (window.to - band.0) / length * 100.0;
        response.widget_info(|| WidgetInfo::slider(true, position, &text));
        let grip = match self.drag {
            Some(drag) => Some(drag.grip),
            None => response.hover_pos().map(|pos| grip_at(pos.x, frame)),
        };
        if let Some(grip) = grip {
            ui.ctx().set_cursor_icon(match grip {
                Grip::Body => egui::CursorIcon::Grab,
                Grip::Start | Grip::End => egui::CursorIcon::ResizeHorizontal,
            });
        }
        if self.drag.is_none() {
            let hint = [&text, tr!("period.overview_hint")].join("\n");
            response.on_hover_text(hint);
        }
    }

    /// The keys of the focused band: left and right move the window, up and down lengthen and
    /// shorten it, Page up and Page down move it by its length, Home goes to the start of the
    /// band and End back to now.
    fn keyboard(&mut self, ui: &egui::Ui, response: &egui::Response, env: &Env, band: (f64, f64)) {
        let filter = egui::EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, filter));
        let window = self.window(env);
        let ((from, to), span) = (window.range(), window.span());
        let shifted = |by: f64| (from + by, to + by);
        for (key, target) in [
            (Key::ArrowLeft, shifted(-span / 4.0)),
            (Key::ArrowRight, shifted(span / 4.0)),
            (Key::PageUp, shifted(-span)),
            (Key::PageDown, shifted(span)),
            (Key::ArrowUp, (to - span * 1.5, to)),
            (Key::ArrowDown, (to - span / 1.5, to)),
            (Key::Home, (band.0, band.0 + span)),
            (Key::End, shifted(env.now - to)),
        ] {
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key)) {
                self.set_window(target.0, target.1, env);
                return;
            }
        }
    }
}

/// What the width of the controls depends on: the size of the text and the language.
fn controls_key(ui: &egui::Ui) -> (u32, Lang) {
    let body = egui::TextStyle::Body.resolve(ui.style()).size;
    (body.to_bits(), crate::i18n::lang())
}

/// The width of the line `ui` is at that can be seen: a panel whose content is wider than the
/// window (the header of the Processes tab at 900 px) reports its whole width, and what is past
/// the edge of the window cannot be used.
fn room(ui: &egui::Ui) -> f32 {
    let visible = ui.clip_rect().right() - ui.cursor().min.x;
    ui.available_width().min(visible)
}

/// The two ends of a window, with the day, in `zone`.
pub fn window_text(window: &Window, zone: &TimeZone) -> String {
    let at = |ts| format_in(ts, zone, "%d/%m %H:%M");
    tr!("period.window", from = at(window.from), to = at(window.to))
}

/// What the band writes at its two ends: the day when it covers more than a day, else the time,
/// in `zone`; "now" for an end that reaches the present.
pub fn band_labels(band: (f64, f64), now: f64, zone: &TimeZone) -> [String; 2] {
    let pattern = if band.1 - band.0 > DAY {
        "%d/%m"
    } else {
        "%H:%M"
    };
    let end = if band.1 >= now {
        tr!("period.now").to_string()
    } else {
        format_in(band.1, zone, pattern)
    };
    [format_in(band.0, zone, pattern), end]
}
