//! Diagnostic tab: hardware inventory, activity (CPU, memory, disks, network), which metrics are
//! available, health of the collector and of the history database, state of the AI provider and
//! a copyable report.
//!
//! The screen is a function of plain data ([`DiagnosticInput`]) plus a small state
//! ([`DiagnosticUi`]) that owns the only thing that is not instantaneous: the AI provider check,
//! which reads the keyring and may reach the network, so it always runs on a worker thread.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use eframe::egui::{self, RichText};

use super::ai_view::{error_text, provider_name};
use super::help::next_step::{ErrorKind, next_step, with_next_step};
use super::help::{HelpTopic, TableTopic, help_icon};
use super::{icons, theme, widgets};
use crate::i18n;
use crate::tr;
use kernelpulse_ai::keys::{KeyringStore, MemoryStore, SecretStore, get_key_or_env};
use kernelpulse_ai::{AiProvider, ProviderKind, claude_cli, factory};
use kernelpulse_core::config::Settings;
use kernelpulse_core::diag::{CapStatus, Capability, Inventory};
use kernelpulse_core::history::store::Store;
use kernelpulse_core::ipc::CollectorStatus;
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::SystemStats;

use super::live::{FallbackReason, SourceMode};

/// Builds the provider to test (replaces `factory::build`; tests inject fake providers).
pub type ProviderBuilder =
    Arc<dyn Fn(&Settings, Lang) -> anyhow::Result<Box<dyn AiProvider>> + Send + Sync>;
/// Reads an environment variable (injected so that tests do not depend on the machine).
pub type EnvReader = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;
/// Locates the Claude Code executable.
pub type CliDetector = Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>;

/// How long a frame waits before looking again at a running AI job.
const JOB_POLL: Duration = Duration::from_millis(100);
/// Width of one CPU meter, in points.
const CORE_METER_WIDTH: f32 = 90.0;
/// Room one CPU meter takes with its label and value, in points.
const CORE_CELL_WIDTH: f32 = 230.0;

/// Size of the history database and the date of its last purge.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DbInfo {
    /// `None` when there is no database file yet.
    pub size_bytes: Option<u64>,
    /// Unix seconds of the last complete maintenance run, `None` when there was none.
    pub last_maintenance_ts: Option<f64>,
    /// Why the file could not be read, when it is there and could not.
    pub error: Option<String>,
}

impl DbInfo {
    /// A database that could not be read, which is not the same as no database.
    pub fn unreadable(error: impl std::fmt::Display) -> Self {
        Self {
            error: Some(error.to_string()),
            ..Self::default()
        }
    }
}

/// Reads the size and the last purge of the database at `path`, read only. Does a bit of disk
/// work: call it now and then, not on every frame.
pub fn read_db_info(path: &Path) -> DbInfo {
    let read = || -> anyhow::Result<DbInfo> {
        if !path.try_exists()? {
            return Ok(DbInfo::default());
        }
        let store = Store::open_read_only(path)?;
        Ok(DbInfo {
            size_bytes: Some(store.size_bytes()?),
            last_maintenance_ts: store.last_maintenance_ts()?,
            error: None,
        })
    };
    read().unwrap_or_else(|e| DbInfo::unreadable(format!("{e:#}")))
}

/// Most bytes of the stored statistics that are parsed (a larger value is not ours).
const MAX_NOTIFY_STATS_BYTES: usize = 64 * 1024;

/// What the notification policy did, as the collector wrote it to the database (`notify_stats`
/// in `meta`, refreshed once an hour). Totals since `since`, not a sliding window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NotifyStats {
    /// When the counters started (Unix seconds).
    pub since: f64,
    /// When they were written (Unix seconds).
    pub updated: f64,
    /// Messages shown, digests included.
    pub sent: u64,
    /// Problems that went to a summary instead of a message of their own.
    pub grouped: u64,
    /// Critical anomalies put aside during a grace period.
    pub deferred: u64,
    /// Anomalies not notified, by reason, in a stable order.
    pub suppressed: Vec<(String, u64)>,
}

/// The notification statistics, when the collector has written some.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NotifyInfo {
    pub stats: Option<NotifyStats>,
}

