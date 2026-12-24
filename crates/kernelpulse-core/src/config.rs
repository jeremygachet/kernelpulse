//! Application settings, persisted as JSON in the configuration directory, and the small
//! enums and records that other crates share with the settings.
//!
//! Every field added by lot 1 is declared here once, with its default, so that no later task
//! edits this file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::analyzer::AnomalyKind;
use crate::lang::Lang;
use crate::retention::RetentionPolicy;

/// Model used for the Claude API until the user picks another one.
pub const DEFAULT_CLAUDE_MODEL: &str = "claude-opus-5-5";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Thresholds {
    /// CPU (% of one core) above which a process is "hot".
    pub cpu_sustained_pct: f32,
    /// Minimum duration (s) above the CPU threshold to raise an alert.
    pub cpu_sustained_secs: f64,
    /// Share of total RAM that triggers a warning.
    pub mem_share_warn: f64,
    /// Share of total RAM that triggers a critical alert.
    pub mem_share_crit: f64,
    /// Observation window for memory leak detection (s).
    pub leak_window_secs: f64,
    /// Minimum growth (bytes/min) to suspect a leak.
    pub leak_min_bytes_per_min: f64,
    /// Sustained disk throughput (bytes/s) considered an I/O storm.
    pub io_bps: f64,
    pub io_sustained_secs: f64,
    /// Minimum duration in `D` / zombie state before an alert (s).
    pub stuck_secs: f64,
    /// Number of quick terminations of the same program for a crash loop.
    pub crash_loop_count: usize,
    pub crash_loop_window_secs: f64,
    /// Number of direct children that triggers an alert (fork bomb).
    pub max_children: usize,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            cpu_sustained_pct: 90.0,
            cpu_sustained_secs: 30.0,
            mem_share_warn: 0.25,
            mem_share_crit: 0.50,
            leak_window_secs: 300.0,
            leak_min_bytes_per_min: 2.0 * 1024.0 * 1024.0,
            io_bps: 50.0 * 1024.0 * 1024.0,
            io_sustained_secs: 30.0,
            stuck_secs: 15.0,
            crash_loop_count: 5,
            crash_loop_window_secs: 120.0,
            max_children: 200,
        }
    }
}

/// Ranges of the thresholds offered by the settings screen. The sensitivity levels stay inside.
pub mod threshold_range {
    use std::ops::RangeInclusive;

    const MIB: f64 = 1024.0 * 1024.0;

    pub const CPU_PCT: RangeInclusive<f32> = 10.0..=800.0;
    /// How long a load must last (CPU and disk).
    pub const SUSTAINED_SECS: RangeInclusive<f64> = 5.0..=600.0;
    pub const MEM_SHARE_WARN: RangeInclusive<f64> = 0.05..=0.9;
    pub const MEM_SHARE_CRIT: RangeInclusive<f64> = 0.1..=0.95;
    pub const LEAK_WINDOW_SECS: RangeInclusive<f64> = 60.0..=3600.0;
    pub const LEAK_BYTES_PER_MIN: RangeInclusive<f64> = 0.1 * MIB..=500.0 * MIB;
    pub const IO_BPS: RangeInclusive<f64> = MIB..=2000.0 * MIB;
    pub const STUCK_SECS: RangeInclusive<f64> = 1.0..=300.0;
    pub const CRASH_LOOP_COUNT: RangeInclusive<usize> = 2..=50;
    pub const CRASH_LOOP_WINDOW_SECS: RangeInclusive<f64> = 10.0..=1800.0;
    pub const MAX_CHILDREN: RangeInclusive<usize> = 10..=5000;
}

/// How easily a problem is reported: one choice for all the thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sensitivity {
    Low,
    /// The default thresholds.
    Normal,
    High,
    /// Any other values chosen by the user.
    Custom,
}

impl Sensitivity {
    /// The level whose thresholds are `t`; `Custom` when it is none of them.
    pub fn of(t: &Thresholds) -> Self {
        [Self::Low, Self::Normal, Self::High]
            .into_iter()
            .find(|level| level.thresholds().as_ref() == Some(t))
            .unwrap_or(Self::Custom)
    }

    /// Thresholds of the level; `None` for `Custom`, which has no values of its own.
    pub fn thresholds(self) -> Option<Thresholds> {
        match self {
            Self::Low => Some(scaled_thresholds(1.5, 2.0, 0.10)),
            Self::Normal => Some(Thresholds::default()),
            Self::High => Some(scaled_thresholds(0.7, 0.5, -0.10)),
            Self::Custom => None,
        }
    }
}

