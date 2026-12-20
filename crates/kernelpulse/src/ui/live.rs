//! Live data source of the interface.
//!
//! The interface shows what the collector samples: it connects to it over local IPC, checks that
//! the program behind the socket is the real collector, and subscribes to its live state. When
//! there is no collector (or the one found is refused, or speaks another protocol version), it
//! samples the system itself for the display only: that mode never writes the history, and a
//! banner says so.
//!
//! A thread owns the [`LiveSource`] and feeds the shared state the screens read: the in-memory
//! [`History`] (graphs), the active anomalies and the collector status.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use kernelpulse_core::analyzer::{Analyzer, Anomaly};
use kernelpulse_core::config::{IgnoreRule, MAX_REFRESH_MS, MIN_REFRESH_MS, Settings};
use kernelpulse_core::history::History;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::insights::{BaselineBuilder, BaselineSet, SharedBaseline, StepOutcome};
use kernelpulse_core::ipc::client::{
    IpcClient, PeerPolicy, is_replaced_collector, is_version_mismatch,
};
use kernelpulse_core::ipc::transport::{Endpoint, IpcError};
use kernelpulse_core::ipc::{CollectorStatus, LiveState, Request, Response};
use kernelpulse_core::model::{ProcEvent, Snapshot};
use kernelpulse_core::sampler::Sampler;

/// Longest a call of [`LiveSource::latest`] waits for new data.
const SLICE: Duration = Duration::from_millis(250);
/// The status of the collector is asked again this often.
const STATUS_EVERY: Duration = Duration::from_secs(5);
/// While no collector is connected, a connection is tried again this often.
const RETRY_ABSENT: Duration = Duration::from_secs(10);
/// A refused collector, or one of another version, is looked at again less often: checking it
/// may hash its executable.
const RETRY_REJECTED: Duration = Duration::from_secs(60);
/// Pause of the loop of an own sampling while the window is hidden.
const HIDDEN_NAP: Duration = Duration::from_secs(1);
/// The usual ranges are built again this often.
const USUAL_EVERY: Duration = Duration::from_secs(3_600);
/// A build that failed (no history yet, a busy file) is looked at
/// again this often.
const USUAL_RETRY: Duration = Duration::from_secs(60);
/// How often the thread looks whether the local analysis was switched back on.
const USUAL_OFF_POLL: Duration = Duration::from_secs(2);
/// The first build starts this long after the launch, when the window and the link to the
/// collector are up.
pub const USUAL_START_DELAY: Duration = Duration::from_secs(20);
/// Work of one step of the build.
const USUAL_STEP: Duration = Duration::from_millis(25);
/// The pause after a step is at least this many times its work, so that the build takes a
/// fifth of a core at most.
const USUAL_PAUSE_FACTOR: u32 = 4;
/// The pause after a step that took almost nothing.
const USUAL_YIELD: Duration = Duration::from_millis(10);

/// How long the build rests after a step that worked for `work`.
pub fn pause_after(work: Duration) -> Duration {
    (work * USUAL_PAUSE_FACTOR).max(USUAL_YIELD)
}

/// Why the interface runs on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FallbackReason {
    /// Nobody answers on the collector's socket.
    NoCollector,
    /// Something answers, but it is not the collector (R6): never treated as absent in silence.
    PeerRejected,
    /// The collector speaks another version of the protocol (typically the one that kept
    /// running after an update): it records the history, but this interface cannot talk to it.
    /// Also the collector whose file an update replaced while it runs: it is sent nothing, since
    /// it cannot be checked, but it is the old version, not a foreign program.
    VersionMismatch,
}

/// Where the data shown comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceMode {
    /// The thread of the source has not yet looked for the collector (the first moments).
    Connecting,
    Collector,
    InProcess(FallbackReason),
    /// Frozen data (tests).
    Fixed,
}

/// How to reach the collector, and whom to accept as the collector.
#[derive(Debug, Clone)]
pub struct LiveLink {
    pub endpoint: Endpoint,
    pub policy: PeerPolicy,
}

impl LiveLink {
    /// The collector of the current user, and the programs accepted for it.
    pub fn for_current_user() -> Self {
        let env = |k: &str| std::env::var(k).ok();
        Self {
            endpoint: Endpoint::for_user(&env),
            policy: PeerPolicy::default_for_gui(&env),
        }
    }
}