impl NotifyInfo {
    /// Reads the JSON the collector stores. Anything that is too large, not JSON or not the
    /// expected shape is treated as absent, never as an error.
    pub fn parse(json: &str) -> Option<Self> {
        if json.len() > MAX_NOTIFY_STATS_BYTES {
            return None;
        }
        let v: serde_json::Value = serde_json::from_str(json).ok()?;
        let count = |key: &str| v.get(key).and_then(serde_json::Value::as_u64).unwrap_or(0);
        let time = |key: &str| {
            v.get(key)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0)
        };
        let mut suppressed: Vec<(String, u64)> = v
            .get("suppressed")
            .and_then(serde_json::Value::as_object)
            .map(|m| {
                m.iter()
                    .filter_map(|(k, n)| Some((k.clone(), n.as_u64()?)))
                    .collect()
            })
            .unwrap_or_default();
        suppressed.sort();
        Some(Self {
            stats: Some(NotifyStats {
                since: time("since"),
                updated: time("updated"),
                sent: count("sent"),
                grouped: count("grouped"),
                deferred: count("deferred"),
                suppressed,
            }),
        })
    }
}

/// Reads the notification statistics of the database at `path`, read only. Does a bit of disk
/// work: call it now and then, not on every frame.
pub fn read_notify_info(path: &Path) -> NotifyInfo {
    if !path.exists() {
        return NotifyInfo::default();
    }
    Store::open_read_only(path)
        .ok()
        .and_then(|store| store.meta_get("notify_stats").ok().flatten())
        .and_then(|json| NotifyInfo::parse(&json))
        .unwrap_or_default()
}

/// Why there is nothing to show of what is read from the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unread {
    /// The first reading runs.
    Running,
    Failed,
}

/// Everything the screen shows, gathered by the caller.
#[derive(Debug, Clone)]
pub struct DiagnosticInput {
    pub inventory: Inventory,
    pub system: SystemStats,
    pub capabilities: Vec<Capability>,
    pub source: SourceMode,
    /// Health reported by the collector, when one is connected.
    pub status: Option<CollectorStatus>,
    pub db: DbInfo,
    /// What the notification policy did, as the collector wrote it.
    pub notify: NotifyInfo,
    /// When the inventory, the capabilities, the database and the notifications were read (Unix
    /// seconds), or why they were not. The rest comes from the running samples.
    pub read_at: Result<f64, Unread>,
    /// The display is paused: the samples are no longer the current ones.
    pub paused: bool,
    /// Current time (Unix seconds), injected so that the ages shown are deterministic.
    pub now: f64,
}

/// State of the AI provider, as far as it is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiState {
    /// Not read yet.
    Unknown,
    /// No key (or no Claude Code) for the selected provider.
    NotConfigured,
    /// A key (or Claude Code) is there; reachability has not been checked.
    Configured,
    Checking,
    /// The provider answered; the text says what was reached.
    Reachable(String),
    /// The provider could not be reached or refused the credentials; the text says why.
    Unreachable(String),
}

/// Result of a worker job.
enum Probe {
    NotConfigured,
    Configured,
    Reachable(String),
    Unreachable(anyhow::Error),
}

/// What the AI check reads from the machine, injectable.
#[derive(Clone)]
struct Backend {
    store: Arc<dyn SecretStore>,
    env: EnvReader,
    detect_cli: CliDetector,
    builder: Option<ProviderBuilder>,
}

impl Backend {
    fn production() -> Self {
        Self {
            store: Arc::new(KeyringStore),
            env: Arc::new(|name| std::env::var(name).ok()),
            detect_cli: Arc::new(claude_cli::ClaudeCliProvider::detect),
            builder: None,
        }
    }

    /// Whether the selected provider has what it needs (keyring, environment and PATH reads:
    /// worker thread only).
    fn configured(&self, kind: ProviderKind) -> bool {
        match kind {
            ProviderKind::ClaudeCodeCli => (self.detect_cli)().is_some(),
            _ => get_key_or_env(&*self.store, kind, &*self.env)
                .ok()
                .flatten()
                .is_some(),
        }
    }

    fn probe(&self, settings: &Settings, lang: Lang, reach: bool) -> Probe {
        if !self.configured(settings.ai_provider) {
            return Probe::NotConfigured;
        }
        if !reach {
            return Probe::Configured;
        }
        let provider = match &self.builder {
            Some(build) => build(settings, lang),
            None => factory::build(settings, &*self.store, &*self.env, lang),
        };
        match provider.and_then(|p| p.test_connection()) {
            Ok(detail) => Probe::Reachable(detail),
            Err(e) => Probe::Unreachable(e),
        }
    }
}