/// The default thresholds with the rates and counts multiplied by `amount`, the durations by
/// `duration`, and `share` added to the shares of the memory. Rounded to what a person would
/// type, and kept inside the ranges of the settings screen.
fn scaled_thresholds(amount: f64, duration: f64, share: f64) -> Thresholds {
    use threshold_range as range;
    let within = |v: f64, r: std::ops::RangeInclusive<f64>| v.clamp(*r.start(), *r.end());
    let count = |v: usize, r: std::ops::RangeInclusive<usize>| {
        ((v as f64 * amount).round() as usize).clamp(*r.start(), *r.end())
    };
    let shifted = |v: f64, r| within(((v + share) * 100.0).round() / 100.0, r);
    let d = Thresholds::default();
    Thresholds {
        cpu_sustained_pct: ((f64::from(d.cpu_sustained_pct) * amount).round() as f32)
            .clamp(*range::CPU_PCT.start(), *range::CPU_PCT.end()),
        cpu_sustained_secs: within(d.cpu_sustained_secs * duration, range::SUSTAINED_SECS),
        mem_share_warn: shifted(d.mem_share_warn, range::MEM_SHARE_WARN),
        mem_share_crit: shifted(d.mem_share_crit, range::MEM_SHARE_CRIT),
        leak_window_secs: within(d.leak_window_secs * duration, range::LEAK_WINDOW_SECS),
        leak_min_bytes_per_min: within(
            (d.leak_min_bytes_per_min * amount).round(),
            range::LEAK_BYTES_PER_MIN,
        ),
        io_bps: within((d.io_bps * amount).round(), range::IO_BPS),
        io_sustained_secs: within(d.io_sustained_secs * duration, range::SUSTAINED_SECS),
        stuck_secs: within(d.stuck_secs * duration, range::STUCK_SECS),
        crash_loop_count: count(d.crash_loop_count, range::CRASH_LOOP_COUNT),
        // Not scaled: a longer window catches more exits, so it would work against the count.
        crash_loop_window_secs: d.crash_loop_window_secs,
        max_children: count(d.max_children, range::MAX_CHILDREN),
    }
}

/// How closely the computer is watched: one choice for the refresh of the window, the interval
/// between two recorded measurements, and the length of the live graphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Responsiveness {
    Economy,
    /// The default values.
    Balanced,
    Responsive,
    /// Any other values chosen by the user.
    Custom,
}

impl Responsiveness {
    /// (`refresh_ms`, `persist_every_secs`, `memory_window_secs`); `None` for `Custom`, which
    /// has no values of its own.
    fn values(self) -> Option<(u64, f64, f64)> {
        match self {
            Self::Economy => Some((3000, 30.0, 300.0)),
            Self::Balanced => {
                let d = Settings::default();
                Some((d.refresh_ms, d.persist_every_secs, d.memory_window_secs))
            }
            Self::Responsive => Some((500, 5.0, 1200.0)),
            Self::Custom => None,
        }
    }

    /// The level whose values `s` has; `Custom` when it is none of them.
    pub fn of(s: &Settings) -> Self {
        let current = (s.refresh_ms, s.persist_every_secs, s.memory_window_secs);
        [Self::Economy, Self::Balanced, Self::Responsive]
            .into_iter()
            .find(|level| level.values() == Some(current))
            .unwrap_or(Self::Custom)
    }

    /// Gives `s` the values of the level; `Custom` changes nothing.
    pub fn apply_to(self, s: &mut Settings) {
        if let Some((refresh_ms, persist_every_secs, memory_window_secs)) = self.values() {
            s.refresh_ms = refresh_ms;
            s.persist_every_secs = persist_every_secs;
            s.memory_window_secs = memory_window_secs;
        }
    }
}

/// An AI provider. Serialized in snake case, which makes it usable as a JSON map key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    #[default]
    ClaudeApi,
    GeminiApi,
    ClaudeCodeCli,
}

impl ProviderKind {
    /// Every provider, in display order.
    pub const ALL: &'static [ProviderKind] = &[
        ProviderKind::ClaudeApi,
        ProviderKind::GeminiApi,
        ProviderKind::ClaudeCodeCli,
    ];

    /// Stable identifier (same as the serialized form).
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderKind::ClaudeApi => "claude_api",
            ProviderKind::GeminiApi => "gemini_api",
            ProviderKind::ClaudeCodeCli => "claude_code_cli",
        }
    }
}

/// What an ignore rule is bound to, besides the executable path. A rule is never bound to a
/// name alone: renaming or replacing a binary must not inherit the rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum IgnoreBinding {
    /// Signed by this publisher.
    Publisher(String),
    /// Has this SHA-256 (lowercase hex).
    Sha256(String),
}

/// A program the user chose to stop being warned about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IgnoreRule {
    /// Shown in the interface only; never used for matching.
    pub display_name: String,
    pub exe_path: String,
    pub binding: IgnoreBinding,
    /// Ignore only this kind of anomaly (`None` = all kinds).
    pub kind: Option<AnomalyKind>,
}

/// Operating system, injectable into any logic that depends on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Os {
    Linux,
    Windows,
}

impl Os {
    pub fn current() -> Self {
        if cfg!(windows) {
            Os::Windows
        } else {
            Os::Linux
        }
    }
}

/// Interface mode. `None` in the settings means the first launch has not chosen yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiMode {
    Simple,
    Advanced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemePref {
    #[default]
    System,
    Dark,
    Light,
}

/// Record of the executable registered for autostart: written when the autostart entry is
/// installed (T11), read by the interface to verify the collector it connects to (T13).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartRecord {
    pub exe: PathBuf,
    /// SHA-256 of the executable (lowercase hex), computed once at installation.
    pub sha256: String,
}

impl AutostartRecord {
    /// `autostart.json` inside the configuration directory.
    pub fn path(config_dir: &Path) -> PathBuf {
        config_dir.join("autostart.json")
    }
}

/// Shortest refresh interval accepted from a settings file (ms).
pub const MIN_REFRESH_MS: u64 = 200;
/// Longest refresh interval accepted from a settings file (ms): a damaged or hand-edited value
/// must not overflow a clock addition.
pub const MAX_REFRESH_MS: u64 = 60_000;

