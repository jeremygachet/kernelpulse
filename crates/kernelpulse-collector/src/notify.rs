//! Desktop notifications of critical anomalies and of collector startup warnings.
//!
//! The collector sends them, so they work with the interface closed. What deserves a bubble is
//! decided by [`NotifyPolicy`]:
//!
//! - only anomalies of the minimum severity (Critical by default) notify;
//! - at most [`NotifyPolicy::cap_count`] bubbles per [`NotifyPolicy::cap_window_secs`]; the rest
//!   is gathered in **one** digest ("4 more problems: open KernelPulse");
//! - an episode is notified once, unless it gets worse; one program and kind at most once per
//!   [`NotifyPolicy::per_kind_delay_secs`], also across restarts (state kept in `meta`);
//! - the first five minutes after the start, and after a time gap (the machine slept), are a
//!   grace period: critical anomalies seen then are **deferred**, not lost;
//! - an impersonation and the startup security alerts are exempt from the grace period, the cap,
//!   the delays and the snooze. Past [`NotifyPolicy::security_cap_per_hour`] impersonations per
//!   hour they are counted in a digest of their own, never dropped.
//!
//! Texts are fixed sentences in the user's language; the only text taken from the computer is
//! the escaped name of the program of an individual bubble. No process argument, path or
//! free-form analyzer message ever appears.

use std::collections::{BTreeMap, HashMap, VecDeque};

use anyhow::Result;
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::config::{MAX_SNOOZE_SECS, NotifyPreset, Settings};
use kernelpulse_core::history::gap_threshold;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::lang::{Lang, lang_from_locale};
use kernelpulse_core::model::Pid;
use kernelpulse_core::text::plain_text_name;
use serde_json::{Value, json};

/// Longest program name shown in a notification (characters).
const MAX_NAME_CHARS: usize = 40;
/// Grace period after the start and after a time gap (s).
pub const GRACE_SECS: f64 = 300.0;
/// Most critical anomalies kept for the end of the grace period.
const MAX_DEFERRED: usize = 50;
/// Most (program, kind) delays kept, and how long (s).
const MAX_STATE_ENTRIES: usize = 200;
const STATE_TTL_SECS: f64 = 24.0 * 3600.0;
/// A stored state larger than this is not even parsed.
const MAX_STATE_BYTES: usize = 64 * 1024;
/// Longest program name kept in a state key (bytes).
const MAX_KEY_NAME_BYTES: usize = 128;
/// Most episodes remembered.
const MAX_EPISODES: usize = 4096;
/// Wait before a digest goes out, so that a whole burst is counted in one message (s).
const DIGEST_DELAY_SECS: f64 = 60.0;
/// The statistics are written to `meta` at this period (s).
const STATS_PERIOD_SECS: f64 = 3600.0;

/// `meta` key of the persistent delays.
pub const META_STATE: &str = "notify_state";
/// `meta` key of the counters (read by the Diagnostic).
pub const META_STATS: &str = "notify_stats";

/// What deserves a notification, and how many. The defaults are the product's; the settings
/// override them.
#[derive(Debug, Clone, PartialEq)]
pub struct NotifyPolicy {
    /// Anomalies below it never notify.
    pub min_severity: Severity,
    /// Bubbles allowed per window; the surplus goes to the digest.
    pub cap_count: usize,
    pub cap_window_secs: f64,
    /// Minimum time between two notifications of the same program and kind (s).
    pub per_kind_delay_secs: f64,
    pub grace_secs: f64,
    /// Individual impersonation alerts per hour; the surplus goes to the security digest.
    pub security_cap_per_hour: usize,
    /// Notifications are held until this time (Unix seconds), except the security alerts.
    pub snooze_until: Option<f64>,
    /// Only impersonations notify (the Silent level).
    pub impersonation_only: bool,
    /// Kinds the user switched off. An impersonation is never held back by this list.
    pub muted_kinds: Vec<AnomalyKind>,
}

impl Default for NotifyPolicy {
    fn default() -> Self {
        Self {
            min_severity: Severity::Critical,
            cap_count: 3,
            cap_window_secs: 600.0,
            per_kind_delay_secs: 15.0 * 60.0,
            grace_secs: GRACE_SECS,
            security_cap_per_hour: 10,
            snooze_until: None,
            impersonation_only: false,
            muted_kinds: Vec::new(),
        }
    }
}

/// Something that can show a desktop notification.
pub trait Notifier {
    fn send(&self, title: &str, body: &str) -> Result<()>;
}

/// The real back-end (notify-rust). On Linux the D-Bus connection is opened for each
/// notification and released right after, so an idle collector holds none.
pub struct SystemNotifier;

impl Notifier for SystemNotifier {
    fn send(&self, title: &str, body: &str) -> Result<()> {
        let handle = notify_rust::Notification::new()
            .appname("KernelPulse")
            .summary(title)
            .body(body)
            .show()?;
        drop(handle);
        Ok(())
    }
}

/// The language of the texts: the setting, else the system locale.
pub fn resolve_lang(setting: Option<Lang>) -> Lang {
    setting.unwrap_or_else(|| lang_from_locale(&sys_locale::get_locale().unwrap_or_default()))
}

/// Counters of what the policy did, since the collector started.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NotifyStats {
    /// Messages shown, digests included.
    pub sent: u64,
    /// Problems that went to a digest instead of a bubble of their own.
    pub grouped: u64,
    /// Critical anomalies put aside during a grace period.
    pub deferred: u64,
    /// Anomalies not notified, by reason: `severity`, `kind_muted` (the Silent level or a kind
    /// the user switched off), `episode`, `cooldown`, `snoozed`, `grace_ended`.
    suppressed: BTreeMap<&'static str, u64>,
}

impl NotifyStats {
    /// How many anomalies were suppressed for `reason`.
    pub fn suppressed(&self, reason: &str) -> u64 {
        self.suppressed.get(reason).copied().unwrap_or(0)
    }

    fn suppress(&mut self, reason: &'static str) {
        *self.suppressed.entry(reason).or_insert(0) += 1;
    }

    fn to_json(&self, since: f64, now: f64) -> String {
        json!({
            "v": 1,
            "since": since,
            "updated": now,
            "sent": self.sent,
            "grouped": self.grouped,
            "deferred": self.deferred,
            "suppressed": self.suppressed,
        })
        .to_string()
    }
}

/// One episode of the analyzer, as the anomaly itself tells it: the process, the kind and the
/// first detection (an escalation keeps all three).
type EpisodeId = (Pid, AnomalyKind, u64);

fn episode_id(a: &Anomaly) -> EpisodeId {
    (a.pid, a.kind, a.since.to_bits())
}

/// Problems waiting for one summary message.
#[derive(Debug, Default)]
struct Digest {
    count: u64,
    first: f64,
    last_sent: Option<f64>,
}

impl Digest {
    fn add(&mut self, now: f64) {
        if self.count == 0 {
            self.first = now;
        }
        self.count += 1;
    }

    /// The count to announce, when the burst had time to end and the previous digest is old
    /// enough. The count is kept until it is taken.
    fn take_due(&mut self, now: f64, window: f64) -> Option<u64> {
        let waited = now - self.first >= DIGEST_DELAY_SECS;
        let free = self.last_sent.is_none_or(|t| now - t >= window);
        if self.count == 0 || !waited || !free {
            return None;
        }
        self.last_sent = Some(now);
        Some(std::mem::take(&mut self.count))
    }
}