/// State of the diagnostic tab.
pub struct DiagnosticUi {
    backend: Backend,
    state: AiState,
    /// Provider the current `state` was read for.
    probed: Option<ProviderKind>,
    job: Option<Receiver<Probe>>,
    /// Frame in which the AI section was last drawn: a gap means the tab was left and shown
    /// again, and the keys or the Claude Code installation may have changed meanwhile.
    last_shown_frame: Option<u64>,
    /// The report was just copied.
    copied: bool,
    /// The background tasks of the collector.
    pub jobs: super::jobs_view::JobsPanel,
}

impl Default for DiagnosticUi {
    fn default() -> Self {
        Self {
            backend: Backend::production(),
            state: AiState::Unknown,
            probed: None,
            job: None,
            last_shown_frame: None,
            copied: false,
            jobs: super::jobs_view::JobsPanel::default(),
        }
    }
}

impl DiagnosticUi {
    /// State of the AI provider.
    pub fn ai_state(&self) -> &AiState {
        &self.state
    }

    /// Replaces the key store (tests).
    pub fn set_store(&mut self, store: Arc<dyn SecretStore>) {
        self.backend.store = store;
        self.reset_ai();
    }

    /// Replaces the environment reader (tests).
    pub fn set_env(&mut self, env: EnvReader) {
        self.backend.env = env;
        self.reset_ai();
    }

    /// Replaces the Claude Code detection (tests).
    pub fn set_cli_detector(&mut self, detect: CliDetector) {
        self.backend.detect_cli = detect;
        self.reset_ai();
    }

    /// Replaces the provider factory (tests inject fake providers).
    pub fn set_provider_builder(&mut self, builder: ProviderBuilder) {
        self.backend.builder = Some(builder);
    }

    /// Keeps the AI section away from the keyring, the environment and the programs of the
    /// machine (tests of the whole application).
    pub(super) fn isolate(&mut self) {
        self.set_store(Arc::new(MemoryStore::default()));
        self.set_env(Arc::new(|_| None));
        self.set_cli_detector(Arc::new(|| None));
    }

    fn reset_ai(&mut self) {
        self.state = AiState::Unknown;
        self.probed = None;
    }

    /// Runs a probe on a worker thread; the interface is repainted when it ends.
    fn spawn(&mut self, ctx: &egui::Context, settings: &Settings, lang: Lang, reach: bool) {
        let backend = self.backend.clone();
        let kind = settings.ai_provider;
        let settings = settings.clone();
        let ctx = ctx.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(backend.probe(&settings, lang, reach));
            ctx.request_repaint();
        });
        self.state = if reach {
            AiState::Checking
        } else {
            AiState::Unknown
        };
        self.probed = Some(kind);
        self.job = Some(rx);
    }

    /// Collects the result of the worker job, if it is done.
    fn poll(&mut self) {
        let Some(rx) = &self.job else { return };
        let probe = match rx.try_recv() {
            Ok(probe) => probe,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.job = None;
                self.state = AiState::Unreachable(tr!("diagnostic.ai.worker_stopped").to_string());
                return;
            }
        };
        self.job = None;
        self.state = match probe {
            Probe::NotConfigured => AiState::NotConfigured,
            Probe::Configured => AiState::Configured,
            Probe::Reachable(detail) => AiState::Reachable(detail),
            Probe::Unreachable(e) => AiState::Unreachable(error_text(&e)),
        };
    }
}

// ---------------------------------------------------------------------------------------------
// Texts shared by the screen and the report

/// Translation of `{prefix}.{key}`, or the `unknown` template (with `{key}`) for a key the
/// catalog does not know, so that a raw key never reaches the screen alone.
fn translate_key(prefix: &str, key: &str, unknown: &'static str) -> String {
    match i18n::tr_dynamic(&format!("{prefix}.{key}")) {
        Some(text) => text.to_string(),
        None => i18n::tr_args(unknown, &[("key", key.to_string())]),
    }
}

fn metric_text(metric: &str) -> String {
    translate_key("diagnostic.metric", metric, "diagnostic.metric.unknown")
}

fn reason_text(reason: &str) -> String {
    translate_key("diagnostic.reason", reason, "diagnostic.reason.unknown")
}

fn warning_text(warning: &str) -> String {
    translate_key("diagnostic.warning", warning, "diagnostic.warning.unknown")
}