/// Bounds of the numeric settings accepted from a settings file. They are the ranges the
/// settings screen offers: a damaged or hand-edited value must not write the history at every
/// cycle (write budget), keep an unbounded window in memory (memory budget) or break the layout.
pub const MIN_MEMORY_WINDOW_SECS: f64 = 60.0;
pub const MAX_MEMORY_WINDOW_SECS: f64 = 3600.0;
pub const MIN_PERSIST_EVERY_SECS: f64 = 1.0;
pub const MAX_PERSIST_EVERY_SECS: f64 = 300.0;
pub const MIN_PERSIST_PROCESS_SECS: u64 = 1;
pub const MAX_PERSIST_PROCESS_SECS: u64 = 3600;
pub const MIN_PERSIST_TOP_N: usize = 5;
pub const MAX_PERSIST_TOP_N: usize = 200;
pub const MIN_TEXT_SCALE: f32 = 0.9;
pub const MAX_TEXT_SCALE: f32 = 1.5;
/// Delay between two writes of the buffered measures to the history (s): 30 s to 1 h.
pub const MIN_FLUSH_INTERVAL_SECS: u32 = 30;
pub const MAX_FLUSH_INTERVAL_SECS: u32 = 3_600;
/// Ceiling of the write buffer (rows). Not shown in the interface, but the file can be edited by
/// hand: 0 must not drop everything and 4 billion must not lift the ceiling (memory budget).
pub const MIN_FLUSH_MAX_ROWS: u32 = 500;
pub const MAX_FLUSH_MAX_ROWS: u32 = 50_000;
/// Defaults of the two write settings. The row cap holds the 15 min preset at twice the rate
/// W6 measured (3.96 rows/s: 2 x 900 s x 3.96 = 7 120 rows, under 80 % of 9 000).
pub const DEFAULT_FLUSH_INTERVAL_SECS: u32 = 300;
pub const DEFAULT_FLUSH_MAX_ROWS: u32 = 9_000;
/// Default row cap before W7. The cap is not shown in the interface, so a settings file that
/// holds this value got it from the default, saved with the rest: it follows the new default.
const FORMER_DEFAULT_FLUSH_MAX_ROWS: u32 = 5_000;

/// Write delay presets offered by the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlushPreset {
    /// 30 s.
    Realtime,
    /// 5 min (the default).
    Balanced,
    /// 15 min.
    DiskSaver,
    /// Any other value chosen by the user.
    Custom,
}

impl FlushPreset {
    /// The preset whose delay is `secs`; `Custom` when it is none of them.
    pub fn of(secs: u32) -> Self {
        match secs {
            30 => Self::Realtime,
            DEFAULT_FLUSH_INTERVAL_SECS => Self::Balanced,
            900 => Self::DiskSaver,
            _ => Self::Custom,
        }
    }

    /// Delay of the preset (s); `None` for `Custom`, which has no value of its own.
    pub fn secs(self) -> Option<u32> {
        match self {
            Self::Realtime => Some(30),
            Self::Balanced => Some(DEFAULT_FLUSH_INTERVAL_SECS),
            Self::DiskSaver => Some(900),
            Self::Custom => None,
        }
    }
}

/// Where the first-launch guided tour stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Offer {
    /// The tour has not been answered yet: it is offered (once). Also the state of a settings
    /// file written before the tour existed, and of any value that cannot be read.
    #[default]
    Pending,
    /// The user declined the offer: never offered again (it stays available from the Help menu).
    Declined,
    /// The user went through the tour.
    Done,
}

impl<'de> Deserialize<'de> for Offer {
    /// Tolerant: anything but a known name is `Pending`.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(match value.as_str() {
            Some("declined") => Self::Declined,
            Some("done") => Self::Done,
            _ => Self::Pending,
        })
    }
}

/// The remembered state of the guided tour (`Settings::tutorial`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct TutorialState {
    /// Highest tour version the user has been through or dismissed (0 = none).
    pub version_seen: u32,
    pub offer: Offer,
}

impl<'de> Deserialize<'de> for TutorialState {
    /// Tolerant: a missing or unreadable field takes its default, a version beyond `u32` is
    /// capped. A value that is not an object is an error (the file loader then drops the key).
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Wire {
            #[serde(default)]
            version_seen: serde_json::Value,
            #[serde(default)]
            offer: Offer,
        }
        let wire = Wire::deserialize(deserializer)?;
        Ok(Self {
            version_seen: wire
                .version_seen
                .as_u64()
                .map_or(0, |v| u32::try_from(v).unwrap_or(u32::MAX)),
            offer: wire.offer,
        })
    }
}

impl TutorialState {
    /// The tour must be offered (once): it has not been answered yet.
    pub fn should_offer(&self) -> bool {
        self.offer == Offer::Pending
    }
}

/// Longest snooze the collector honours (s): a hand-edited far-away deadline must not silence
/// the notifications for good.
pub const MAX_SNOOZE_SECS: f64 = 7.0 * 24.0 * 3600.0;

/// How much the desktop notifications say. The general switch (`Settings::notifications`)
/// stays the master: when it is off nothing is shown, whatever the level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NotifyPreset {
    /// Only suspicious program names (impersonation) and the startup security alerts.
    Silent,
    /// Critical problems only, with the cap and the summary (the default).
    #[default]
    Balanced,
    /// Adds the attention-level problems; the cap and the summary stay.
    Detailed,
}