/// What a source delivers for one sample.
#[derive(Debug, Clone)]
pub struct LiveView {
    pub snapshot: Snapshot,
    /// The active anomalies, when the collector computed them; `None` asks the interface to run
    /// the analyzer itself.
    pub anomalies: Option<Vec<Anomaly>>,
    pub events: Vec<ProcEvent>,
    /// Health of the collector; `None` without one.
    pub status: Option<CollectorStatus>,
}

// One instance per window, never moved around in bulk: its size does not matter.
#[allow(clippy::large_enum_variant)]
pub enum LiveSource {
    /// Not connected yet: the thread that owns the source looks for the collector on its first
    /// call of [`LiveSource::latest`], so that creating the source never waits for a collector
    /// that is slow or stuck.
    Connecting { link: LiveLink, refresh_ms: u64 },
    /// Connected to the collector.
    Collector {
        client: IpcClient,
        link: LiveLink,
        refresh_ms: u64,
        status: Option<CollectorStatus>,
        next_status: Instant,
        /// Whether the collector pushes its state to this client (off while the window is
        /// minimized or hidden).
        subscribed: bool,
    },
    /// The interface samples the system itself, for the display only: nothing is persisted.
    InProcess {
        sampler: Option<Box<Sampler>>,
        fallback: FallbackReason,
        link: LiveLink,
        refresh_ms: u64,
        next_sample: Instant,
        next_retry: Instant,
    },
    /// Frozen state (tests).
    Fixed(Box<LiveState>),
}

impl LiveSource {
    /// A source that connects to the collector of `link` later, on the thread that reads it.
    pub fn connecting(link: LiveLink, refresh_ms: u64) -> Self {
        Self::Connecting { link, refresh_ms }
    }

    /// Connects to the collector of `link`; falls back to the in-process source when there is
    /// none, or when the program behind the socket is not the expected collector.
    pub fn connect(link: &LiveLink, refresh_ms: u64) -> Self {
        match Self::try_collector(link, refresh_ms) {
            Ok(source) => source,
            Err(reason) => Self::in_process(link.clone(), refresh_ms, reason),
        }
    }

    fn try_collector(link: &LiveLink, refresh_ms: u64) -> Result<Self, FallbackReason> {
        let mut client = match IpcClient::connect(&link.endpoint, &link.policy) {
            Ok(client) => client,
            // Checked before any other refusal: the collector left running after an update in
            // place is not a foreign program, it only has to be restarted.
            Err(e) if is_replaced_collector(&e) => {
                log::warn!("the collector running was replaced by an update: {e}");
                return Err(FallbackReason::VersionMismatch);
            }
            Err(IpcError::UntrustedPeer { reason }) => {
                log::warn!("the program behind the collector socket is refused: {reason}");
                return Err(FallbackReason::PeerRejected);
            }
            Err(e) if is_version_mismatch(&e) => {
                log::warn!("the collector running is of another version: {e}");
                return Err(FallbackReason::VersionMismatch);
            }
            Err(e) => {
                log::debug!("no collector: {e}");
                return Err(FallbackReason::NoCollector);
            }
        };
        let status = match client.request(&Request::Status) {
            Ok(Response::Status(status)) => Some(status),
            Ok(_) | Err(_) => None,
        };
        let interval_ms = u32::try_from(refresh_ms).unwrap_or(u32::MAX);
        client
            .send(&Request::Subscribe { interval_ms })
            .map_err(|e| {
                log::debug!("cannot subscribe to the collector: {e}");
                FallbackReason::NoCollector
            })?;
        Ok(Self::Collector {
            client,
            link: link.clone(),
            refresh_ms,
            status,
            next_status: Instant::now() + STATUS_EVERY,
            subscribed: true,
        })
    }

    fn in_process(link: LiveLink, refresh_ms: u64, fallback: FallbackReason) -> Self {
        let sampler = match Sampler::new() {
            Ok(sampler) => Some(Box::new(sampler)),
            Err(e) => {
                log::error!("system collection failed: {e:#}");
                None
            }
        };
        let now = Instant::now();
        Self::InProcess {
            sampler,
            fallback,
            link,
            refresh_ms,
            // The first sample waits one interval: CPU use is a difference between two reads.
            next_sample: now + refresh_interval(refresh_ms),
            next_retry: now + retry_delay(fallback),
        }
    }