fn cap_status_text(status: CapStatus) -> &'static str {
    match status {
        CapStatus::Available => tr!("diagnostic.cap.available"),
        CapStatus::Partial => tr!("diagnostic.cap.partial"),
        CapStatus::Unavailable => tr!("diagnostic.cap.unavailable"),
        CapStatus::Unknown => tr!("diagnostic.cap.unknown"),
    }
}

fn cap_level(status: CapStatus) -> theme::Level {
    match status {
        CapStatus::Available => theme::Level::Ok,
        CapStatus::Partial => theme::Level::Warn,
        CapStatus::Unavailable | CapStatus::Unknown => theme::Level::Info,
    }
}

/// Date and time of a Unix timestamp, in the local time zone.
fn fmt_when(ts: f64) -> String {
    super::local_time::format_local(ts, "%Y-%m-%d %H:%M")
}

/// When the machine was read, and whether the rest is live.
fn read_at_line(input: &DiagnosticInput) -> String {
    let read = match input.read_at {
        Ok(ts) => tr!(
            "diagnostic.read_at",
            when = super::local_time::format_local(ts, "%Y-%m-%d %H:%M:%S")
        ),
        Err(_) => tr!("diagnostic.read_none").to_string(),
    };
    let rest = if input.paused {
        tr!("diagnostic.paused")
    } else {
        tr!("diagnostic.live")
    };
    format!("{read} {rest}")
}

/// `lines`, or the one that says why the machine was not read.
fn if_read(input: &DiagnosticInput, lines: impl FnOnce() -> Vec<String>) -> Vec<String> {
    match input.read_at {
        Ok(_) => lines(),
        Err(Unread::Running) => vec![tr!("diagnostic.reading").to_string()],
        Err(Unread::Failed) => vec![tr!("diagnostic.unread").to_string()],
    }
}

/// A name the system gave, or the words that say it gave none.
fn given(name: &str) -> &str {
    if name.trim().is_empty() {
        tr!("diagnostic.not_measured")
    } else {
        name
    }
}

/// Lines describing the machine. What the system did not give is said, never shown as zero.
fn inventory_lines(inv: &Inventory) -> Vec<String> {
    let mut lines = vec![
        tr!("diagnostic.inv.host", name = given(&inv.host_name)),
        tr!("diagnostic.inv.os", name = given(&inv.os_name)),
        tr!(
            "diagnostic.inv.kernel",
            name = given(inv.kernel.as_deref().unwrap_or_default())
        ),
        tr!("diagnostic.inv.cpu", name = given(&inv.cpu.model)),
    ];
    lines.push(if inv.cpu.logical_cores > 0 {
        tr!(
            "diagnostic.inv.cores",
            physical = inv.cpu.physical_cores,
            logical = inv.cpu.logical_cores
        )
    } else {
        tr!("diagnostic.inv.cores_none").to_string()
    });
    lines.push(match inv.cpu.max_freq_mhz {
        Some(mhz) => tr!("diagnostic.inv.freq", mhz = mhz),
        None => tr!("diagnostic.inv.freq_none").to_string(),
    });
    lines.push(if inv.mem_total > 0 {
        tr!(
            "diagnostic.inv.memory",
            mem = widgets::fmt_bytes(inv.mem_total),
            swap = widgets::fmt_bytes(inv.swap_total)
        )
    } else {
        tr!("diagnostic.inv.memory_none").to_string()
    });
    match &inv.gpu {
        Some(gpu) => {
            lines.push(match gpu.vram_bytes {
                Some(vram) => tr!(
                    "diagnostic.inv.gpu_vram",
                    name = gpu.name,
                    vram = widgets::fmt_bytes(vram)
                ),
                None => tr!("diagnostic.inv.gpu", name = gpu.name),
            });
        }
        None => lines.push(tr!("diagnostic.inv.gpu_none").to_string()),
    }
    if inv.disks.is_empty() {
        lines.push(tr!("diagnostic.inv.disk_none").to_string());
    }
    for d in &inv.disks {
        lines.push(tr!(
            "diagnostic.inv.disk",
            name = d.name,
            mount = d.mount_point,
            fs = d.file_system,
            size = widgets::fmt_bytes(d.total_bytes)
        ));
    }
    if inv.nets.is_empty() {
        lines.push(tr!("diagnostic.inv.net_none").to_string());
    }
    for n in &inv.nets {
        lines.push(match &n.mac {
            Some(mac) => tr!("diagnostic.inv.net_mac", name = n.name, mac = mac),
            None => tr!("diagnostic.inv.net", name = n.name),
        });
    }
    lines
}