impl NotifyPreset {
    /// Every level, in display order.
    pub const ALL: &'static [NotifyPreset] = &[Self::Silent, Self::Balanced, Self::Detailed];
}

impl<'de> Deserialize<'de> for NotifyPreset {
    /// Tolerant: anything but a known name is the default level.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(match value.as_str() {
            Some("silent") => Self::Silent,
            Some("detailed") => Self::Detailed,
            _ => Self::Balanced,
        })
    }
}

/// What deserves a desktop notification: a level and the kinds the user switched off.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct NotificationPolicy {
    pub preset: NotifyPreset,
    /// Kinds that never notify. [`AnomalyKind::Impersonation`] is never in the list: a
    /// security alert cannot be switched off one by one (only the master switch stops it).
    pub muted_kinds: Vec<AnomalyKind>,
}

impl NotificationPolicy {
    pub fn is_muted(&self, kind: AnomalyKind) -> bool {
        self.muted_kinds.contains(&kind)
    }

    /// Mutes or unmutes `kind`. Impersonation cannot be muted.
    pub fn set_muted(&mut self, kind: AnomalyKind, muted: bool) {
        if kind == AnomalyKind::Impersonation {
            return;
        }
        let at = self.muted_kinds.iter().position(|k| *k == kind);
        match (muted, at) {
            (true, None) => self.muted_kinds.push(kind),
            (false, Some(i)) => {
                self.muted_kinds.remove(i);
            }
            _ => {}
        }
    }
}

impl<'de> Deserialize<'de> for NotificationPolicy {
    /// Tolerant: an unknown level is the default, an unreadable, repeated or impersonation
    /// entry of the list is dropped. A value that is not an object is an error (the file
    /// loader then drops the key).
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Wire {
            #[serde(default)]
            preset: NotifyPreset,
            #[serde(default)]
            muted_kinds: Vec<serde_json::Value>,
        }
        let wire = Wire::deserialize(deserializer)?;
        let mut policy = Self {
            preset: wire.preset,
            muted_kinds: Vec::new(),
        };
        for value in wire.muted_kinds {
            if let Ok(kind) = serde_json::from_value::<AnomalyKind>(value) {
                policy.set_muted(kind, true);
            }
        }
        Ok(policy)
    }
}

/// The local analysis of lot 3 (usual ranges, drift, alert triage, incidents). Both switches are
/// on by default; the first one stops everything that is computed, the second only the lowering
/// of alerts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InsightsSettings {
    /// Compute the usual ranges and what is built on them.
    pub enabled: bool,
    /// Lower to Info the alerts that stay within the usual range of their program.
    pub triage: bool,
}

impl Default for InsightsSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            triage: true,
        }
    }
}

/// Rounds of one investigation in which the AI model reads the history: the default and the
/// bounds of [`AiHistorySettings::rounds`].
pub const DEFAULT_HISTORY_ROUNDS: u8 = 3;
pub const MIN_HISTORY_ROUNDS: u8 = 1;
pub const MAX_HISTORY_ROUNDS: u8 = 5;

/// The reading of the history by the AI model (lot 3b). The model asks, the user allows each
/// question; when the first switch is off the model is not told that it may ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiHistorySettings {
    /// Let the model ask for reads of the history (each one still needs the user's allowance).
    pub enabled: bool,
    /// Rounds of one investigation, read through [`AiHistorySettings::rounds`].
    pub max_rounds: u8,
}

impl Default for AiHistorySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_rounds: DEFAULT_HISTORY_ROUNDS,
        }
    }
}

impl AiHistorySettings {
    /// The rounds of an investigation, brought into 1 to 5 whatever the file or the caller says.
    pub fn rounds(&self) -> u8 {
        self.max_rounds
            .clamp(MIN_HISTORY_ROUNDS, MAX_HISTORY_ROUNDS)
    }