    pub fn mode(&self) -> SourceMode {
        match self {
            Self::Connecting { .. } => SourceMode::Connecting,
            Self::Collector { .. } => SourceMode::Collector,
            Self::InProcess { fallback, .. } => SourceMode::InProcess(*fallback),
            Self::Fixed(_) => SourceMode::Fixed,
        }
    }

    /// How the collector is reached, when the source is connected to it.
    pub fn collector_link(&self) -> Option<&LiveLink> {
        match self {
            // While looking for it, maintenance is asked of the collector (and fails if there is
            // none): never done behind the back of one that may be running.
            Self::Collector { link, .. } | Self::Connecting { link, .. } => Some(link),
            _ => None,
        }
    }

    /// The refresh interval of the interface changed.
    pub fn set_refresh_ms(&mut self, new_ms: u64) {
        match self {
            Self::Collector {
                client,
                refresh_ms,
                subscribed,
                ..
            } if *refresh_ms != new_ms => {
                *refresh_ms = new_ms;
                if *subscribed {
                    let interval_ms = u32::try_from(new_ms).unwrap_or(u32::MAX);
                    // A failure shows at the next read.
                    let _ = client.send(&Request::Subscribe { interval_ms });
                }
            }
            Self::InProcess { refresh_ms, .. } | Self::Connecting { refresh_ms, .. } => {
                *refresh_ms = new_ms;
            }
            _ => {}
        }
    }

    /// Starts or stops the flow of live states from the collector: nobody looks at them while
    /// the window is minimized or hidden. Only a change sends something. Resuming asks for the
    /// current state, which the collector answers at once.
    pub fn set_subscribed(&mut self, on: bool) {
        if let Self::Collector {
            client,
            refresh_ms,
            subscribed,
            ..
        } = self
            && *subscribed != on
        {
            *subscribed = on;
            let request = if on {
                Request::Subscribe {
                    interval_ms: u32::try_from(*refresh_ms).unwrap_or(u32::MAX),
                }
            } else {
                Request::Unsubscribe
            };
            // A failure shows at the next read.
            let _ = client.send(&request);
        }
    }

    /// New data, if any arrived. Waits at most a quarter of a second, so that a thread calling
    /// it in a loop stays responsive. Switches by itself: to the in-process source when the
    /// collector goes away, back to the collector when one shows up.
    pub fn latest(&mut self) -> Option<LiveView> {
        let mut replacement = None;
        let view = match self {
            Self::Connecting { link, refresh_ms } => {
                replacement = Some(Self::connect(link, *refresh_ms));
                None
            }
            Self::Collector {
                client,
                link,
                refresh_ms,
                status,
                next_status,
                ..
            } => {
                let (view, lost) = poll_collector(client, status, next_status);
                if lost {
                    replacement = Some(Self::in_process(
                        link.clone(),
                        *refresh_ms,
                        FallbackReason::NoCollector,
                    ));
                }
                view
            }
            Self::InProcess {
                sampler,
                fallback,
                link,
                refresh_ms,
                next_sample,
                next_retry,
            } => {
                let now = Instant::now();
                if now >= *next_retry {
                    match Self::try_collector(link, *refresh_ms) {
                        Ok(source) => replacement = Some(source),
                        Err(reason) => {
                            *fallback = reason;
                            *next_retry = now + retry_delay(reason);
                        }
                    }
                    None
                } else if now < *next_sample {
                    std::thread::sleep((*next_sample - now).min(SLICE));
                    None
                } else {
                    *next_sample = now + refresh_interval(*refresh_ms);
                    sampler.as_mut().map(|s| LiveView {
                        snapshot: s.sample(),
                        anomalies: None,
                        events: Vec::new(),
                        status: None,
                    })
                }
            }
            // The data never changes: it was applied once, when the source was set up.
            Self::Fixed(_) => None,
        };
        if let Some(next) = replacement {
            *self = next;
        }
        view
    }
}