/// Lines describing the memory, from the last sample.
fn memory_lines(s: &SystemStats) -> Vec<String> {
    let mut lines = vec![
        tr!(
            "diagnostic.mem.used",
            used = widgets::fmt_bytes(s.mem_used),
            total = widgets::fmt_bytes(s.mem_total)
        ),
        tr!(
            "diagnostic.mem.available",
            size = widgets::fmt_bytes(s.mem_available)
        ),
    ];
    lines.push(match s.mem_cache {
        Some(cache) => tr!("diagnostic.mem.cache", size = widgets::fmt_bytes(cache)),
        None => tr!("diagnostic.mem.cache_none").to_string(),
    });
    lines.push(tr!(
        "diagnostic.mem.swap",
        used = widgets::fmt_bytes(s.swap_used),
        total = widgets::fmt_bytes(s.swap_total)
    ));
    lines.push(match (s.swap_in_ps, s.swap_out_ps) {
        (Some(sin), Some(sout)) => tr!(
            "diagnostic.mem.swap_io",
            sin = widgets::fmt_rate(sin),
            sout = widgets::fmt_rate(sout)
        ),
        _ => tr!("diagnostic.mem.swap_io_none").to_string(),
    });
    lines
}

/// Line describing how the CPU time is shared, or why it is not known.
fn cpu_breakdown_line(s: &SystemStats) -> String {
    match &s.cpu_breakdown {
        Some(b) => tr!(
            "diagnostic.cpu.breakdown",
            user = widgets::fmt_num(f64::from(b.user), 1),
            system = widgets::fmt_num(f64::from(b.system), 1),
            iowait = widgets::fmt_num(f64::from(b.iowait), 1),
            irq = widgets::fmt_num(f64::from(b.irq), 1),
            steal = widgets::fmt_num(f64::from(b.steal), 1),
            idle = widgets::fmt_num(f64::from(b.idle), 1)
        ),
        None => tr!("diagnostic.cpu.breakdown_none").to_string(),
    }
}

/// Lines about disk space and throughput.
fn disk_lines(s: &SystemStats) -> Vec<String> {
    let mut lines = vec![tr!(
        "diagnostic.disks.io",
        read = widgets::fmt_rate(s.disk_io.read_bps),
        write = widgets::fmt_rate(s.disk_io.write_bps)
    )];
    for d in &s.disks {
        lines.push(tr!(
            "diagnostic.disks.usage",
            mount = d.mount_point,
            free = widgets::fmt_bytes(d.available_bytes),
            total = widgets::fmt_bytes(d.total_bytes)
        ));
    }
    lines
}

/// Lines about network throughput.
fn net_lines(s: &SystemStats) -> Vec<String> {
    s.net
        .iter()
        .map(|n| {
            tr!(
                "diagnostic.net.rate",
                name = n.name,
                rx = widgets::fmt_rate(n.rx_bps),
                tx = widgets::fmt_rate(n.tx_bps)
            )
        })
        .collect()
}

/// Whether a sample has arrived: before the first one, every figure of the activity is zero.
fn is_sampled(s: &SystemStats) -> bool {
    s.mem_total > 0
}

/// One capability as a sentence: metric, status and reason.
fn capability_line(c: &Capability) -> String {
    let base = format!("{}: {}", metric_text(&c.metric), cap_status_text(c.status));
    match &c.reason {
        Some(r) => format!("{base} ({})", reason_text(r)),
        None => base,
    }
}

/// Headline about where the data comes from, with its level.
fn collector_headline(input: &DiagnosticInput) -> (theme::Level, String) {
    match input.source {
        SourceMode::Collector => {
            let text = match &input.status {
                Some(s) => tr!("diagnostic.collector.running", pid = s.pid),
                None => tr!("diagnostic.collector.no_status").to_string(),
            };
            (theme::Level::Ok, text)
        }
        SourceMode::InProcess(FallbackReason::NoCollector) => (
            theme::Level::Warn,
            with_next_step(
                tr!("diagnostic.collector.absent"),
                ErrorKind::CollectorAbsent,
            ),
        ),
        SourceMode::InProcess(FallbackReason::PeerRejected) => (
            theme::Level::Crit,
            with_next_step(
                tr!("diagnostic.collector.refused"),
                ErrorKind::CollectorRejected,
            ),
        ),
        SourceMode::InProcess(FallbackReason::VersionMismatch) => (
            theme::Level::Warn,
            with_next_step(
                tr!("common.banner.version_mismatch"),
                ErrorKind::CollectorVersion,
            ),
        ),
        SourceMode::Connecting => (
            theme::Level::Info,
            tr!("diagnostic.collector.connecting").to_string(),
        ),
        SourceMode::Fixed => (
            theme::Level::Info,
            tr!("diagnostic.collector.fixed").to_string(),
        ),
    }
}