    /// The same settings with the rounds brought into range, as they are stored when read.
    fn clamped(self) -> Self {
        Self {
            max_rounds: self.rounds(),
            ..self
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Settings {
    /// Refresh interval of the interface while it is visible (ms).
    pub refresh_ms: u64,
    /// Duration kept in memory for the graphs (s).
    pub memory_window_secs: f64,
    /// Write interval to the SQLite history (s).
    pub persist_every_secs: f64,
    /// Maximum number of processes recorded per persistent sample.
    pub persist_top_n: usize,
    pub thresholds: Thresholds,
    /// Reasoning effort level (low | medium | high | xhigh | max).
    pub ai_effort: String,

    /// Sampling interval of the collector while no interface is watching (ms).
    pub background_interval_ms: u64,
    /// Write interval of per-process measures (s).
    pub persist_process_secs: u64,
    pub retention: RetentionPolicy,
    pub ai_provider: ProviderKind,
    /// Model per provider. Always has an entry for [`ProviderKind::ClaudeApi`].
    pub ai_models: HashMap<ProviderKind, String>,
    /// Model per provider and kind of analysis (`claude_api.alert`, see
    /// [`Settings::kind_model_key`]); a provider and kind that are not there use the model of
    /// the provider. Read with [`Settings::kind_model`], which ignores a name that is not one.
    pub ai_kind_models: HashMap<String, String>,
    pub ignore: Vec<IgnoreRule>,
    /// General switch of the desktop notifications. When it is off, the impersonation and
    /// startup security alerts stop too (the interface warns about it).
    pub notifications: bool,
    /// Level and per-kind switches of the notifications.
    pub notification_policy: NotificationPolicy,
    /// Notifications are held until this time (Unix seconds); security alerts are not.
    pub notifications_snoozed_until: Option<f64>,
    /// `None` = follow the system language.
    pub language: Option<Lang>,
    /// `None` = first launch, the mode has not been chosen yet.
    pub ui_mode: Option<UiMode>,
    pub theme: ThemePref,
    /// Text scale, 0.9 to 1.5.
    pub text_scale: f32,
    /// The "KernelPulse is not an antivirus" first-launch notice was shown.
    pub not_antivirus_notice_seen: bool,
    /// Delay between two writes of the buffered measures to the history (s), 30 to 3 600.
    pub flush_interval_secs: u32,
    /// Ceiling of the write buffer (rows), 500 to 50 000. Advanced: not shown in the interface.
    pub flush_max_rows: u32,
    /// Guided tour: offered once, remembered.
    pub tutorial: TutorialState,
    /// Local analysis: usual ranges, drift, alert triage.
    pub insights: InsightsSettings,
    /// The AI model may read the history of the computer, with the user's allowance.
    pub ai_history: AiHistorySettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            refresh_ms: 1000,
            memory_window_secs: 600.0,
            persist_every_secs: 10.0,
            persist_top_n: 30,
            thresholds: Thresholds::default(),
            ai_effort: "high".into(),
            background_interval_ms: 5000,
            persist_process_secs: 30,
            retention: RetentionPolicy::default(),
            ai_provider: ProviderKind::ClaudeApi,
            ai_models: HashMap::from([(ProviderKind::ClaudeApi, DEFAULT_CLAUDE_MODEL.to_string())]),
            ai_kind_models: HashMap::new(),
            ignore: Vec::new(),
            notifications: true,
            notification_policy: NotificationPolicy::default(),
            notifications_snoozed_until: None,
            language: None,
            ui_mode: None,
            theme: ThemePref::System,
            text_scale: 1.0,
            not_antivirus_notice_seen: false,
            flush_interval_secs: DEFAULT_FLUSH_INTERVAL_SECS,
            flush_max_rows: DEFAULT_FLUSH_MAX_ROWS,
            tutorial: TutorialState::default(),
            insights: InsightsSettings::default(),
            ai_history: AiHistorySettings::default(),
        }
    }
}

impl Settings {
    /// The settings with every numeric value brought back into its range (see the `MIN_*` and
    /// `MAX_*` constants), the same way as [`RetentionPolicy::clamped`]. A value that is not a
    /// finite number takes its default.
    pub fn clamped(self) -> Self {
        let d = Settings::default();
        let finite_or = |v: f64, default: f64, min: f64, max: f64| {
            if v.is_finite() {
                v.clamp(min, max)
            } else {
                default
            }
        };
        Self {
            memory_window_secs: finite_or(
                self.memory_window_secs,
                d.memory_window_secs,
                MIN_MEMORY_WINDOW_SECS,
                MAX_MEMORY_WINDOW_SECS,
            ),
            persist_every_secs: finite_or(
                self.persist_every_secs,
                d.persist_every_secs,
                MIN_PERSIST_EVERY_SECS,
                MAX_PERSIST_EVERY_SECS,
            ),
            persist_process_secs: self
                .persist_process_secs
                .clamp(MIN_PERSIST_PROCESS_SECS, MAX_PERSIST_PROCESS_SECS),
            persist_top_n: self
                .persist_top_n
                .clamp(MIN_PERSIST_TOP_N, MAX_PERSIST_TOP_N),
            flush_interval_secs: self
                .flush_interval_secs
                .clamp(MIN_FLUSH_INTERVAL_SECS, MAX_FLUSH_INTERVAL_SECS),
            flush_max_rows: self
                .flush_max_rows
                .clamp(MIN_FLUSH_MAX_ROWS, MAX_FLUSH_MAX_ROWS),
            notifications_snoozed_until: self.notifications_snoozed_until.filter(|t| t.is_finite()),
            text_scale: if self.text_scale.is_finite() {
                self.text_scale.clamp(MIN_TEXT_SCALE, MAX_TEXT_SCALE)
            } else {
                d.text_scale
            },
            ..self
        }
    }
}

/// What is read from `settings.json`: the current fields, each optional (a missing field takes
/// its default), plus the version 1 field `ai_model`. The version 1 field `retention_days`
/// is not listed: it is replaced by `retention`, so it is skipped when read (unknown fields are
/// ignored) and never written back.
#[derive(Deserialize)]
struct SettingsWire {
    refresh_ms: Option<u64>,
    memory_window_secs: Option<f64>,
    persist_every_secs: Option<f64>,
    persist_top_n: Option<usize>,
    thresholds: Option<Thresholds>,
    ai_effort: Option<String>,
    background_interval_ms: Option<u64>,
    persist_process_secs: Option<u64>,
    retention: Option<RetentionPolicy>,
    ai_provider: Option<ProviderKind>,
    ai_models: Option<HashMap<ProviderKind, String>>,
    ai_kind_models: Option<HashMap<String, String>>,
    ignore: Option<Vec<IgnoreRule>>,
    notifications: Option<bool>,
    notification_policy: Option<NotificationPolicy>,
    notifications_snoozed_until: Option<f64>,
    language: Option<Lang>,
    ui_mode: Option<UiMode>,
    theme: Option<ThemePref>,
    text_scale: Option<f32>,
    not_antivirus_notice_seen: Option<bool>,
    flush_interval_secs: Option<u32>,
    flush_max_rows: Option<u32>,
    tutorial: Option<TutorialState>,
    insights: Option<InsightsSettings>,
    ai_history: Option<AiHistorySettings>,
    /// Version 1 field: copied into `ai_models[ClaudeApi]` when that entry is missing.
    #[serde(default)]
    ai_model: Option<String>,
}

impl<'de> Deserialize<'de> for Settings {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        SettingsWire::deserialize(deserializer).map(Settings::from)
    }
}