/// The interval between two samples of an own sampling.
pub fn refresh_interval(refresh_ms: u64) -> Duration {
    Duration::from_millis(refresh_ms.clamp(MIN_REFRESH_MS, MAX_REFRESH_MS))
}

fn retry_delay(reason: FallbackReason) -> Duration {
    match reason {
        FallbackReason::NoCollector => RETRY_ABSENT,
        // Checking the program behind the socket again may hash its executable.
        FallbackReason::PeerRejected | FallbackReason::VersionMismatch => RETRY_REJECTED,
    }
}

/// Reads what the collector sent. The second value is true when the connection is lost.
fn poll_collector(
    client: &mut IpcClient,
    status: &mut Option<CollectorStatus>,
    next_status: &mut Instant,
) -> (Option<LiveView>, bool) {
    if Instant::now() >= *next_status {
        *next_status = Instant::now() + STATUS_EVERY;
        if client.send(&Request::Status).is_err() {
            return (None, true);
        }
    }
    let mut newest: Option<(Snapshot, Vec<Anomaly>)> = None;
    let mut events = Vec::new();
    let mut wait = SLICE;
    loop {
        match client.recv(wait) {
            Ok(Some(Response::Live {
                snapshot,
                anomalies,
                events: fresh,
            })) => {
                // Several samples may be waiting (the screen was busy): keep the last state, and
                // every event.
                newest = Some((snapshot, anomalies));
                events.extend(fresh);
                wait = Duration::from_millis(1);
            }
            Ok(Some(Response::Status(fresh))) => *status = Some(fresh),
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(e) => {
                log::debug!("the collector connection is lost: {e}");
                return (finish_view(newest, events, status), true);
            }
        }
    }
    (finish_view(newest, events, status), false)
}

fn finish_view(
    newest: Option<(Snapshot, Vec<Anomaly>)>,
    events: Vec<ProcEvent>,
    status: &Option<CollectorStatus>,
) -> Option<LiveView> {
    newest.map(|(snapshot, anomalies)| LiveView {
        snapshot,
        anomalies: Some(anomalies),
        events,
        status: status.clone(),
    })
}

/// How long, after the user ignores a program, the alerts it covers stay hidden from what the
/// collector publishes: its identity lookup (hashing a file) may answer late.
const IGNORE_GRACE: Duration = Duration::from_secs(60);

/// State shared between the thread that reads the source and the screens.
pub struct Shared {
    pub snapshot: Snapshot,
    pub history: History,
    pub analyzer: Analyzer,
    /// The history could not be written (reported by the collector).
    pub store_error: Option<String>,
    pub mode: SourceMode,
    /// Health of the collector, when one is connected.
    pub status: Option<CollectorStatus>,
    /// How the collector is reached, when one is connected.
    pub link: Option<LiveLink>,
    /// Rules just added by the user, with the time until which the collector's alerts they cover
    /// are hidden.
    recent_ignores: Vec<(IgnoreRule, Instant)>,
}

impl Shared {
    fn new(window_secs: f64) -> Self {
        Self {
            snapshot: Snapshot::default(),
            history: History::new(window_secs),
            analyzer: Analyzer::new(),
            store_error: None,
            mode: SourceMode::Fixed,
            status: None,
            link: None,
            recent_ignores: Vec::new(),
        }
    }

    /// Stops hiding for the rule the user just removed.
    pub fn remove_ignore_rule(&mut self, rule: &IgnoreRule) {
        self.recent_ignores.retain(|(r, _)| r != rule);
    }

    /// Hides at once what the new ignore rule `rule` covers, and keeps hiding it for
    /// [`IGNORE_GRACE`] from `now` when the collector's alerts are applied.
    pub fn hide_program(&mut self, rule: &IgnoreRule, now: Instant) {
        self.analyzer.hide_program(&self.history, rule);
        self.recent_ignores.push((rule.clone(), now + IGNORE_GRACE));
    }

    /// Takes one sample into the shared state: feeds the in-memory history, and the anomalies
    /// either come from the collector or are computed here.
    fn apply(&mut self, view: LiveView, cfg: &Settings) {
        self.apply_at(view, cfg, Instant::now());
    }