/// Details of the collector: last sample, delay, consumption, store error.
fn collector_lines(input: &DiagnosticInput) -> Vec<String> {
    let Some(s) = &input.status else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    // While the display is paused, the age of the sample shown says nothing of the collector.
    if !input.paused {
        let age = (input.now - s.last_sample_ts).max(0.0);
        let delay = (age - f64::from(s.interval_ms) / 1000.0).max(0.0);
        lines.push(tr!(
            "diagnostic.collector.last_sample",
            age = widgets::fmt_num(age, 0)
        ));
        lines.push(tr!(
            "diagnostic.collector.delay",
            secs = widgets::fmt_num(delay, 0)
        ));
    }
    lines.push(tr!(
        "diagnostic.collector.consumption",
        cpu = widgets::fmt_num(f64::from(s.self_cpu), 1),
        mem = widgets::fmt_bytes(s.self_rss)
    ));
    if let Some(e) = &s.store_error {
        lines.push(with_next_step(
            &tr!("diagnostic.collector.store_error", error = e),
            ErrorKind::HistoryUnavailable,
        ));
    }
    lines
}

fn db_lines(db: &DbInfo) -> Vec<String> {
    if let Some(error) = &db.error {
        return vec![tr!("diagnostic.db.unreadable", error = error)];
    }
    let size = match db.size_bytes {
        Some(b) => widgets::fmt_bytes(b),
        None => tr!("diagnostic.db.no_file").to_string(),
    };
    let when = match db.last_maintenance_ts {
        Some(ts) => fmt_when(ts),
        None => tr!("diagnostic.db.never").to_string(),
    };
    vec![
        tr!("diagnostic.db.size", size = size),
        tr!("diagnostic.db.last_purge", when = when),
    ]
}

/// Lines of the notifications block: the counters, then the suppressed ones by reason, or the
/// explanation of why there is nothing. They are kept in the database.
fn notify_lines(info: &NotifyInfo, db: &DbInfo) -> Vec<String> {
    if info.stats.is_none() && db.error.is_some() {
        return vec![tr!("diagnostic.notify.unreadable").to_string()];
    }
    let Some(s) = &info.stats else {
        return vec![tr!("diagnostic.notify.empty").to_string()];
    };
    let total: u64 = s.suppressed.iter().map(|(_, n)| n).sum();
    let mut lines = vec![
        tr!("diagnostic.notify.sent", n = s.sent),
        tr!("diagnostic.notify.grouped", n = s.grouped),
        tr!("diagnostic.notify.deferred", n = s.deferred),
        tr!("diagnostic.notify.suppressed", n = total),
    ];
    for (reason, n) in &s.suppressed {
        lines.push(format!(
            "    - {}",
            tr!(
                "diagnostic.notify.reason_line",
                reason = translate_key(
                    "diagnostic.notify.reason",
                    reason,
                    "diagnostic.notify.reason.unknown"
                ),
                n = n
            )
        ));
    }
    lines.push(
        tr!(
            "diagnostic.notify.period",
            since = fmt_when(s.since),
            updated = fmt_when(s.updated)
        )
        .to_string(),
    );
    lines
}

/// State of the AI provider as a sentence.
fn ai_text(state: &AiState) -> String {
    match state {
        AiState::Unknown => tr!("diagnostic.ai.reading").to_string(),
        AiState::NotConfigured => tr!("diagnostic.ai.not_configured").to_string(),
        AiState::Configured => tr!("diagnostic.ai.configured").to_string(),
        AiState::Checking => tr!("diagnostic.ai.checking").to_string(),
        AiState::Reachable(detail) => tr!("diagnostic.ai.reachable", detail = detail),
        AiState::Unreachable(error) => tr!("diagnostic.ai.unreachable", error = error),
    }
}