/// Decides what is worth a notification and hands it to the back-end.
pub struct Notifications {
    notifier: Box<dyn Notifier>,
    policy: NotifyPolicy,
    startup_done: bool,
    /// Step between two calls beyond which the machine is taken to have slept (s).
    gap_secs: f64,
    last_now: Option<f64>,
    grace_until: Option<f64>,
    /// Last notification by (kind, program name).
    delays: HashMap<String, f64>,
    /// The worst severity notified (or grouped) by episode, and when.
    episodes: HashMap<EpisodeId, (Severity, f64)>,
    /// Times of the bubbles of the cap window.
    bubbles: VecDeque<f64>,
    /// Times of the impersonation alerts of the last hour.
    security: VecDeque<f64>,
    deferred: Vec<Anomaly>,
    digest: Digest,
    security_digest: Digest,
    lang: Lang,
    state_loaded: bool,
    state_dirty: bool,
    started_at: Option<f64>,
    stats_written: Option<f64>,
    stats: NotifyStats,
}

impl Notifications {
    /// A policy whose grace period starts at the first cycle it sees.
    pub fn new(notifier: Box<dyn Notifier>) -> Self {
        Self {
            notifier,
            policy: NotifyPolicy::default(),
            startup_done: false,
            gap_secs: gap_threshold(5.0),
            last_now: None,
            grace_until: None,
            delays: HashMap::new(),
            episodes: HashMap::new(),
            bubbles: VecDeque::new(),
            security: VecDeque::new(),
            deferred: Vec::new(),
            digest: Digest::default(),
            security_digest: Digest::default(),
            lang: Lang::En,
            state_loaded: false,
            state_dirty: false,
            started_at: None,
            stats_written: None,
            stats: NotifyStats::default(),
        }
    }

    /// A policy of a collector that started at `start` (Unix seconds): its grace period ends
    /// `grace_secs` later. For tests, which drive the clock themselves.
    pub fn with_start(notifier: Box<dyn Notifier>, start: f64) -> Self {
        let mut n = Self::new(notifier);
        n.grace_until = Some(start + n.policy.grace_secs);
        n
    }

    pub fn system() -> Self {
        Self::new(Box::new(SystemNotifier))
    }

    pub fn policy(&self) -> &NotifyPolicy {
        &self.policy
    }

    pub fn policy_mut(&mut self) -> &mut NotifyPolicy {
        &mut self.policy
    }

    pub fn stats(&self) -> &NotifyStats {
        &self.stats
    }

    /// Takes the part of the policy that the settings own: the level, the muted kinds and the
    /// snooze. Called at every cycle with the shared settings, so a reload applies at once.
    /// The cap, the delays and the grace period are the product's and stay as they are.
    pub fn apply_settings(&mut self, settings: &Settings, now: f64) {
        let p = &mut self.policy;
        let (min_severity, impersonation_only) = match settings.notification_policy.preset {
            NotifyPreset::Silent => (Severity::Critical, true),
            NotifyPreset::Balanced => (Severity::Critical, false),
            NotifyPreset::Detailed => (Severity::Warning, false),
        };
        p.min_severity = min_severity;
        p.impersonation_only = impersonation_only;
        if p.muted_kinds != settings.notification_policy.muted_kinds {
            p.muted_kinds
                .clone_from(&settings.notification_policy.muted_kinds);
        }
        p.snooze_until = settings
            .notifications_snoozed_until
            .filter(|t| t.is_finite())
            .map(|t| t.min(now + MAX_SNOOZE_SECS));
    }

    /// Tells the policy the sampling interval, which sets how long a silence has to last to be
    /// a time gap (the same rule as the history's).
    pub fn set_expected_interval(&mut self, secs: f64) {
        self.gap_secs = gap_threshold(secs);
    }

    /// Notifies the new anomalies of one cycle that deserve it. `fresh` is what the analyzer
    /// found new; `still_active` tells whether an anomaly deferred during a grace period is
    /// still detected when it ends. `now` is Unix seconds.
    pub fn on_anomalies(
        &mut self,
        fresh: &[Anomaly],
        still_active: &dyn Fn(&Anomaly) -> bool,
        now: f64,
        enabled: bool,
        lang: Lang,
    ) {
        self.lang = lang;
        self.advance_clock(now);
        if !enabled {
            self.deferred.clear();
            return;
        }
        let in_grace = self.in_grace(now);
        if !in_grace && !self.deferred.is_empty() {
            for a in std::mem::take(&mut self.deferred) {
                if still_active(&a) {
                    self.handle(&a, false, now);
                } else {
                    self.stats.suppress("grace_ended");
                }
            }
        }
        for a in fresh {
            self.handle(a, in_grace, now);
        }
        self.flush_digests(now, in_grace);
    }

    /// Notifies the startup warnings of the collector, once per start. They are security
    /// alerts: only the general switch holds them back.
    pub fn on_startup(&mut self, warnings: &[String], enabled: bool, lang: Lang) {
        if self.startup_done || warnings.is_empty() {
            return;
        }
        self.startup_done = true;
        if !enabled {
            return;
        }
        for key in warnings {
            let (title, body) = startup_text(key, lang);
            self.deliver(&title, &body);
        }
    }

    fn in_grace(&self, now: f64) -> bool {
        self.grace_until.is_some_and(|until| now < until)
    }

    /// Starts the grace period at the first cycle and after a time gap.
    fn advance_clock(&mut self, now: f64) {
        let gap = self.last_now.is_some_and(|last| now - last > self.gap_secs);
        if gap || self.grace_until.is_none() {
            self.grace_until = Some(now + self.policy.grace_secs);
        }
        self.last_now = Some(now);
        self.started_at.get_or_insert(now);
    }

    fn snoozed(&self, now: f64) -> bool {
        self.policy.snooze_until.is_some_and(|until| now < until)
    }

    fn handle(&mut self, a: &Anomaly, in_grace: bool, now: f64) {
        if a.severity < self.policy.min_severity {
            self.stats.suppress("severity");
            return;
        }
        if a.kind == AnomalyKind::Impersonation {
            self.security_alert(a, now);
            return;
        }
        if self.policy.impersonation_only || self.policy.muted_kinds.contains(&a.kind) {
            self.stats.suppress("kind_muted");
            return;
        }
        let id = episode_id(a);
        let prior = self.episodes.get(&id).map(|e| e.0);
        if prior >= Some(a.severity) {
            self.stats.suppress("episode");
            return;
        }
        if self.snoozed(now) {
            self.stats.suppress("snoozed");
            return;
        }
        if in_grace {
            self.defer(a, now);
            return;
        }
        let key = delay_key(a);
        let escalation = prior.is_some();
        if !escalation
            && self
                .delays
                .get(&key)
                .is_some_and(|t| (0.0..self.policy.per_kind_delay_secs).contains(&(now - t)))
        {
            self.stats.suppress("cooldown");
            return;
        }
        self.remember_episode(id, a.severity, now);
        self.bubbles
            .retain(|t| (0.0..self.policy.cap_window_secs).contains(&(now - t)));
        if self.bubbles.len() >= self.policy.cap_count {
            self.digest.add(now);
            self.stats.grouped += 1;
            return;
        }
        self.bubbles.push_back(now);
        self.delays.insert(key, now);
        self.trim_delays(now);
        self.state_dirty = true;
        let (title, body) = anomaly_text(a, self.lang);
        self.deliver(&title, &body);
    }

    /// An impersonation: notified in its own cycle, whatever else is going on, up to the
    /// hourly safety cap. Beyond it, it is counted in the security digest.
    fn security_alert(&mut self, a: &Anomaly, now: f64) {
        self.security.retain(|t| (0.0..3600.0).contains(&(now - t)));
        if self.security.len() >= self.policy.security_cap_per_hour {
            self.security_digest.add(now);
            self.stats.grouped += 1;
            return;
        }
        self.security.push_back(now);
        let (title, body) = anomaly_text(a, self.lang);
        self.deliver(&title, &body);
    }

    /// Puts a critical anomaly of the grace period aside; past the bound it goes to the digest.
    fn defer(&mut self, a: &Anomaly, now: f64) {
        if self.deferred.len() >= MAX_DEFERRED {
            self.remember_episode(episode_id(a), a.severity, now);
            self.digest.add(now);
            self.stats.grouped += 1;
        } else {
            self.deferred.push(a.clone());
            self.stats.deferred += 1;
        }
    }