    fn apply_at(&mut self, view: LiveView, cfg: &Settings, now: Instant) {
        self.history.window_secs = cfg.memory_window_secs;
        let interval_secs = match &view.status {
            Some(status) => f64::from(status.interval_ms) / 1000.0,
            None => cfg.refresh_ms.max(MIN_REFRESH_MS) as f64 / 1000.0,
        };
        self.history.set_expected_interval(interval_secs);
        let events = self.history.push(&view.snapshot);
        match view.anomalies {
            Some(active) => {
                self.analyzer.active = active;
                // `cfg` may predate the click: a rule is forgotten by its removal or its delay.
                self.recent_ignores.retain(|(_, until)| *until > now);
                for (rule, _) in &self.recent_ignores {
                    self.analyzer.hide_program(&self.history, rule);
                }
            }
            None => {
                self.analyzer
                    .run(&self.history, &events, view.snapshot.system.mem_total, cfg);
            }
        }
        self.store_error = view.status.as_ref().and_then(|s| s.store_error.clone());
        self.snapshot = view.snapshot;
        self.status = view.status;
    }

    fn set_source(&mut self, source: &LiveSource) {
        self.mode = source.mode();
        self.link = source.collector_link().cloned();
        if !matches!(self.mode, SourceMode::Collector) {
            self.status = None;
            self.store_error = None;
        }
    }
}

/// Whether somebody can see the window. Shared between the screens, which set it from the state
/// of the window, and the thread that reads the source: when it is off, nothing is sampled or
/// pushed and no repaint is requested, so a minimized interface costs next to nothing.
#[derive(Debug, Clone)]
pub struct Visibility(Arc<AtomicBool>);

impl Visibility {
    /// Visible, as a window is when it opens.
    pub fn new() -> Self {
        Self(Arc::new(AtomicBool::new(true)))
    }

    pub fn set(&self, visible: bool) {
        self.0.store(visible, Ordering::Relaxed);
    }

    pub fn is_visible(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// `ctx.request_repaint()`, unless the window is minimized or hidden.
    pub fn request_repaint(&self, ctx: &eframe::egui::Context) {
        if self.is_visible() {
            ctx.request_repaint();
        }
    }

    /// `ctx.request_repaint_after(after)`, unless the window is minimized or hidden.
    pub fn request_repaint_after(&self, ctx: &eframe::egui::Context, after: Duration) {
        if self.is_visible() {
            ctx.request_repaint_after(after);
        }
    }
}

impl Default for Visibility {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Collector {
    pub shared: Arc<Mutex<Shared>>,
    pub paused: Arc<AtomicBool>,
    /// Set from the state of the window; read by the thread of the source.
    pub visible: Visibility,
    /// What is usual for each program, built on a thread of its own from the history at
    /// `db_path` and again every hour; empty until the first build is done.
    pub baseline: SharedBaseline,
}

impl Collector {
    /// Starts the thread that reads `source`, and the one that builds the usual ranges from the
    /// history at `db_path`.
    pub fn spawn(
        settings: Arc<RwLock<Settings>>,
        ctx: eframe::egui::Context,
        source: LiveSource,
        db_path: PathBuf,
    ) -> Self {
        let collector =
            Self::without_thread(source_window(&settings), &source, Snapshot::default());
        let (shared, paused, visible, baseline) = (
            collector.shared.clone(),
            collector.paused.clone(),
            collector.visible.clone(),
            collector.baseline.clone(),
        );
        spawn_baseline_worker(db_path, settings.clone(), baseline.clone());
        std::thread::Builder::new()
            .name("live-source".into())
            .spawn(move || {
                run(
                    source, &shared, &paused, &visible, &settings, &baseline, &ctx,
                )
            })
            .expect("failed to start the live source thread");
        collector
    }