fn ai_level(state: &AiState) -> theme::Level {
    match state {
        AiState::Reachable(_) => theme::Level::Ok,
        AiState::Unreachable(_) => theme::Level::Crit,
        AiState::NotConfigured => theme::Level::Warn,
        AiState::Unknown | AiState::Configured | AiState::Checking => theme::Level::Info,
    }
}

/// The diagnostic report as plain text, to paste into a message or a bug report. It holds
/// nothing the screen does not show, and no key.
pub fn build_report(input: &DiagnosticInput, ai: &AiState) -> String {
    let mut out = vec![
        tr!("diagnostic.report.title").to_string(),
        read_at_line(input),
        String::new(),
    ];
    let mut section = |title: &'static str, lines: Vec<String>| {
        out.push(format!("== {} ==", i18n::tr_key(title)));
        out.extend(lines);
        out.push(String::new());
    };
    section(
        "diagnostic.inventory.title",
        if_read(input, || inventory_lines(&input.inventory)),
    );
    let mut activity = Vec::new();
    if is_sampled(&input.system) {
        activity.push(cpu_breakdown_line(&input.system));
        activity.extend(memory_lines(&input.system));
        activity.extend(disk_lines(&input.system));
        activity.extend(net_lines(&input.system));
    } else {
        activity.push(tr!("diagnostic.activity.none").to_string());
    }
    section("diagnostic.activity.title", activity);
    section(
        "diagnostic.capabilities.title",
        if_read(input, || {
            input.capabilities.iter().map(capability_line).collect()
        }),
    );
    let mut collector = vec![collector_headline(input).1];
    collector.extend(collector_lines(input));
    if let Some(s) = &input.status {
        collector.extend(s.warnings.iter().map(|w| warning_text(w)));
    }
    section("diagnostic.collector.title", collector);
    section(
        "diagnostic.db.title",
        if_read(input, || db_lines(&input.db)),
    );
    section(
        "diagnostic.notify.title",
        if_read(input, || notify_lines(&input.notify, &input.db)),
    );
    section("diagnostic.ai.title", vec![ai_text(ai)]);
    out.join("\n")
}

// ---------------------------------------------------------------------------------------------
// Screen

fn lines(ui: &mut egui::Ui, lines: &[String]) {
    for line in lines {
        ui.label(line);
    }
}

pub(super) fn level_line(ui: &mut egui::Ui, level: theme::Level, text: &str) {
    let t = theme::current(ui.ctx());
    ui.label(RichText::new(format!("{} {text}", level.icon())).color(level.color(&t)));
}

fn section(ui: &mut egui::Ui, icon: &str, title: &str, topic: TableTopic) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(theme::semibold(format!("{icon} {title}")).size(16.0));
        help_icon(ui, HelpTopic::Table(topic));
    });
    ui.separator();
}

fn cpu_section(ui: &mut egui::Ui, s: &SystemStats) {
    ui.label(cpu_breakdown_line(s));
    ui.add_space(4.0);
    // Every logical CPU the system reports, as many per row as the width allows.
    let columns = ((ui.available_width() / CORE_CELL_WIDTH) as usize).max(1);
    egui::Grid::new("diagnostic_cores")
        .num_columns(columns)
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            for (i, usage) in s.per_core.iter().enumerate() {
                let frac = (*usage / 100.0).clamp(0.0, 1.0);
                widgets::meter(
                    ui,
                    &tr!("diagnostic.cpu.core", n = i),
                    frac,
                    format!("{} %", widgets::fmt_num(f64::from(*usage), 0)),
                    CORE_METER_WIDTH,
                );
                if (i + 1) % columns == 0 {
                    ui.end_row();
                }
            }
        });
}

fn capabilities_section(ui: &mut egui::Ui, input: &DiagnosticInput) {
    let caps = &input.capabilities;
    if input.read_at.is_err() {
        lines(ui, &if_read(input, Vec::new));
    }
    egui::Grid::new("diagnostic_capabilities")
        .num_columns(3)
        .spacing([16.0, 4.0])
        .striped(true)
        .show(ui, |ui| {
            for c in caps {
                ui.label(metric_text(&c.metric));
                theme::badge(ui, cap_level(c.status), cap_status_text(c.status));
                ui.label(c.reason.as_deref().map(reason_text).unwrap_or_default());
                ui.end_row();
            }
        });
    // What the rights limit can be had, when this program is the one that measures. The other
    // reasons have no remedy here.
    let rights = ["needs_admin", "sensors_need_admin", "gpu_drm_clients_own"];
    if input.source != SourceMode::Collector
        && caps
            .iter()
            .filter_map(|c| c.reason.as_deref())
            .any(|reason| rights.contains(&reason))
    {
        ui.label(RichText::new(next_step(ErrorKind::DiagnosticPartial)).weak());
    }
}