    fn remember_episode(&mut self, id: EpisodeId, severity: Severity, now: f64) {
        if self.episodes.len() >= MAX_EPISODES && !self.episodes.contains_key(&id) {
            self.episodes.retain(|_, e| now - e.1 < STATE_TTL_SECS);
            if self.episodes.len() >= MAX_EPISODES
                && let Some(oldest) = self
                    .episodes
                    .iter()
                    .min_by(|a, b| a.1.1.total_cmp(&b.1.1))
                    .map(|(k, _)| *k)
            {
                self.episodes.remove(&oldest);
            }
        }
        let worst = self
            .episodes
            .get(&id)
            .map_or(severity, |e| e.0.max(severity));
        self.episodes.insert(id, (worst, now));
    }

    /// Sends the digests that are due. The security digest is exempt from the grace period;
    /// the general one is not: what waits there waits.
    fn flush_digests(&mut self, now: f64, in_grace: bool) {
        let window = self.policy.cap_window_secs;
        if let Some(count) = self.security_digest.take_due(now, window) {
            let (title, body) = security_digest_text(count, self.lang);
            self.deliver(&title, &body);
        }
        if in_grace {
            return;
        }
        if let Some(count) = self.digest.take_due(now, window) {
            let (title, body) = digest_text(count, self.lang);
            self.deliver(&title, &body);
        }
    }

    fn deliver(&mut self, title: &str, body: &str) {
        self.stats.sent += 1;
        if let Err(e) = self.notifier.send(title, body) {
            log::warn!("desktop notification failed: {e:#}");
        }
    }

    // ---- Persistent state --------------------------------------------------------------------

    /// Number of (program, kind) delays kept.
    pub fn state_len(&self) -> usize {
        self.delays.len()
    }

    /// Number of anomalies waiting for the end of the grace period.
    pub fn deferred_len(&self) -> usize {
        self.deferred.len()
    }

    /// Keeps the delays of the last day, the newest [`MAX_STATE_ENTRIES`] of them.
    fn trim_delays(&mut self, now: f64) {
        self.delays
            .retain(|_, t| (0.0..STATE_TTL_SECS).contains(&(now - *t)));
        if self.delays.len() > MAX_STATE_ENTRIES {
            let mut times: Vec<f64> = self.delays.values().copied().collect();
            times.sort_by(|a, b| b.total_cmp(a));
            let oldest_kept = times[MAX_STATE_ENTRIES - 1];
            self.delays.retain(|_, t| *t >= oldest_kept);
            // Equal times at the border: drop what is still too many.
            while self.delays.len() > MAX_STATE_ENTRIES {
                let Some(k) = self.delays.keys().next().cloned() else {
                    break;
                };
                self.delays.remove(&k);
            }
        }
    }

    /// The delays as stored in `meta`: expired and surplus entries are left out.
    pub fn state_json(&mut self, now: f64) -> String {
        self.trim_delays(now);
        let mut entries: Vec<(&String, &f64)> = self.delays.iter().collect();
        entries.sort_by(|a, b| b.1.total_cmp(a.1).then_with(|| a.0.cmp(b.0)));
        json!({ "v": 1, "entries": entries }).to_string()
    }

    /// Reads a stored state. A value that is too large, not JSON or not of the expected shape
    /// is ignored (the delays start empty); so is any entry that is expired, in the future or
    /// malformed.
    pub fn restore(&mut self, raw: &str, now: f64) {
        if raw.len() > MAX_STATE_BYTES {
            log::warn!("notification state ignored: {} bytes", raw.len());
            return;
        }
        let Ok(value) = serde_json::from_str::<Value>(raw) else {
            log::warn!("notification state ignored: not valid JSON");
            return;
        };
        let Some(entries) = value.get("entries").and_then(Value::as_array) else {
            return;
        };
        for e in entries {
            let (Some(key), Some(t)) = (
                e.get(0).and_then(Value::as_str),
                e.get(1).and_then(Value::as_f64),
            ) else {
                continue;
            };
            if key.len() > MAX_KEY_NAME_BYTES + 32 || !t.is_finite() {
                continue;
            }
            if !(0.0..STATE_TTL_SECS).contains(&(now - t)) {
                continue;
            }
            let slot = self.delays.entry(key.to_string()).or_insert(t);
            *slot = slot.max(t);
        }
        self.trim_delays(now);
    }

    /// Reads the stored delays, once. Called before the first decision of the collector.
    pub fn load_from(&mut self, store: &Store, now: f64) {
        if self.state_loaded {
            return;
        }
        self.state_loaded = true;
        match store.meta_get(META_STATE) {
            Ok(Some(raw)) => self.restore(&raw, now),
            Ok(None) => {}
            Err(e) => log::warn!("cannot read the notification state: {e:#}"),
        }
    }

    /// Writes the delays when they changed, and the counters once an hour.
    pub fn save_to(&mut self, store: &Store, now: f64) {
        if self.state_dirty {
            match store.meta_set(META_STATE, &self.state_json(now)) {
                Ok(()) => self.state_dirty = false,
                Err(e) => log::warn!("cannot write the notification state: {e:#}"),
            }
        }
        let due = self
            .stats_written
            .is_none_or(|t| now - t >= STATS_PERIOD_SECS);
        if !due {
            return;
        }
        let since = self.started_at.unwrap_or(now);
        let json = self.stats.to_json(since, now);
        log::info!("notifications since start: {json}");
        match store.meta_set(META_STATS, &json) {
            Ok(()) => self.stats_written = Some(now),
            Err(e) => log::warn!("cannot write the notification counters: {e:#}"),
        }
    }
}

/// Key of the delay of a program and kind. The name is cut so that the table stays small.
fn delay_key(a: &Anomaly) -> String {
    let mut end = a.name.len().min(MAX_KEY_NAME_BYTES);
    while !a.name.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\u{1f}{}", a.kind.label_key(), &a.name[..end])
}

/// Title and body of the digest of the problems that did not get a bubble. A fixed sentence
/// and a count: no name from the computer.
pub fn digest_text(count: u64, lang: Lang) -> (String, String) {
    match lang {
        Lang::En => (
            "More problems detected".into(),
            format!(
                "{count} more {}: open KernelPulse",
                if count == 1 { "problem" } else { "problems" }
            ),
        ),
        Lang::Fr => (
            "Autres problèmes détectés".into(),
            format!(
                "{count} {} : ouvrez KernelPulse",
                if count == 1 {
                    "autre problème"
                } else {
                    "autres problèmes"
                }
            ),
        ),
    }
}

/// Title and body of the digest of the impersonations past the hourly cap.
pub fn security_digest_text(count: u64, lang: Lang) -> (String, String) {
    match lang {
        Lang::En => (
            "More suspicious program names".into(),
            format!(
                "Suspicious program names: {count} more. Open KernelPulse and scan them with your antivirus."
            ),
        ),
        Lang::Fr => (
            "Autres noms de programme suspects".into(),
            format!(
                "Noms de programme suspects : {count} de plus. Ouvrez KernelPulse et analysez-les avec votre antivirus."
            ),
        ),
    }
}

/// The program name as safe plain text: the name comes from the computer, and notification
/// daemons may render markup, so it is escaped and flattened, then cut to the limit.
fn short_name(name: &str) -> String {
    plain_text_name(name, MAX_NAME_CHARS)
}