    /// The shared state for `source`, without a thread, for the GUI tests: a `Fixed` source is
    /// applied once, with any other source `seed` is shown and nothing is sampled.
    pub fn without_thread(window_secs: f64, source: &LiveSource, seed: Snapshot) -> Self {
        let mut shared = Shared::new(window_secs);
        shared.set_source(source);
        let view = match source {
            LiveSource::Fixed(state) => LiveView {
                snapshot: state.snapshot.clone(),
                anomalies: Some(state.anomalies.clone()),
                events: state.events.clone(),
                status: None,
            },
            _ => LiveView {
                snapshot: seed,
                anomalies: Some(Vec::new()),
                events: Vec::new(),
                status: None,
            },
        };
        shared.apply(view, &Settings::default());
        Self {
            shared: Arc::new(Mutex::new(shared)),
            paused: Arc::new(AtomicBool::new(false)),
            visible: Visibility::new(),
            baseline: SharedBaseline::default(),
        }
    }
}

/// The usual ranges of the history at `db_path`, opened for reading, a bounded step at a time
/// with a pause of at least four times its work after each: the thread that calls it never
/// holds a core. It uses the same builder as the collector, which keeps its own copy of the set
/// (the two are not shared over the link). An error (no history yet, a busy file) leaves the
/// caller with the set it has.
pub fn build_usual(db_path: &Path) -> anyhow::Result<BaselineSet> {
    let store = Store::open_read_only(db_path)?;
    let mut builder = BaselineBuilder::new();
    loop {
        let started = Instant::now();
        if builder.step(&store, USUAL_STEP)? == StepOutcome::Done {
            return Ok(builder.finish());
        }
        std::thread::sleep(pause_after(started.elapsed()));
    }
}

/// Starts the thread that builds the usual ranges, [`USUAL_START_DELAY`] after the launch and
/// again every hour; see [`spawn_baseline_worker_after`].
pub fn spawn_baseline_worker(
    db_path: PathBuf,
    settings: Arc<RwLock<Settings>>,
    shared: SharedBaseline,
) {
    spawn_baseline_worker_after(USUAL_START_DELAY, db_path, settings, shared);
}

/// Starts the thread that builds the usual ranges `start_delay` after the launch and again every
/// hour, never on the thread of the interface and only while the local analysis is on. The
/// finished set replaces the one in `shared`. The thread keeps its normal I/O priority: it reads
/// a few megabytes, paced (see [`pause_after`]), and an idle I/O class starves it for minutes on
/// a busy disk, which leaves the screens without a range.
pub fn spawn_baseline_worker_after(
    start_delay: Duration,
    db_path: PathBuf,
    settings: Arc<RwLock<Settings>>,
    shared: SharedBaseline,
) {
    let worker = std::thread::Builder::new()
        .name("usual-ranges".into())
        .spawn(move || {
            std::thread::sleep(start_delay);
            loop {
                let enabled = settings.read().map(|s| s.insights.enabled).unwrap_or(true);
                let wait = if !enabled {
                    USUAL_OFF_POLL
                } else {
                    match build_usual(&db_path) {
                        Ok(set) => {
                            shared.set(Arc::new(set));
                            USUAL_EVERY
                        }
                        Err(e) => {
                            log::debug!("the usual ranges could not be built: {e:#}");
                            USUAL_RETRY
                        }
                    }
                };
                std::thread::sleep(wait);
            }
        });
    if let Err(e) = worker {
        log::warn!("the thread of the usual ranges did not start: {e}");
    }
}

fn source_window(settings: &RwLock<Settings>) -> f64 {
    settings
        .read()
        .map(|s| s.memory_window_secs)
        .unwrap_or(600.0)
}

fn run(
    mut source: LiveSource,
    shared: &Mutex<Shared>,
    paused: &AtomicBool,
    visible: &Visibility,
    settings: &RwLock<Settings>,
    baseline: &SharedBaseline,
    ctx: &eframe::egui::Context,
) {
    let mut mode = source.mode();
    loop {
        let cfg = settings.read().map(|s| s.clone()).unwrap_or_default();
        source.set_refresh_ms(cfg.refresh_ms);
        let watched = visible.is_visible();
        // A minimized or hidden window has no use for the live states: the collector stops
        // pushing them, and resumes with the current one when the window comes back.
        source.set_subscribed(watched);
        let view = if !watched {
            // Keep reading from the collector (its answers, a lost connection) but show
            // nothing; an own sampling stops, and no repaint is requested.
            if matches!(
                source,
                LiveSource::Collector { .. } | LiveSource::Connecting { .. }
            ) {
                let _ = source.latest();
            } else {
                std::thread::sleep(HIDDEN_NAP);
            }
            None
        } else if paused.load(Ordering::Relaxed) {
            // Frozen display: keep reading from the collector so that it does not see a stuck
            // client, but show nothing new; an own sampling simply stops.
            if matches!(
                source,
                LiveSource::Collector { .. } | LiveSource::Connecting { .. }
            ) {
                let _ = source.latest();
            } else {
                std::thread::sleep(SLICE);
            }
            None
        } else {
            source.latest()
        };
        let changed = source.mode() != mode;
        if changed || view.is_some() {
            let Ok(mut state) = shared.lock() else { return };
            if changed {
                mode = source.mode();
                state.set_source(&source);
            }
            if let Some(view) = view {
                // The analyzer of an own sampling judges the alerts with the latest ranges.
                state.analyzer.set_usual(baseline.get());
                state.apply(view, &cfg);
            }
            drop(state);
            visible.request_repaint(ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernelpulse_core::analyzer::{AnomalyKind, Severity};
    use kernelpulse_core::config::{IgnoreBinding, IgnoreRule};
    use kernelpulse_core::model::{ProcInfo, ProcState};

    const EXE: &str = "/opt/tool/tool";

    fn view(alerts: Vec<Anomaly>) -> LiveView {
        let process = ProcInfo {
            pid: 7,
            ppid: Some(1),
            name: "tool".into(),
            exe: Some(EXE.into()),
            cmd: vec![],
            user: None,
            state: ProcState::Sleeping,
            cpu: 0.0,
            mem: 0,
            vmem: 0,
            threads: None,
            read_bps: 0.0,
            write_bps: 0.0,
            start_time: 1,
            run_time: 0,
            nice: None,
        };
        LiveView {
            snapshot: Snapshot {
                processes: vec![process],
                ..Snapshot::default()
            },
            anomalies: Some(alerts),
            events: vec![],
            status: None,
        }
    }

    fn alert(kind: AnomalyKind) -> Anomaly {
        Anomaly {
            pid: 7,
            name: "tool".into(),
            kind,
            severity: Severity::Warning,
            message: String::new(),
            since: 1.0,
        }
    }

    fn rule() -> IgnoreRule {
        IgnoreRule {
            display_name: "tool".into(),
            exe_path: EXE.into(),
            binding: IgnoreBinding::Sha256("ab".repeat(32)),
            kind: None,
        }
    }

    fn kinds(shared: &Shared) -> Vec<AnomalyKind> {
        shared.analyzer.active.iter().map(|a| a.kind).collect()
    }

    #[test]
    fn a_late_collector_message_does_not_bring_back_an_ignored_alert() {
        let both = || {
            view(vec![
                alert(AnomalyKind::MemoryHog),
                alert(AnomalyKind::Impersonation),
            ])
        };
        let mut shared = Shared::new(600.0);
        let cfg = Settings {
            ignore: vec![rule()],
            ..Settings::default()
        };
        let now = Instant::now();
        shared.apply_at(both(), &cfg, now);
        shared.hide_program(&rule(), now);
        // The collector, still hashing the file, publishes the alert again.
        shared.apply_at(both(), &cfg, now + Duration::from_secs(5));
        assert_eq!(kinds(&shared), vec![AnomalyKind::Impersonation]);
        // Long after, the collector is the authority again.
        shared.apply_at(both(), &cfg, now + IGNORE_GRACE + Duration::from_secs(1));
        assert_eq!(kinds(&shared).len(), 2);
        // The message was read with the settings from before the click: still hidden.
        let mut shared = Shared::new(600.0);
        shared.apply_at(both(), &cfg, now);
        shared.hide_program(&rule(), now);
        shared.apply_at(both(), &Settings::default(), now + Duration::from_secs(5));
        assert_eq!(kinds(&shared), vec![AnomalyKind::Impersonation]);
        shared.apply_at(both(), &cfg, now + Duration::from_secs(6));
        assert_eq!(kinds(&shared), vec![AnomalyKind::Impersonation]);
        // A rule the user removes hides nothing at the next message.
        shared.remove_ignore_rule(&rule());
        shared.apply_at(both(), &Settings::default(), now + Duration::from_secs(7));
        assert_eq!(kinds(&shared).len(), 2);
    }
}