impl From<SettingsWire> for Settings {
    fn from(w: SettingsWire) -> Self {
        Self::from_wire(w).clamped()
    }
}

/// Longest model name accepted (characters).
pub const MAX_MODEL_NAME_CHARS: usize = 80;

/// Whether `name` can be sent as a model: 1 to 80 letters, digits and `.` `_` `:` `-`, so that it
/// holds nothing that is a delimiter of a URL or of a command line.
pub fn is_valid_model_name(name: &str) -> bool {
    (1..=MAX_MODEL_NAME_CHARS).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'))
}

/// The entries of `ai_kind_models` that are a known provider and a kind (`claude_api.alert`) with
/// a valid model name; the others (the key of the first drafts has no provider) are ignored.
fn read_kind_models(wire: Option<HashMap<String, String>>) -> HashMap<String, String> {
    wire.unwrap_or_default()
        .into_iter()
        .filter_map(|(key, model)| {
            let (provider, kind) = key.split_once('.')?;
            let known = ProviderKind::ALL.iter().any(|p| p.as_str() == provider);
            let kind_ok =
                !kind.is_empty() && kind.chars().all(|c| c.is_ascii_lowercase() || c == '_');
            let model = model.trim();
            (known && kind_ok && is_valid_model_name(model)).then(|| (key, model.to_string()))
        })
        .collect()
}

impl Settings {
    /// The key of `ai_kind_models` for a provider and a kind of analysis: the model typed for one
    /// provider is not a model of another.
    pub fn kind_model_key(provider: ProviderKind, kind: &str) -> String {
        format!("{}.{kind}", provider.as_str())
    }

    /// The model chosen for `kind` with `provider`, when there is a valid one.
    pub fn kind_model(&self, provider: ProviderKind, kind: &str) -> Option<&str> {
        self.ai_kind_models
            .get(&Self::kind_model_key(provider, kind))
            .map(|model| model.trim())
            .filter(|model| is_valid_model_name(model))
    }

    fn from_wire(w: SettingsWire) -> Self {
        let d = Settings::default();
        let mut ai_models = w.ai_models.unwrap_or_default();
        let claude = ai_models.entry(ProviderKind::ClaudeApi);
        claude.or_insert_with(|| {
            w.ai_model
                .filter(|m| !m.trim().is_empty())
                .unwrap_or_else(|| DEFAULT_CLAUDE_MODEL.to_string())
        });
        Settings {
            refresh_ms: w
                .refresh_ms
                .unwrap_or(d.refresh_ms)
                .clamp(MIN_REFRESH_MS, MAX_REFRESH_MS),
            memory_window_secs: w.memory_window_secs.unwrap_or(d.memory_window_secs),
            persist_every_secs: w.persist_every_secs.unwrap_or(d.persist_every_secs),
            persist_top_n: w.persist_top_n.unwrap_or(d.persist_top_n),
            thresholds: w.thresholds.unwrap_or(d.thresholds),
            ai_effort: w.ai_effort.unwrap_or(d.ai_effort),
            background_interval_ms: w.background_interval_ms.unwrap_or(d.background_interval_ms),
            persist_process_secs: w.persist_process_secs.unwrap_or(d.persist_process_secs),
            retention: w.retention.map_or(d.retention, RetentionPolicy::clamped),
            ai_provider: w.ai_provider.unwrap_or(d.ai_provider),
            ai_models,
            ai_kind_models: read_kind_models(w.ai_kind_models),
            ignore: w.ignore.unwrap_or(d.ignore),
            notifications: w.notifications.unwrap_or(d.notifications),
            notification_policy: w.notification_policy.unwrap_or(d.notification_policy),
            notifications_snoozed_until: w.notifications_snoozed_until,
            language: w.language.or(d.language),
            ui_mode: w.ui_mode.or(d.ui_mode),
            theme: w.theme.unwrap_or(d.theme),
            text_scale: w.text_scale.unwrap_or(d.text_scale),
            not_antivirus_notice_seen: w
                .not_antivirus_notice_seen
                .unwrap_or(d.not_antivirus_notice_seen),
            flush_interval_secs: w.flush_interval_secs.unwrap_or(d.flush_interval_secs),
            flush_max_rows: w
                .flush_max_rows
                .filter(|&rows| rows != FORMER_DEFAULT_FLUSH_MAX_ROWS)
                .unwrap_or(d.flush_max_rows),
            tutorial: w.tutorial.unwrap_or(d.tutorial),
            insights: w.insights.unwrap_or(d.insights),
            ai_history: w
                .ai_history
                .map_or(d.ai_history, AiHistorySettings::clamped),
        }
    }
}

pub fn project_dirs() -> Option<directories::ProjectDirs> {
    directories::ProjectDirs::from("org", "kernelpulse", "kernelpulse")
}