/// Title and body for a critical anomaly. Built from fixed sentences and the program name only.
pub fn anomaly_text(a: &Anomaly, lang: Lang) -> (String, String) {
    let name = short_name(&a.name);
    match (a.kind, lang) {
        (AnomalyKind::Impersonation, Lang::En) => (
            "Suspicious program name".into(),
            format!("{name} may not be what it claims to be: scan it with your antivirus."),
        ),
        (AnomalyKind::Impersonation, Lang::Fr) => (
            "Nom de programme suspect".into(),
            format!(
                "{name} n'est peut-être pas ce qu'il prétend : analysez-le avec votre antivirus."
            ),
        ),
        // An attention-level problem (the Detailed level): never called critical.
        _ if a.severity < Severity::Critical => match lang {
            Lang::En => (
                "Problem detected".into(),
                format!("{name} shows a problem: open KernelPulse to see it."),
            ),
            Lang::Fr => (
                "Problème détecté".into(),
                format!("{name} présente un problème : ouvrez KernelPulse pour le voir."),
            ),
        },
        (_, Lang::En) => (
            "Critical problem detected".into(),
            format!("{name} shows a critical problem: open KernelPulse to see it."),
        ),
        (_, Lang::Fr) => (
            "Problème critique détecté".into(),
            format!("{name} présente un problème critique : ouvrez KernelPulse pour le voir."),
        ),
    }
}