fn collector_section(ui: &mut egui::Ui, input: &DiagnosticInput) {
    let (level, headline) = collector_headline(input);
    level_line(ui, level, &headline);
    lines(ui, &collector_lines(input));
    if let Some(s) = &input.status {
        for w in &s.warnings {
            level_line(ui, theme::Level::Warn, &warning_text(w));
        }
    }
}

fn ai_section(ui: &mut egui::Ui, state: &mut DiagnosticUi, settings: &Settings) {
    let lang = i18n::lang();
    // Shown again after the tab was left: a key may have been saved or deleted in the
    // settings since, so the configuration is read again.
    let frame = ui.ctx().cumulative_frame_nr();
    let shown_again = state.last_shown_frame.is_some_and(|last| frame > last + 1);
    state.last_shown_frame = Some(frame);
    if shown_again && state.job.is_none() {
        state.reset_ai();
    }
    // First frame, or the provider chosen in the settings changed: read the configuration.
    if state.job.is_none() && state.probed != Some(settings.ai_provider) {
        state.spawn(ui.ctx(), settings, lang, false);
    }
    state.poll();
    ui.label(tr!(
        "diagnostic.ai.provider",
        name = provider_name(settings.ai_provider)
    ));
    ui.horizontal(|ui| {
        level_line(ui, ai_level(&state.state), &ai_text(&state.state));
        let idle = state.job.is_none();
        if ui
            .add_enabled(idle, egui::Button::new(tr!("diagnostic.ai.check")))
            .clicked()
        {
            state.spawn(ui.ctx(), settings, lang, true);
        }
    });
    if state.job.is_some() {
        ui.ctx().request_repaint_after(JOB_POLL);
    }
}

/// Draws the Diagnostic tab.
pub fn show(
    ui: &mut egui::Ui,
    state: &mut DiagnosticUi,
    input: &DiagnosticInput,
    settings: &Settings,
) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading(tr!("diagnostic.title"));
                if ui.button(tr!("diagnostic.copy_report")).clicked() {
                    ui.ctx().copy_text(build_report(input, &state.state));
                    state.copied = true;
                }
                if state.copied {
                    level_line(ui, theme::Level::Ok, tr!("diagnostic.copied"));
                }
            });
            ui.label(RichText::new(read_at_line(input)).weak());

            section(
                ui,
                icons::CPU,
                tr!("diagnostic.inventory.title"),
                TableTopic::DiagInventory,
            );
            lines(ui, &if_read(input, || inventory_lines(&input.inventory)));

            section(
                ui,
                icons::CHART_LINE,
                tr!("diagnostic.activity.title"),
                TableTopic::DiagActivity,
            );
            if is_sampled(&input.system) {
                cpu_section(ui, &input.system);
                ui.add_space(4.0);
                lines(ui, &memory_lines(&input.system));
                ui.add_space(4.0);
                lines(ui, &disk_lines(&input.system));
                ui.add_space(4.0);
                lines(ui, &net_lines(&input.system));
            } else {
                ui.label(tr!("diagnostic.activity.none"));
            }

            section(
                ui,
                icons::CLIPBOARD_TEXT,
                tr!("diagnostic.capabilities.title"),
                TableTopic::DiagCapabilities,
            );
            capabilities_section(ui, input);

            section(
                ui,
                icons::HEARTBEAT,
                tr!("diagnostic.collector.title"),
                TableTopic::DiagCollector,
            );
            collector_section(ui, input);

            super::jobs_view::show(ui, &mut state.jobs);

            section(
                ui,
                icons::HARD_DRIVES,
                tr!("diagnostic.db.title"),
                TableTopic::DiagDatabase,
            );
            lines(ui, &if_read(input, || db_lines(&input.db)));

            section(
                ui,
                icons::BELL,
                tr!("diagnostic.notify.title"),
                TableTopic::DiagNotifications,
            );
            lines(
                ui,
                &if_read(input, || notify_lines(&input.notify, &input.db)),
            );

            section(
                ui,
                icons::ROBOT,
                tr!("diagnostic.ai.title"),
                TableTopic::DiagAi,
            );
            ai_section(ui, state, settings);
        });
}