/// `settings.json` of the current user. `KERNELPULSE_CONFIG_DIR` moves the folder (tests and
/// measurements with throw-away settings), like for `autostart.json`.
pub fn config_path() -> Option<PathBuf> {
    config_path_with(&|k| std::env::var(k).ok())
}

/// Like [`config_path`], with the environment injected (no `set_var` anywhere).
pub fn config_path_with(env: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    match env("KERNELPULSE_CONFIG_DIR") {
        Some(dir) if !dir.is_empty() => Some(PathBuf::from(dir).join("settings.json")),
        _ => project_dirs().map(|d| d.config_dir().join("settings.json")),
    }
}

pub fn data_dir() -> PathBuf {
    project_dirs()
        .map(|d| d.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Why `settings.json` could not be used as it is. The file exists: an absent file is no fault,
/// its defaults are right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsFault {
    /// The file could not be read (another program holds it, the text is not valid).
    Unreadable(String),
    /// The file is not a JSON object of settings.
    Damaged(String),
    /// These fields are invalid, the others were kept.
    Fields(Vec<String>),
}

impl SettingsFault {
    /// Whether the retention policy that was read cannot be trusted: it is the default because
    /// the file could not be read, or because its own `retention` is invalid. What the
    /// collector deletes depends on it.
    pub fn retention_unknown(&self) -> bool {
        match self {
            Self::Unreadable(_) | Self::Damaged(_) => true,
            Self::Fields(fields) => fields.iter().any(|f| f == "retention"),
        }
    }
}

impl std::fmt::Display for SettingsFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreadable(why) | Self::Damaged(why) => f.write_str(why),
            Self::Fields(fields) => write!(f, "invalid fields: {}", fields.join(", ")),
        }
    }
}

/// What reading `settings.json` gave: the settings to use (the defaults for what could not be
/// read) and what was wrong with the file, if anything.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SettingsRead {
    pub settings: Settings,
    pub fault: Option<SettingsFault>,
}

/// The fault of the settings file, shared between the places that must know it.
pub type SharedFault = std::sync::Arc<std::sync::RwLock<Option<SettingsFault>>>;

/// Reads with `read`, again after `pause` while the retention policy is unknown, up to
/// `attempts` times: a file held by an antivirus at logon is free a moment later.
pub fn read_with_retries(
    read: &dyn Fn() -> SettingsRead,
    attempts: u32,
    pause: std::time::Duration,
    sleep: &dyn Fn(std::time::Duration),
) -> SettingsRead {
    let mut result = read();
    for _ in 1..attempts {
        if !result
            .fault
            .as_ref()
            .is_some_and(SettingsFault::retention_unknown)
        {
            break;
        }
        sleep(pause);
        result = read();
    }
    result
}

impl Settings {
    /// The settings of the current user; the defaults when they cannot be read (see
    /// [`Settings::read`]).
    pub fn load() -> Self {
        Self::read().settings
    }

    /// Reads the settings of the current user, and says what was wrong with the file.
    pub fn read() -> SettingsRead {
        config_path().map_or_else(SettingsRead::default, |p| Self::read_from(&p))
    }

    /// Reads the settings stored at `path`; the defaults when it holds none.
    pub fn load_from(path: &Path) -> Self {
        Self::read_from(path).settings
    }