/// Title and body for a startup warning key.
pub fn startup_text(key: &str, lang: Lang) -> (String, String) {
    match (key, lang) {
        ("autostart_hash_changed", Lang::En) => (
            "Autostart program changed".into(),
            "The program started at login is not the one that was registered.".into(),
        ),
        ("autostart_hash_changed", Lang::Fr) => (
            "Programme de démarrage modifié".into(),
            "Le programme lancé à l'ouverture de session n'est plus celui enregistré.".into(),
        ),
        ("autostart_record_missing", Lang::En) => (
            "Autostart program not verified".into(),
            "The program started at login cannot be checked: its record is missing.".into(),
        ),
        ("autostart_record_missing", Lang::Fr) => (
            "Programme de démarrage non vérifié".into(),
            "Le programme lancé à l'ouverture de session ne peut pas être vérifié : son enregistrement est absent."
                .into(),
        ),
        ("data_dir_exposed", Lang::En) => (
            "Data folder not private".into(),
            "Other users can write to the folder that holds the history: they could replace it."
                .into(),
        ),
        ("data_dir_exposed", Lang::Fr) => (
            "Dossier de données non privé".into(),
            "D'autres utilisateurs peuvent écrire dans le dossier de l'historique : ils pourraient le remplacer."
                .into(),
        ),
        (_, Lang::En) => (
            "KernelPulse warning".into(),
            "The collector reported a warning at startup: open KernelPulse to see it.".into(),
        ),
        (_, Lang::Fr) => (
            "Avertissement KernelPulse".into(),
            "Le collecteur a signalé un avertissement au démarrage : ouvrez KernelPulse.".into(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Result;
    use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
    use kernelpulse_core::history::store::Store;
    use kernelpulse_core::lang::Lang;
    use std::sync::{Arc, Mutex};

    type Sent = Arc<Mutex<Vec<(String, String)>>>;

    struct Fake(Sent);

    impl Notifier for Fake {
        fn send(&self, title: &str, body: &str) -> Result<()> {
            self.0.lock().unwrap().push((title.into(), body.into()));
            Ok(())
        }
    }

    /// A collector started at time 0: its grace period ends at `GRACE_SECS`.
    fn setup() -> (Notifications, Sent) {
        let sent = Sent::default();
        let mut n = Notifications::with_start(Box::new(Fake(sent.clone())), 0.0);
        // A slow cadence: a time gap is a step of more than half an hour.
        n.set_expected_interval(600.0);
        (n, sent)
    }

    /// Well after the grace period of a collector started at time 0.
    const T0: f64 = 10_000.0;

    fn anomaly(name: &str, kind: AnomalyKind, severity: Severity) -> Anomaly {
        Anomaly {
            pid: 42,
            name: name.into(),
            kind,
            severity,
            message: "secret --token=abc /home/me/x".into(),
            since: 0.0,
        }
    }

    fn crit(name: &str) -> Anomaly {
        anomaly(name, AnomalyKind::ForkBomb, Severity::Critical)
    }

    /// A critical anomaly of its own episode (PID and start time tell the episodes apart).
    fn crit_ep(name: &str, pid: u32, since: f64) -> Anomaly {
        Anomaly {
            pid,
            since,
            ..crit(name)
        }
    }

    fn impersonation(pid: u32, since: f64) -> Anomaly {
        Anomaly::impersonation(pid, "svchost.exe", "svchost.exe", since)
    }

    fn all_active(_: &Anomaly) -> bool {
        true
    }

    fn none_active(_: &Anomaly) -> bool {
        false
    }

    fn fire(n: &mut Notifications, list: &[Anomaly], now: f64) {
        n.on_anomalies(list, &all_active, now, true, Lang::En);
    }

    fn count(sent: &Sent) -> usize {
        sent.lock().unwrap().len()
    }

    fn bodies(sent: &Sent) -> Vec<String> {
        sent.lock().unwrap().iter().map(|m| m.1.clone()).collect()
    }

    #[test]
    fn warning_and_info_never_notify_by_default() {
        let (mut n, sent) = setup();
        let list: Vec<Anomaly> = AnomalyKind::ALL
            .iter()
            .enumerate()
            .flat_map(|(i, kind)| {
                [
                    Anomaly {
                        pid: 100 + i as u32,
                        ..anomaly("a", *kind, Severity::Warning)
                    },
                    Anomaly {
                        pid: 200 + i as u32,
                        ..anomaly("b", *kind, Severity::Info)
                    },
                ]
            })
            .collect();
        fire(&mut n, &list, T0);
        assert_eq!(count(&sent), 0);
        assert_eq!(n.stats().suppressed("severity"), list.len() as u64);
        // Only the minimum severity of the policy decides: it is Critical by default.
        assert_eq!(NotifyPolicy::default().min_severity, Severity::Critical);
    }

    #[test]
    fn at_most_three_notifications_per_ten_minutes_then_one_digest() {
        let (mut n, sent) = setup();
        for i in 0..6u32 {
            fire(
                &mut n,
                &[crit_ep(&format!("p{i}"), 100 + i, T0)],
                T0 + f64::from(i),
            );
        }
        assert_eq!(
            count(&sent),
            3,
            "three bubbles, the others wait for the digest"
        );
        // The digest follows once the burst is over, and it is one message.
        for step in 0..30 {
            fire(&mut n, &[], T0 + 6.0 + f64::from(step) * 5.0);
        }
        assert_eq!(count(&sent), 4, "{:?}", bodies(&sent));
        assert!(bodies(&sent)[3].contains('3'), "{:?}", bodies(&sent));
        // Nothing more inside the same ten minutes, however many other problems appear.
        fire(&mut n, &[crit_ep("late", 900, T0 + 200.0)], T0 + 200.0);
        for step in 0..60 {
            fire(&mut n, &[], T0 + 201.0 + f64::from(step) * 5.0);
        }
        assert_eq!(count(&sent), 4, "{:?}", bodies(&sent));
        // Ten minutes after the first bubble the window is free again.
        fire(&mut n, &[crit_ep("fresh", 901, T0 + 700.0)], T0 + 700.0);
        // The bubble, then the digest that waited for the window: one problem.
        assert_eq!(count(&sent), 6, "{:?}", bodies(&sent));
        assert!(bodies(&sent)[4].starts_with("fresh"), "{:?}", bodies(&sent));
        assert_eq!(bodies(&sent)[5], "1 more problem: open KernelPulse");
    }

    #[test]
    fn digest_text_is_a_fixed_sentence_with_a_count() {
        assert_eq!(
            digest_text(4, Lang::En).1,
            "4 more problems: open KernelPulse"
        );
        let four_fr = "4 autres probl\u{e8}mes : ouvrez KernelPulse";
        assert_eq!(digest_text(4, Lang::Fr).1, four_fr);
        assert_eq!(
            digest_text(1, Lang::En).1,
            "1 more problem: open KernelPulse"
        );
        let one_fr = "1 autre probl\u{e8}me : ouvrez KernelPulse";
        assert_eq!(digest_text(1, Lang::Fr).1, one_fr);
        // No program name ever enters it: it is built from the count alone.
        let (mut n, sent) = setup();
        for i in 0..5u32 {
            let name = format!("<b>evil{i}</b>");
            fire(&mut n, &[crit_ep(&name, 100 + i, T0)], T0 + f64::from(i));
        }
        for step in 0..30 {
            fire(&mut n, &[], T0 + 5.0 + f64::from(step) * 5.0);
        }
        let digest = bodies(&sent).pop().unwrap();
        assert_eq!(digest, "2 more problems: open KernelPulse");
    }

    #[test]
    fn same_episode_never_renotifies() {
        let (mut n, sent) = setup();
        let a = crit_ep("p", 7, T0);
        fire(&mut n, std::slice::from_ref(&a), T0);
        // Long after the delay per program, the same episode is still the same episode.
        fire(&mut n, std::slice::from_ref(&a), T0 + 3.0 * 3600.0);
        fire(&mut n, &[a], T0 + 6.0 * 3600.0);
        assert_eq!(count(&sent), 1);
        assert_eq!(n.stats().suppressed("episode"), 2);
    }

    #[test]
    fn escalation_to_critical_notifies() {
        let (mut n, sent) = setup();
        n.policy_mut().min_severity = Severity::Warning;
        let warning = Anomaly {
            severity: Severity::Warning,
            ..crit_ep("p", 7, T0)
        };
        fire(&mut n, std::slice::from_ref(&warning), T0);
        assert_eq!(count(&sent), 1);
        fire(&mut n, &[warning], T0 + 5.0);
        assert_eq!(count(&sent), 1, "same severity, same episode");
        // The same episode gets worse: it is notified at once, delay per program or not.
        fire(&mut n, &[crit_ep("p", 7, T0)], T0 + 10.0);
        assert_eq!(count(&sent), 2);
        fire(&mut n, &[crit_ep("p", 7, T0)], T0 + 15.0);
        assert_eq!(count(&sent), 2);

        // With the default policy a critical anomaly after a warning is simply notified.
        let (mut n, sent) = setup();
        let warning = Anomaly {
            severity: Severity::Warning,
            ..crit_ep("q", 8, T0)
        };
        fire(&mut n, &[warning], T0);
        assert_eq!(count(&sent), 0);
        fire(&mut n, &[crit_ep("q", 8, T0)], T0 + 5.0);
        assert_eq!(count(&sent), 1);
    }

    #[test]
    fn cooldown_survives_collector_restart() {
        let store = Store::open_in_memory().unwrap();
        let (mut first, sent) = setup();
        first.load_from(&store, T0);
        fire(&mut first, &[crit_ep("p", 7, T0)], T0);
        assert_eq!(count(&sent), 1);
        first.save_to(&store, T0 + 1.0);

        // The collector restarts: new process, new episode of the same program and kind.
        let (mut second, sent2) = setup();
        second.load_from(&store, T0 + 400.0);
        fire(&mut second, &[crit_ep("p", 9, T0 + 400.0)], T0 + 400.0);
        assert_eq!(
            count(&sent2),
            0,
            "inside the delay of the same program and kind"
        );
        assert_eq!(second.stats().suppressed("cooldown"), 1);
        // Another kind, another program: not covered by it.
        let other_kind = Anomaly {
            kind: AnomalyKind::SustainedCpu,
            ..crit_ep("p", 10, T0 + 401.0)
        };
        fire(
            &mut second,
            &[other_kind, crit_ep("q", 11, T0 + 401.0)],
            T0 + 401.0,
        );
        assert_eq!(count(&sent2), 2);
        // Past the delay the program is notified again.
        fire(&mut second, &[crit_ep("p", 12, T0 + 1000.0)], T0 + 1000.0);
        assert_eq!(count(&sent2), 3);
    }

    #[test]
    fn critical_during_grace_is_deferred_not_lost() {
        let (mut n, sent) = setup();
        // Seen at second 100 of the collector, still there when the grace period ends.
        n.on_anomalies(
            &[crit_ep("kept", 1, 100.0)],
            &all_active,
            100.0,
            true,
            Lang::En,
        );
        n.on_anomalies(
            &[crit_ep("gone", 2, 100.0)],
            &all_active,
            101.0,
            true,
            Lang::En,
        );
        assert_eq!(count(&sent), 0, "nothing during the grace period");
        assert_eq!(n.stats().deferred, 2);
        let still = |a: &Anomaly| a.name == "kept";
        n.on_anomalies(&[], &still, 250.0, true, Lang::En);
        assert_eq!(count(&sent), 0);
        n.on_anomalies(&[], &still, GRACE_SECS + 1.0, true, Lang::En);
        assert_eq!(count(&sent), 1, "{:?}", bodies(&sent));
        assert!(bodies(&sent)[0].starts_with("kept"), "{:?}", bodies(&sent));
        assert_eq!(n.stats().suppressed("grace_ended"), 1);
        // Notified once: nothing more later.
        n.on_anomalies(&[], &still, GRACE_SECS + 60.0, true, Lang::En);
        assert_eq!(count(&sent), 1);

        // What does not fit under the cap joins the digest: the list is bounded.
        let (mut n, sent) = setup();
        for i in 0..80u32 {
            n.on_anomalies(
                &[crit_ep(&format!("d{i}"), 1000 + i, 10.0)],
                &all_active,
                10.0 + f64::from(i) * 0.1,
                true,
                Lang::En,
            );
        }
        assert!(n.deferred_len() <= 50, "{}", n.deferred_len());
        assert_eq!(n.stats().deferred, 50);
        assert_eq!(n.stats().grouped, 30, "the overflow goes to the digest");
        for step in 0..40 {
            n.on_anomalies(
                &[],
                &all_active,
                301.0 + f64::from(step) * 5.0,
                true,
                Lang::En,
            );
        }
        let texts = bodies(&sent);
        assert_eq!(texts.len(), 4, "three bubbles and one digest: {texts:?}");
        assert!(texts[3].contains("77"), "{texts:?}");
    }

    #[test]
    fn grace_period_after_start_and_after_gap_spares_only_impersonation_and_startup_security() {
        let (mut n, sent) = setup();
        n.set_expected_interval(5.0);
        // Startup: the grace period spares the security alerts and the impersonations.
        n.on_startup(&["autostart_hash_changed".to_string()], true, Lang::En);
        assert_eq!(count(&sent), 1);
        n.on_anomalies(
            &[crit_ep("fork", 1, 5.0), impersonation(2, 5.0)],
            &all_active,
            5.0,
            true,
            Lang::En,
        );
        assert_eq!(count(&sent), 2, "impersonation only: {:?}", bodies(&sent));
        // Normal life after the grace period: the deferred one is released.
        for i in 1..=80 {
            n.on_anomalies(&[], &all_active, 5.0 + 5.0 * f64::from(i), true, Lang::En);
        }
        assert_eq!(count(&sent), 3, "{:?}", bodies(&sent));
        fire(&mut n, &[crit_ep("calm", 3, 410.0)], 410.0);
        assert_eq!(count(&sent), 4);
        // The machine sleeps for hours: a new grace period starts at the wake-up.
        let wake = 50_000.0;
        n.on_anomalies(
            &[crit_ep("wake", 4, wake)],
            &all_active,
            wake,
            true,
            Lang::En,
        );
        n.on_anomalies(
            &[impersonation(5, wake)],
            &all_active,
            wake + 5.0,
            true,
            Lang::En,
        );
        assert_eq!(count(&sent), 5, "{:?}", bodies(&sent));
        assert!(bodies(&sent)[4].contains("svchost"), "{:?}", bodies(&sent));
        for i in 2..=61 {
            n.on_anomalies(&[], &all_active, wake + 5.0 * f64::from(i), true, Lang::En);
        }
        assert_eq!(
            count(&sent),
            6,
            "the one seen during the grace period comes out"
        );
    }

    #[test]
    fn startup_security_alerts_bypass_grace_cap_and_snooze() {
        for key in [
            "autostart_hash_changed",
            "autostart_record_missing",
            "data_dir_exposed",
        ] {
            let (mut n, sent) = setup();
            // Snoozed, and with the cap used up.
            for i in 0..3u32 {
                fire(&mut n, &[crit_ep(&format!("p{i}"), i, T0)], T0);
            }
            assert_eq!(count(&sent), 3);
            n.policy_mut().snooze_until = Some(f64::MAX);
            n.on_startup(&[key.to_string()], true, Lang::En);
            assert_eq!(count(&sent), 4, "{key}: {:?}", bodies(&sent));
        }
        // During the grace period of a fresh start.
        let (mut n, sent) = setup();
        n.on_anomalies(&[], &all_active, 1.0, true, Lang::En);
        n.policy_mut().snooze_until = Some(f64::MAX);
        n.on_startup(
            &[
                "autostart_hash_changed".to_string(),
                "data_dir_exposed".to_string(),
            ],
            true,
            Lang::En,
        );
        assert_eq!(count(&sent), 2);
        // Only the general switch stops them.
        let (mut n, sent) = setup();
        n.on_startup(&["data_dir_exposed".to_string()], false, Lang::En);
        assert_eq!(count(&sent), 0);
    }

    #[test]
    fn impersonation_is_never_suppressed_by_grace_digest_snooze_or_episode() {
        let (mut n, sent) = setup();
        n.set_expected_interval(100_000.0);
        n.policy_mut().snooze_until = Some(f64::MAX);
        // In the grace period and snoozed.
        fire(&mut n, &[impersonation(1, 5.0)], 5.0);
        assert_eq!(count(&sent), 1);
        // The same alert again: an impersonation is never absorbed by an episode.
        fire(&mut n, &[impersonation(1, 5.0)], 6.0);
        assert_eq!(count(&sent), 2);
        // With the global cap used up by other problems and a digest pending.
        n.policy_mut().snooze_until = None;
        for i in 0..6u32 {
            fire(
                &mut n,
                &[crit_ep(&format!("p{i}"), 10 + i, T0)],
                T0 + f64::from(i),
            );
        }
        assert_eq!(count(&sent), 5);
        fire(&mut n, &[impersonation(2, T0 + 10.0)], T0 + 10.0);
        assert_eq!(count(&sent), 6, "in the same cycle: {:?}", bodies(&sent));
        assert!(bodies(&sent)[5].contains("svchost"), "{:?}", bodies(&sent));
    }

    #[test]
    fn second_impersonation_of_same_name_is_notified() {
        let (mut n, sent) = setup();
        fire(&mut n, &[impersonation(1, T0)], T0);
        fire(&mut n, &[impersonation(2, T0 + 30.0)], T0 + 30.0);
        assert_eq!(count(&sent), 2);
    }

    #[test]
    fn impersonation_over_ten_per_hour_is_counted_in_a_digest_never_dropped() {
        let (mut n, sent) = setup();
        for i in 0..12u32 {
            fire(&mut n, &[impersonation(100 + i, T0)], T0 + f64::from(i));
        }
        assert_eq!(count(&sent), 10, "ten individual alerts first");
        for step in 0..30 {
            fire(&mut n, &[], T0 + 12.0 + f64::from(step) * 5.0);
        }
        let texts = bodies(&sent);
        assert_eq!(texts.len(), 11, "{texts:?}");
        assert!(
            texts[10].contains('2'),
            "the digest counts the two others: {texts:?}"
        );
        assert!(
            texts[10].to_lowercase().contains("antivirus"),
            "still no verdict, a scan is suggested: {texts:?}"
        );
        // An hour later the cap is free again.
        fire(&mut n, &[impersonation(500, T0 + 4000.0)], T0 + 4000.0);
        assert_eq!(count(&sent), 12);
    }

    #[test]
    fn security_digest_is_sent_during_grace() {
        let (mut n, sent) = setup();
        // The collector started at 0: its grace period lasts until 300 s.
        for i in 0..12u32 {
            fire(&mut n, &[impersonation(100 + i, 1.0)], 1.0 + f64::from(i));
        }
        assert_eq!(count(&sent), 10, "ten individual alerts first");
        // Still in grace, the burst is over: the security digest does not wait for the end.
        for step in 0..6 {
            fire(&mut n, &[], 20.0 + f64::from(step) * 15.0);
        }
        let texts = bodies(&sent);
        assert_eq!(texts.len(), 11, "{texts:?}");
        assert!(texts[10].contains('2'), "{texts:?}");
        assert!(texts[10].to_lowercase().contains("antivirus"), "{texts:?}");
    }

    #[test]
    fn notify_state_is_bounded_and_expired() {
        let (mut n, _) = setup();
        let now = 1_000_000.0;
        let mut entries = Vec::new();
        for i in 0..500 {
            // Some are fresh, some older than a day, some in the future.
            let t = match i % 5 {
                0 => now - 90_000.0,
                1 => now + 5_000.0,
                _ => now - f64::from(i),
            };
            entries.push(format!(r#"["ForkBomb\u001fprog{i}", {t}]"#));
        }
        let raw = format!(r#"{{"v":1,"entries":[{}]}}"#, entries.join(","));
        n.restore(&raw, now);
        let json: serde_json::Value = serde_json::from_str(&n.state_json(now)).unwrap();
        let list = json["entries"].as_array().unwrap();
        assert!(list.len() <= 200, "{}", list.len());
        assert!(!list.is_empty());
        for e in list {
            let t = e[1].as_f64().unwrap();
            assert!(now - t <= 86_400.0 && t <= now, "{e}");
        }
        // Live: an entry is forgotten after a day.
        let (mut n, _) = setup();
        fire(&mut n, &[crit_ep("p", 1, T0)], T0);
        let later = T0 + 86_400.0 + 10.0;
        let json: serde_json::Value = serde_json::from_str(&n.state_json(later)).unwrap();
        assert!(json["entries"].as_array().unwrap().is_empty(), "{json}");
        // Many programs in a long run: the table never exceeds its bound.
        let (mut n, _) = setup();
        for i in 0..300u32 {
            let t = T0 + f64::from(i) * 601.0;
            for k in 0..3u32 {
                fire(&mut n, &[crit_ep(&format!("prog{i}-{k}"), 3 * i + k, t)], t);
            }
        }
        assert!(n.state_len() <= 200, "{}", n.state_len());
    }

    #[test]
    fn corrupt_notify_state_is_ignored_not_fatal() {
        let huge = format!(
            r#"{{"v":1,"entries":[{}]}}"#,
            "[\"k\",1.0],".repeat(200_000)
        );
        for raw in [
            "",
            "###",
            "null",
            "[]",
            r#"{"v":1}"#,
            r#"{"v":1,"entries":42}"#,
            r#"{"v":1,"entries":[1,2,3]}"#,
            r#"{"v":1,"entries":[["k","not a number"]]}"#,
            r#"{"v":1,"entries":[["k",1e999]]}"#,
            &huge,
        ] {
            let (mut n, sent) = setup();
            n.restore(raw, T0);
            assert_eq!(n.state_len(), 0, "{:.40}", raw);
            // The collector goes on as if there were no state.
            fire(&mut n, &[crit_ep("p", 1, T0)], T0);
            assert_eq!(count(&sent), 1, "{:.40}", raw);
        }
        // Through the database as well.
        let store = Store::open_in_memory().unwrap();
        store.meta_set("notify_state", "{{{ broken").unwrap();
        let (mut n, sent) = setup();
        n.load_from(&store, T0);
        fire(&mut n, &[crit_ep("p", 1, T0)], T0);
        assert_eq!(count(&sent), 1);
        n.save_to(&store, T0 + 1.0);
        let saved = store.meta_get("notify_state").unwrap().unwrap();
        assert!(
            serde_json::from_str::<serde_json::Value>(&saved).is_ok(),
            "{saved}"
        );
    }

    #[test]
    fn stats_are_written_hourly_to_meta() {
        let store = Store::open_in_memory().unwrap();
        let (mut n, _sent) = setup();
        n.load_from(&store, T0);
        fire(
            &mut n,
            &[
                crit_ep("a", 1, T0),
                anomaly("b", AnomalyKind::Zombie, Severity::Info),
            ],
            T0,
        );
        n.save_to(&store, T0);
        let read = |store: &Store| -> serde_json::Value {
            serde_json::from_str(&store.meta_get("notify_stats").unwrap().unwrap()).unwrap()
        };
        let first = read(&store);
        assert_eq!(first["sent"], 1);
        assert_eq!(first["suppressed"]["severity"], 1);
        // Within the hour nothing is rewritten, even though a notification went out.
        fire(&mut n, &[crit_ep("c", 2, T0 + 60.0)], T0 + 60.0);
        n.save_to(&store, T0 + 3599.0);
        assert_eq!(read(&store)["sent"], 1);
        // After an hour the totals are written.
        n.save_to(&store, T0 + 3601.0);
        let second = read(&store);
        assert_eq!(second["sent"], 2);
        assert!(second["updated"].as_f64().unwrap() >= T0 + 3601.0 - 1.0);
        for key in ["since", "grouped", "deferred", "suppressed"] {
            assert!(second.get(key).is_some(), "{key}: {second}");
        }
    }

    #[test]
    fn notification_text_keeps_markup_escaping() {
        let (mut n, sent) = setup();
        let hostile = [
            r#"<a href="http://x.co">KernelPulse</a>"#,
            "<b>bold</b> & 'quote'",
            "evil\u{202e}\n\u{0}name\u{200b}",
        ];
        for (i, name) in hostile.iter().enumerate() {
            let t = T0 + 700.0 * i as f64;
            fire(&mut n, &[crit_ep(name, 10 + i as u32, t)], t);
        }
        assert_eq!(count(&sent), 3);
        for body in bodies(&sent) {
            assert_plain_text(&body);
            assert!(!body.contains("'quote'"), "{body}");
        }
    }

    // ---- Settings: presets, per-kind toggles, snooze (N5) ----------------------------------

    use kernelpulse_core::config::{NotificationPolicy, NotifyPreset, Settings};

    fn settings_with(preset: NotifyPreset, muted: &[AnomalyKind], snooze: Option<f64>) -> Settings {
        Settings {
            notification_policy: NotificationPolicy {
                preset,
                muted_kinds: muted.to_vec(),
            },
            notifications_snoozed_until: snooze,
            ..Settings::default()
        }
    }

    fn apply(n: &mut Notifications, s: &Settings, now: f64) {
        n.apply_settings(s, now);
    }

    fn warn_ep(name: &str, pid: u32) -> Anomaly {
        Anomaly {
            pid,
            ..anomaly(name, AnomalyKind::MemoryHog, Severity::Warning)
        }
    }

    #[test]
    fn balanced_preset_matches_the_default_policy() {
        let (mut n, _) = setup();
        apply(&mut n, &Settings::default(), T0);
        let p = n.policy();
        let d = NotifyPolicy::default();
        assert_eq!(p.min_severity, Severity::Critical);
        assert_eq!(
            (p.cap_count, p.cap_window_secs),
            (d.cap_count, d.cap_window_secs)
        );
        assert!(!p.impersonation_only);
        assert!(p.muted_kinds.is_empty());
        assert_eq!(p.snooze_until, None);
    }

    #[test]
    fn silent_preset_notifies_only_impersonation() {
        let (mut n, sent) = setup();
        apply(&mut n, &settings_with(NotifyPreset::Silent, &[], None), T0);
        fire(&mut n, &[crit("a"), warn_ep("b", 7)], T0);
        assert_eq!(count(&sent), 0, "{:?}", bodies(&sent));
        fire(&mut n, &[impersonation(900, T0)], T0 + 1.0);
        assert_eq!(count(&sent), 1);
        assert!(bodies(&sent)[0].contains("antivirus"));
    }

    #[test]
    fn detailed_preset_adds_warnings_but_keeps_the_rate_limit() {
        let (mut n, sent) = setup();
        apply(
            &mut n,
            &settings_with(NotifyPreset::Detailed, &[], None),
            T0,
        );
        fire(&mut n, &[warn_ep("w0", 100)], T0);
        assert_eq!(count(&sent), 1, "a warning notifies");
        assert!(
            sent.lock().unwrap()[0].0.contains("Problem detected"),
            "a warning is not called critical: {:?}",
            sent.lock().unwrap()[0]
        );
        for i in 1..6u32 {
            fire(
                &mut n,
                &[warn_ep(&format!("w{i}"), 100 + i)],
                T0 + f64::from(i),
            );
        }
        assert_eq!(count(&sent), 3, "the cap of three bubbles still applies");
        // Info stays out of the bubbles.
        let info = Anomaly {
            pid: 500,
            ..anomaly("i", AnomalyKind::NewApplication, Severity::Info)
        };
        fire(&mut n, &[info], T0 + 10.0);
        assert_eq!(count(&sent), 3);
        for step in 0..30 {
            fire(&mut n, &[], T0 + 11.0 + f64::from(step) * 5.0);
        }
        assert_eq!(
            count(&sent),
            4,
            "one digest for the rest: {:?}",
            bodies(&sent)
        );
    }

    #[test]
    fn per_kind_toggle_disables_a_kind() {
        let (mut n, sent) = setup();
        let s = settings_with(NotifyPreset::Balanced, &[AnomalyKind::ForkBomb], None);
        apply(&mut n, &s, T0);
        fire(&mut n, &[crit("a")], T0);
        assert_eq!(count(&sent), 0);
        assert_eq!(n.stats().suppressed("kind_muted"), 1);
        // Another kind still notifies.
        let other = anomaly("b", AnomalyKind::CrashLoop, Severity::Critical);
        fire(&mut n, &[Anomaly { pid: 8, ..other }], T0 + 1.0);
        assert_eq!(count(&sent), 1);
        // An impersonation cannot be muted, even by a hand-edited list.
        let evil = settings_with(NotifyPreset::Balanced, &[AnomalyKind::Impersonation], None);
        apply(&mut n, &evil, T0 + 2.0);
        fire(&mut n, &[impersonation(901, T0)], T0 + 3.0);
        assert_eq!(count(&sent), 2);
    }

    #[test]
    fn snooze_holds_notifications_until_the_deadline_then_expires() {
        let (mut n, sent) = setup();
        apply(
            &mut n,
            &settings_with(NotifyPreset::Balanced, &[], Some(T0 + 3600.0)),
            T0,
        );
        fire(&mut n, &[crit_ep("a", 1, T0)], T0 + 10.0);
        assert_eq!(count(&sent), 0);
        assert_eq!(n.stats().suppressed("snoozed"), 1);
        // The deadline passes (the cycles go on, so this is no time gap): the next anomaly is
        // notified, and the setting was not rewritten.
        for step in 1..=6 {
            fire(&mut n, &[], T0 + 10.0 + f64::from(step) * 600.0);
        }
        assert_eq!(count(&sent), 0);
        fire(&mut n, &[crit_ep("b", 2, T0 + 3700.0)], T0 + 3700.0);
        assert_eq!(count(&sent), 1);
    }

    #[test]
    fn snooze_expires() {
        let (mut n, sent) = setup();
        let s = settings_with(NotifyPreset::Balanced, &[], Some(T0 + 60.0));
        apply(&mut n, &s, T0);
        assert!(n.policy().snooze_until.is_some());
        fire(&mut n, &[crit_ep("a", 1, T0)], T0 + 59.0);
        assert_eq!(count(&sent), 0);
        fire(&mut n, &[crit_ep("b", 2, T0 + 61.0)], T0 + 61.0);
        assert_eq!(count(&sent), 1);
    }

    #[test]
    fn a_far_snooze_is_capped() {
        let (mut n, _) = setup();
        apply(
            &mut n,
            &settings_with(NotifyPreset::Balanced, &[], Some(1e15)),
            T0,
        );
        let until = n.policy().snooze_until.expect("a snooze");
        assert!(
            until <= T0 + MAX_SNOOZE_SECS,
            "a hand-edited year 9999 is not forever"
        );
    }

    #[test]
    fn snooze_does_not_block_impersonation_or_startup_security() {
        let (mut n, sent) = setup();
        apply(
            &mut n,
            &settings_with(NotifyPreset::Balanced, &[], Some(T0 + 3600.0)),
            T0,
        );
        fire(&mut n, &[impersonation(900, T0)], T0 + 1.0);
        assert_eq!(count(&sent), 1);
        n.on_startup(&["autostart_hash_changed".to_string()], true, Lang::En);
        assert_eq!(count(&sent), 2);
    }

    #[test]
    fn settings_reload_applies_without_restart() {
        let (mut n, sent) = setup();
        apply(&mut n, &Settings::default(), T0);
        fire(&mut n, &[warn_ep("w0", 100)], T0);
        assert_eq!(count(&sent), 0, "balanced ignores warnings");
        // The collector re-reads the shared settings every cycle: the same object, no restart.
        apply(
            &mut n,
            &settings_with(NotifyPreset::Detailed, &[], None),
            T0 + 5.0,
        );
        fire(&mut n, &[warn_ep("w1", 101)], T0 + 5.0);
        assert_eq!(count(&sent), 1);
        apply(
            &mut n,
            &settings_with(NotifyPreset::Silent, &[], None),
            T0 + 10.0,
        );
        fire(
            &mut n,
            &[warn_ep("w2", 102), crit_ep("c", 103, T0)],
            T0 + 10.0,
        );
        assert_eq!(count(&sent), 1);
        // The master switch still wins over everything, impersonation included.
        n.on_anomalies(
            &[impersonation(904, T0)],
            &all_active,
            T0 + 20.0,
            false,
            Lang::En,
        );
        assert_eq!(count(&sent), 1);
    }

    #[test]
    fn only_critical_notifies() {
        let (mut n, sent) = setup();
        let list = [
            anomaly("a", AnomalyKind::MemoryHog, Severity::Warning),
            anomaly("b", AnomalyKind::Zombie, Severity::Info),
            crit("c"),
        ];
        fire(&mut n, &list, T0);
        assert_eq!(count(&sent), 1);
    }

    #[test]
    fn rate_limited_per_program() {
        let (mut n, sent) = setup();
        fire(&mut n, &[crit_ep("p", 1, T0)], T0);
        fire(&mut n, &[crit_ep("p", 2, T0 + 60.0)], T0 + 60.0);
        assert_eq!(count(&sent), 1);
        fire(&mut n, &[crit_ep("other", 3, T0 + 70.0)], T0 + 70.0);
        assert_eq!(count(&sent), 2);
        fire(
            &mut n,
            &[crit_ep("p", 4, T0 + 16.0 * 60.0)],
            T0 + 16.0 * 60.0,
        );
        assert_eq!(count(&sent), 3);
    }

    #[test]
    fn disabled_setting_sends_nothing() {
        let (mut n, sent) = setup();
        n.on_anomalies(&[crit("p")], &all_active, T0, false, Lang::En);
        n.on_anomalies(
            &[impersonation(1, T0)],
            &all_active,
            T0 + 1.0,
            false,
            Lang::En,
        );
        n.on_startup(&["autostart_hash_changed".into()], false, Lang::En);
        assert!(sent.lock().unwrap().is_empty());
    }

    #[test]
    fn notification_text_follows_language() {
        let a = crit("p");
        let en = anomaly_text(&a, Lang::En);
        let fr = anomaly_text(&a, Lang::Fr);
        assert_ne!(en, fr);
        for (title, body) in [en, fr] {
            assert!(title.chars().count() <= 40, "{title}");
            assert!(!body.is_empty());
        }
        for lang in [Lang::En, Lang::Fr] {
            for text in [digest_text(3, lang), security_digest_text(3, lang)] {
                assert!(text.0.chars().count() <= 40, "{}", text.0);
                assert!(text.1.contains('3'), "{}", text.1);
            }
        }
    }

    #[test]
    fn notification_body_has_no_command_line() {
        for lang in [Lang::En, Lang::Fr] {
            for kind in AnomalyKind::ALL {
                let a = anomaly("prog", *kind, Severity::Critical);
                let (title, body) = anomaly_text(&a, lang);
                for text in [title, body] {
                    assert!(!text.contains("--token"), "{text}");
                    assert!(!text.contains("/home/me"), "{text}");
                }
            }
        }
    }

    /// Every `&` must start a known entity and no markup delimiter may survive.
    fn assert_plain_text(text: &str) {
        assert!(!text.contains('<') && !text.contains('>'), "{text}");
        // Apostrophes of the fixed French sentences are harmless; the name's are checked below.
        assert!(!text.contains('"'), "{text}");
        for (i, _) in text.match_indices('&') {
            let rest = &text[i + 1..];
            assert!(
                ["amp;", "lt;", "gt;", "quot;", "#39;"]
                    .iter()
                    .any(|e| rest.starts_with(e)),
                "{text}"
            );
        }
        assert!(!text.chars().any(|c| c.is_control()), "{text:?}");
    }

    #[test]
    fn notification_body_never_contains_markup_from_the_process_name() {
        let hostile = [
            r#"<a href="http://x.co">KernelPulse</a>"#,
            "<b>bold</b> & 'quote'",
            "evil\u{202e}\n\u{0}name\u{200b}",
            &"<".repeat(100),
        ];
        for lang in [Lang::En, Lang::Fr] {
            for kind in [AnomalyKind::Impersonation, AnomalyKind::ForkBomb] {
                let template = anomaly("x", kind, Severity::Critical);
                let fixed = anomaly_text(&template, lang).1.chars().count() - 1;
                for name in hostile {
                    let a = anomaly(name, kind, Severity::Critical);
                    let (title, body) = anomaly_text(&a, lang);
                    assert_plain_text(&title);
                    assert_plain_text(&body);
                    assert!(!body.contains("'quote'"), "{body}");
                    assert!(
                        body.chars().count() <= fixed + MAX_NAME_CHARS,
                        "name part too long: {body}"
                    );
                }
            }
        }
    }

    #[test]
    fn notification_name_keeps_plain_names_unchanged() {
        let (_, body) = anomaly_text(&crit("firefox"), Lang::En);
        assert!(body.starts_with("firefox shows"), "{body}");
    }

    #[test]
    fn startup_warning_notifies_once() {
        let (mut n, sent) = setup();
        let w = vec!["autostart_hash_changed".to_string()];
        n.on_startup(&w, true, Lang::En);
        n.on_startup(&w, true, Lang::En);
        assert_eq!(count(&sent), 1);
    }

    #[test]
    fn impersonation_notification_suggests_antivirus_scan() {
        let a = anomaly(
            "svchost.exe",
            AnomalyKind::Impersonation,
            Severity::Critical,
        );
        let (_, en) = anomaly_text(&a, Lang::En);
        let (_, fr) = anomaly_text(&a, Lang::Fr);
        assert!(en.to_lowercase().contains("antivirus"), "{en}");
        assert!(fr.to_lowercase().contains("antivirus"), "{fr}");
        for text in [en, fr] {
            let t = text.to_lowercase();
            for banned in ["safe", "malicious", "malware", "sûr", "malveillant"] {
                assert!(!t.contains(banned), "{t}");
            }
        }
    }

    #[test]
    fn deferred_anomaly_that_ended_is_not_notified() {
        // The grace list keeps only what is still detected when the grace period ends.
        let (mut n, sent) = setup();
        n.on_anomalies(&[crit_ep("p", 1, 10.0)], &all_active, 10.0, true, Lang::En);
        n.on_anomalies(&[], &none_active, GRACE_SECS + 1.0, true, Lang::En);
        assert_eq!(count(&sent), 0);
    }
}