    /// Reads the settings stored at `path`.
    ///
    /// A missing file gives the defaults and no fault. A file that cannot be read as a whole, or
    /// in which some field is invalid (for instance a value written by a newer version), is a
    /// fault, and is copied to `<name>.bak` first (the next save would overwrite it); every
    /// valid field is kept, only the invalid ones fall back to their default.
    pub fn read_from(path: &Path) -> SettingsRead {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return SettingsRead::default(),
            Err(e) => {
                log::warn!("cannot read {}: {e}", path.display());
                return SettingsRead {
                    settings: Self::default(),
                    fault: Some(SettingsFault::Unreadable(format!("{e}"))),
                };
            }
        };
        let (settings, fault) = match settings_text(&bytes) {
            Ok(text) => Self::parse_lenient(text),
            Err(cause) => (Self::default(), Some(SettingsFault::Unreadable(cause))),
        };
        if fault.is_some() {
            let backup = backup_path(path);
            log::warn!(
                "{} is damaged or has invalid fields, kept as {}",
                path.display(),
                backup.display()
            );
            if let Err(e) = std::fs::write(&backup, &bytes) {
                log::warn!("cannot write {}: {e}", backup.display());
            }
        }
        SettingsRead { settings, fault }
    }

    /// Parses settings text; the fault says what had to be dropped.
    fn parse_lenient(text: &str) -> (Self, Option<SettingsFault>) {
        if let Ok(settings) = serde_json::from_str::<Settings>(text) {
            return (settings, None);
        }
        let fields = match serde_json::from_str(text) {
            Ok(serde_json::Value::Object(fields)) => fields,
            Ok(_) => {
                let fault = SettingsFault::Damaged("the file is not a list of settings".into());
                return (Self::default(), Some(fault));
            }
            Err(e) => {
                return (
                    Self::default(),
                    Some(SettingsFault::Damaged(format!("{e}"))),
                );
            }
        };
        let mut dropped = Vec::new();
        let valid: serde_json::Map<String, serde_json::Value> = fields
            .into_iter()
            .filter(|(key, value)| {
                let one = serde_json::Map::from_iter([(key.clone(), value.clone())]);
                let ok = serde_json::from_value::<SettingsWire>(one.into()).is_ok();
                if !ok {
                    log::warn!("settings field `{key}` is invalid, using its default");
                    dropped.push(key.clone());
                }
                ok
            })
            .collect();
        let settings = serde_json::from_value(valid.into()).unwrap_or_default();
        (settings, Some(SettingsFault::Fields(dropped)))
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let path =
            config_path().ok_or_else(|| anyhow::anyhow!("configuration directory not found"))?;
        self.save_to(&path)
    }

    /// [`Settings::save`] for settings that come from a read that failed (see
    /// [`Settings::save_to_replacing_unread`]).
    pub fn save_replacing_unread(&self) -> anyhow::Result<()> {
        let path =
            config_path().ok_or_else(|| anyhow::anyhow!("configuration directory not found"))?;
        self.save_to_replacing_unread(&path)
    }

    /// Writes the settings to `path`, creating its directory. The content goes to a temporary
    /// file of the same directory, which then replaces the target in one step: a crash leaves
    /// either the old file or the new one, never a truncated one.
    ///
    /// A file that could not be read as it is (see [`Settings::read_from`]) is copied to
    /// `<name>.bad` first, and nothing is written when it cannot be kept: the settings in
    /// memory may be the defaults, and the file the only copy of the user's.
    pub fn save_to(&self, path: &Path) -> anyhow::Result<()> {
        self.write_to(path)
    }

    /// [`Settings::save_to`] for settings that come from a read that failed (they are the
    /// defaults, not the user's). The file may have become readable since: it is then the
    /// user's settings, and [`SettingsFileReadable`] is returned instead of replacing it.
    pub fn save_to_replacing_unread(&self, path: &Path) -> anyhow::Result<()> {
        let readable = std::fs::read(path).is_ok_and(|bytes| {
            settings_text(&bytes).is_ok_and(|text| {
                !Self::parse_lenient(text)
                    .1
                    .is_some_and(|fault| fault.retention_unknown())
            })
        });
        if readable {
            return Err(SettingsFileReadable.into());
        }
        self.save_to(path)
    }

    fn write_to(&self, path: &Path) -> anyhow::Result<()> {
        use std::io::Write;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        keep_unusable_file(path)?;
        let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
        tmp_name.push(format!(".{}.tmp", std::process::id()));
        let tmp = path.with_file_name(tmp_name);
        let write = || -> std::io::Result<()> {
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(serde_json::to_string_pretty(self)?.as_bytes())?;
            file.sync_all()?;
            std::fs::rename(&tmp, path)
        };
        write().inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })?;
        Ok(())
    }
}

/// The text of a settings file: UTF-8, with or without the byte order mark that Notepad and
/// PowerShell 5.1 (`Set-Content -Encoding UTF8`) put in front. A UTF-16 file (the same tools
/// write them) is not read, and the cause says so.
fn settings_text(bytes: &[u8]) -> Result<&str, String> {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return Err(
            "the file is saved as UTF-16; save it again as UTF-8 (or delete it to start over)"
                .into(),
        );
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    std::str::from_utf8(bytes).map_err(|e| format!("the text is not valid: {e}"))
}

/// A save of settings that were never read was refused: the file can be read now, so it holds
/// the user's settings, and the defaults in memory are not written over it.
#[derive(Debug)]
pub struct SettingsFileReadable;

impl std::fmt::Display for SettingsFileReadable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the settings file can be read again, so it was not replaced")
    }
}

impl std::error::Error for SettingsFileReadable {}

/// How many copies of damaged settings files are kept at most (`.bad`, `.bad.1`, ...).
const KEPT_COPIES: u32 = 5;

/// Copies the file at `path` to `<name>.bad` when it exists and cannot be used as it is. A copy
/// that is already there is never overwritten: the first one is the original damaged file, the
/// next ones go to `.bad.1` to `.bad.4`, and once those are taken no more are kept (the save goes
/// on). The same content is kept once. A file that cannot be read at all cannot be kept either:
/// that is an error, the save must not go on.
fn keep_unusable_file(path: &Path) -> anyhow::Result<()> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => anyhow::bail!(
            "{} cannot be read, so it is not replaced: {e}",
            path.display()
        ),
    };
    let intact = settings_text(&bytes).is_ok_and(|text| Settings::parse_lenient(text).1.is_none());
    if intact {
        return Ok(());
    }
    let mut target = None;
    for n in 0..KEPT_COPIES {
        let slot = bad_path(path, n);
        if !slot.is_file() {
            target = Some(slot);
            break;
        }
        if std::fs::read(&slot).is_ok_and(|kept| kept == bytes) {
            return Ok(());
        }
    }
    let Some(bad) = target else {
        log::warn!("{KEPT_COPIES} copies of a damaged settings file are kept already");
        return Ok(());
    };
    std::fs::write(&bad, &bytes).map_err(|e| {
        anyhow::anyhow!(
            "{} is damaged and cannot be kept as {}, so it is not replaced: {e}",
            path.display(),
            bad.display()
        )
    })
}

/// `settings.json` -> `settings.json.bad` (n = 0), `settings.json.bad.1` (n = 1), ...
fn bad_path(path: &Path, n: u32) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".bad");
    if n > 0 {
        name.push(format!(".{n}"));
    }
    path.with_file_name(name)
}

/// `settings.json` -> `settings.json.bak`.
fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".bak");
    path.with_file_name(name)
}
