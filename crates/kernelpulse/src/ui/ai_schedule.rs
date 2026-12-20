//! Putting an analysis off ("Send later"): the part of the AI page that schedules it, and what
//! sends it afterwards.
//!
//! The user chooses when (as soon as the conditions hold, when the PC is idle, at a time) and
//! whether it needs AC power. What is kept is the dossier the page showed, as it was: that exact
//! text, and no other, is sent, so the click on "Schedule" is the consent for it, and so are the
//! provider and the model the page showed: if they differ when the time comes, the interface asks
//! before sending to another provider. The
//! analysis lives in `scheduled_analyses.json` and is sent by the interface itself, only while
//! it is open and what was chosen holds; the collector never sees it. An analysis that was left
//! over from an earlier launch (its time came while the interface was closed) is never sent
//! silently: the interface asks first. The file is cleaned when the analysis is sent, cancelled
//! or discarded.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, RichText};
use jiff::tz::TimeZone;
use serde_json::{Value, json};

use super::ai_view::{AiUi, provider_name};
use super::{App, Tab, icons, jobs_view, local_time, theme};
use crate::tr;
use kernelpulse_ai::factory;
use kernelpulse_ai::subject::{AiSubject, AlertRef};
use kernelpulse_core::config::{ProviderKind, Settings};
use kernelpulse_core::diag::activity::IDLE_THRESHOLD_SECS;
use kernelpulse_core::jobs::{Conditions, Trigger, WaitReason};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::now_ts;
use kernelpulse_core::platform::idle::idle_seconds;
use kernelpulse_core::platform::power;

/// Name of the file, in the data folder of the interface.
const FILE_NAME: &str = "scheduled_analyses.json";
/// How often the conditions are looked at while something is scheduled.
const TICK: Duration = Duration::from_secs(5);
/// Where the file of an interface whose history is `db_path` lives: beside it, in the same data
/// folder as the other files of the interface (and so wherever a test puts them).
pub fn file_beside(db_path: &Path) -> PathBuf {
    db_path.with_file_name(FILE_NAME)
}

/// Format of the file, for a later change of it.
const FILE_VERSION: u64 = 1;

/// What the conditions of a scheduled analysis are read from: the clock and the machine. The
/// real one in production, a fake in tests (they never read the machine).
pub trait ScheduleEnv: Send + Sync {
    /// The time now (Unix seconds).
    fn now(&self) -> f64;
    /// Seconds since the last keyboard or mouse input, when it is known.
    fn idle_secs(&self) -> Option<f64>;
    /// Whether the PC is plugged in, when it is known.
    fn on_ac(&self) -> Option<bool>;
    /// The zone "at 03:00" is read in.
    fn zone(&self) -> TimeZone;
}

/// The real clock and machine.
pub struct SystemEnv;

impl ScheduleEnv for SystemEnv {
    fn now(&self) -> f64 {
        now_ts()
    }

    fn idle_secs(&self) -> Option<f64> {
        idle_seconds()
    }

    /// Unknown when the platform cannot tell: the condition then holds nothing back, and the
    /// form says so.
    fn on_ac(&self) -> Option<bool> {
        on_ac_from(power::on_battery())
    }

    fn zone(&self) -> TimeZone {
        TimeZone::system()
    }
}

/// Plugged in, from whether the PC runs on its battery; unknown stays unknown.
pub fn on_ac_from(on_battery: Option<bool>) -> Option<bool> {
    on_battery.map(|battery| !battery)
}

/// An analysis put off: what it is about, the dossier the user saw, and when it may leave.
#[derive(Debug, Clone, PartialEq)]
pub struct ScheduledAnalysis {
    pub id: u64,
    pub subject: AiSubject,
    /// Name the page shows on its send button.
    pub name: String,
    /// How the page calls the subject, such as `firefox (PID 801)`.
    pub who: String,
    /// The dossier, as it was shown. Sent as it is.
    pub dossier: String,
    pub trigger: Trigger,
    pub conditions: Conditions,
    /// When it was scheduled (Unix seconds).
    pub created: f64,
    /// The provider the page showed when the user chose "Send later".
    pub provider: ProviderKind,
    /// The model the page showed, when the provider has one the program sets.
    pub model: Option<String>,
}

/// The provider and model a request about `subject` uses with `settings`.
fn plan_of(settings: &Settings, subject: &AiSubject) -> (ProviderKind, Option<String>) {
    let plan = factory::call_plan(settings, subject.kind());
    (settings.ai_provider, plan.model)
}

/// Whether sending `item` with `settings` would use another provider or model than the user saw.
fn plan_changed(item: &ScheduledAnalysis, settings: &Settings) -> bool {
    plan_of(settings, &item.subject) != (item.provider, item.model.clone())
}

/// The provider (and model) `settings` would use for `subject`, as one phrase.
fn plan_text(settings: &Settings, subject: &AiSubject) -> String {
    let (provider, model) = plan_of(settings, subject);
    match model {
        Some(model) => format!("{} ({model})", provider_name(provider)),
        None => provider_name(provider).to_string(),
    }
}

/// Whether a scheduled analysis may leave now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Go,
    Wait(WaitReason),
}

/// What holds back `item` at `now`: its time, then the idle state, then the power. An unknown
/// idle state counts as not idle (nothing leaves on a guess); an unknown power state holds
/// nothing back (it would hold a desktop PC back for ever), and the form says so.
pub fn gate(item: &ScheduledAnalysis, now: f64, idle: Option<f64>, on_ac: Option<bool>) -> Gate {
    if let Trigger::At(at) = item.trigger
        && now < at
    {
        return Gate::Wait(WaitReason::NotYet);
    }
    let needs_idle = item.trigger == Trigger::WhenIdle || item.conditions.only_if_idle;
    if needs_idle && !idle.is_some_and(|secs| secs >= IDLE_THRESHOLD_SECS) {
        return Gate::Wait(WaitReason::NotIdle);
    }
    if item.conditions.only_on_ac && on_ac == Some(false) {
        return Gate::Wait(WaitReason::OnBattery);
    }
    Gate::Go
}

/// The next time the clock shows `text` (`3:00` or `03:00`, 24 hours) in `zone`, after `now`.
/// `None` when `text` is not a time of day.
pub fn next_occurrence(now: f64, text: &str, zone: &TimeZone) -> Option<f64> {
    let (hours, minutes) = text.trim().split_once(':')?;
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    if !digits(hours) || !digits(minutes) || hours.len() > 2 || minutes.len() != 2 {
        return None;
    }
    let (hours, minutes): (i8, i8) = (hours.parse().ok()?, minutes.parse().ok()?);
    if hours > 23 || minutes > 59 {
        return None;
    }
    let today = jiff::Timestamp::from_second(now.floor() as i64)
        .ok()?
        .to_zoned_datetime(zone.clone())
        .date();
    let at = |date: jiff::civil::Date| {
        let zoned = date
            .at(hours, minutes, 0, 0)
            .to_zoned_datetime(zone.clone());
        zoned.ok().map(|z| z.timestamp().as_second() as f64)
    };
    match at(today) {
        Some(ts) if ts > now => Some(ts),
        _ => at(today.tomorrow().ok()?),
    }
}

// ---------------------------------------------------------------------------------------------
// The file

fn subject_to_json(subject: &AiSubject) -> Value {
    match subject {
        AiSubject::Process(pid) => json!({ "kind": "process", "pid": pid }),
        AiSubject::Program(name) => json!({ "kind": "program", "name": name }),
        AiSubject::Alert(a) => json!({
            "kind": "alert", "ts": a.ts, "pid": a.pid, "name": a.name, "alert_kind": a.kind
        }),
        AiSubject::Machine { from, to } => json!({ "kind": "machine", "from": from, "to": to }),
    }
}

fn subject_from_json(value: &Value) -> Option<AiSubject> {
    let text = |key: &str| value.get(key)?.as_str().map(str::to_string);
    let number = |key: &str| value.get(key)?.as_f64();
    let pid = |key: &str| u32::try_from(value.get(key)?.as_u64()?).ok();
    match value.get("kind")?.as_str()? {
        "process" => Some(AiSubject::Process(pid("pid")?)),
        "program" => Some(AiSubject::Program(text("name")?)),
        "alert" => Some(AiSubject::Alert(AlertRef {
            ts: number("ts")?,
            pid: pid("pid")?,
            name: text("name")?,
            kind: text("alert_kind")?,
        })),
        "machine" => Some(AiSubject::Machine {
            from: number("from")?,
            to: number("to")?,
        }),
        _ => None,
    }
}

fn item_to_json(item: &ScheduledAnalysis) -> Value {
    json!({
        "id": item.id,
        "subject": subject_to_json(&item.subject),
        "name": item.name,
        "who": item.who,
        "dossier": item.dossier,
        "trigger": item.trigger,
        "conditions": item.conditions,
        "created": item.created,
        "provider": item.provider,
        "model": item.model,
    })
}

fn item_from_json(value: &Value) -> Option<ScheduledAnalysis> {
    Some(ScheduledAnalysis {
        id: value.get("id")?.as_u64()?,
        subject: subject_from_json(value.get("subject")?)?,
        name: value.get("name")?.as_str()?.to_string(),
        who: value.get("who")?.as_str()?.to_string(),
        dossier: value.get("dossier")?.as_str()?.to_string(),
        trigger: serde_json::from_value(value.get("trigger")?.clone()).ok()?,
        conditions: serde_json::from_value(value.get("conditions")?.clone()).ok()?,
        created: value.get("created")?.as_f64()?,
        provider: serde_json::from_value(value.get("provider")?.clone()).ok()?,
        model: value.get("model")?.as_str().map(str::to_string),
    })
}

/// What the file at `path` holds. A file that is missing or cannot be read holds nothing, and an
/// entry that makes no sense is left out without taking the others with it.
pub fn read_file(path: &Path) -> Vec<ScheduledAnalysis> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(root) = serde_json::from_str::<Value>(&text) else {
        log::warn!(
            "{} cannot be read: no analysis is scheduled",
            path.display()
        );
        return Vec::new();
    };
    root.get("analyses")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(item_from_json).collect())
        .unwrap_or_default()
}

/// Writes `items` to `path`: a temporary file next to it, then a rename, so that the file is
/// always the old one or the new one.
pub fn write_file(path: &Path, items: &[ScheduledAnalysis]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = path.with_file_name(tmp_name);
    let root = json!({
        "version": FILE_VERSION,
        "analyses": items.iter().map(item_to_json).collect::<Vec<_>>(),
    });
    let write = || -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(serde_json::to_string_pretty(&root)?.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&tmp, path)
    };
    write().inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

// ---------------------------------------------------------------------------------------------
// The state

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum When {
    Now,
    Idle,
    At,
}

/// The form of "Send later".
struct Form {
    open: bool,
    when: When,
    time: String,
    only_on_ac: bool,
    /// The time typed is not a time of day.
    bad_time: bool,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            open: false,
            when: When::Idle,
            time: String::new(),
            only_on_ac: false,
            bad_time: false,
        }
    }
}

/// What the user did on the page this frame.
enum Event {
    Schedule(Trigger, Conditions),
    Cancel(u64),
    Abandon,
}

/// The analyses put off, and what is known about them.
pub struct Schedule {
    /// Where they are kept; none keeps them in memory only (tests that do not look at the file).
    path: Option<PathBuf>,
    env: Arc<dyn ScheduleEnv>,
    items: Vec<ScheduledAnalysis>,
    /// The file was read.
    loaded: bool,
    /// Waiting for a click: left over from an earlier launch, or about to go to another
    /// provider than the user saw.
    missed: Vec<u64>,
    /// The ones of `missed` whose provider or model changed since they were scheduled.
    changed: Vec<u64>,
    /// The provider can be asked (as of the last look).
    ready: bool,
    /// The one whose request is in flight.
    sending: Option<ScheduledAnalysis>,
    form: Form,
    /// Why the last analysis could not be saved.
    problem: Option<String>,
}

impl Default for Schedule {
    /// In memory only: the application points it at its data folder with
    /// [`AiUi::keep_schedule_beside`].
    fn default() -> Self {
        Self::new(None, Arc::new(SystemEnv))
    }
}

impl Schedule {
    fn new(path: Option<PathBuf>, env: Arc<dyn ScheduleEnv>) -> Self {
        Self {
            path,
            env,
            items: Vec::new(),
            loaded: false,
            missed: Vec::new(),
            changed: Vec::new(),
            ready: false,
            sending: None,
            form: Form::default(),
            problem: None,
        }
    }

    /// Keeps the analyses in memory only, away from the data folder (tests of the whole
    /// application).
    pub(super) fn isolated() -> Self {
        Self::new(None, Arc::new(SystemEnv))
    }

    /// Reads the file, once. What it holds was scheduled in an earlier launch: what is already
    /// due, or was to leave "now", is not sent without asking.
    fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let Some(path) = &self.path else { return };
        self.items = read_file(path);
        let now = self.env.now();
        self.missed = self
            .items
            .iter()
            .filter(|i| match i.trigger {
                // The machine being idle at launch is no consent: it asks like the others.
                Trigger::Now | Trigger::WhenIdle => true,
                Trigger::At(at) => at <= now,
            })
            .map(|i| i.id)
            .collect();
    }

    /// Writes the file, or removes it when nothing is scheduled any more.
    fn save(&mut self) -> std::io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if self.items.is_empty() {
            return match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        write_file(path, &self.items)
    }

    fn save_logged(&mut self) {
        if let Err(e) = self.save() {
            log::warn!("scheduled analyses cannot be saved: {e}");
        }
    }

    fn remove(&mut self, id: u64) -> Option<ScheduledAnalysis> {
        let at = self.items.iter().position(|i| i.id == id)?;
        self.missed.retain(|m| *m != id);
        self.changed.retain(|m| *m != id);
        let item = self.items.remove(at);
        self.save_logged();
        Some(item)
    }

    fn next_id(&self) -> u64 {
        self.items.iter().map(|i| i.id).max().map_or(1, |m| m + 1)
    }

    /// The first analysis whose conditions hold and that nobody has to confirm.
    fn next_due(&self) -> Option<&ScheduledAnalysis> {
        let (now, idle, ac) = (self.env.now(), self.env.idle_secs(), self.env.on_ac());
        self.items
            .iter()
            .find(|i| !self.missed.contains(&i.id) && gate(i, now, idle, ac) == Gate::Go)
    }
}

impl AiUi {
    /// Keeps the scheduled analyses in the file `path` and reads the clock and the machine from
    /// `env` (tests; the data folder and the real machine otherwise).
    pub fn set_schedule(&mut self, path: PathBuf, env: Arc<dyn ScheduleEnv>) {
        self.schedule = Schedule::new(Some(path), env);
    }

    /// Keeps the scheduled analyses in the data folder of the history `db_path`.
    pub(super) fn keep_schedule_beside(&mut self, db_path: &Path) {
        self.schedule = Schedule::new(Some(file_beside(db_path)), Arc::new(SystemEnv));
    }

    /// The analyses waiting to be sent.
    pub fn scheduled(&self) -> &[ScheduledAnalysis] {
        &self.schedule.items
    }

    /// The analyses left over from an earlier launch, which wait for the user to confirm.
    pub fn missed_scheduled(&self) -> Vec<u64> {
        self.schedule.missed.clone()
    }

    /// Schedules the dossier the page shows, as it is. False when there is none to schedule (not
    /// ready yet, or something was sent already: the dossier is then part of a conversation), or
    /// when it could not be saved.
    pub fn schedule_current(
        &mut self,
        trigger: Trigger,
        conditions: Conditions,
        settings: &Settings,
    ) -> bool {
        self.schedule.load();
        let Some((subject, name, who, dossier)) = self.frozen_dossier() else {
            return false;
        };
        let (provider, model) = plan_of(settings, &subject);
        let item = ScheduledAnalysis {
            id: self.schedule.next_id(),
            subject,
            name,
            who,
            dossier,
            trigger,
            conditions,
            created: self.schedule.env.now(),
            provider,
            model,
        };
        self.schedule.items.push(item);
        match self.schedule.save() {
            Ok(()) => {
                self.schedule.problem = None;
                true
            }
            Err(e) => {
                self.schedule.items.pop();
                self.schedule.problem = Some(e.to_string());
                false
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Sending

/// Whether the AI page can take `subject`: nothing is in flight, no conversation would be lost,
/// and the user is not looking at another dossier on that very page.
pub fn page_is_free(
    in_flight: bool,
    conversation: bool,
    looking_at_the_page: bool,
    same_subject: bool,
) -> bool {
    !in_flight && !conversation && (!looking_at_the_page || same_subject)
}

impl AiUi {
    fn page_can_take(&self, item: &ScheduledAnalysis, on_ai_tab: bool) -> bool {
        let looking = on_ai_tab && self.target.is_some();
        page_is_free(
            self.is_sending(),
            self.has_conversation(),
            looking,
            self.target.as_ref() == Some(&item.subject),
        )
    }
}

/// Looks at what is scheduled, once per frame: sends what is due, and asks about what was left
/// over from an earlier launch. Does nothing at all when nothing is scheduled.
pub(super) fn tick(app: &mut App, ctx: &egui::Context) {
    let on_ai_tab = app.tab == Tab::Ai;
    let lang = app.current_lang();
    let ai = &mut app.ai;
    ai.schedule.load();
    if ai.schedule.items.is_empty() && ai.schedule.sending.is_none() {
        return;
    }
    let settings: Settings = app
        .settings
        .read()
        .map(|s| s.clone())
        .unwrap_or_else(|_| Settings::default());
    let provider = Some(settings.ai_provider);
    let ai = &mut app.ai;
    ctx.request_repaint_after(TICK);
    if ai.schedule.sending.is_some() {
        ai.poll();
        if !ai.is_running() {
            ai.schedule.sending = None;
        }
    }
    ai.ensure_status(ctx);
    let ready = provider
        .and_then(|kind| ai.status.as_ref().map(|s| s.ready(kind)))
        .unwrap_or(false);
    ai.schedule.ready = ready;

    // What waits for a click, or is due, is not sent to another provider than the user saw.
    let schedule = &mut ai.schedule;
    let to_ask: Vec<u64> = schedule
        .items
        .iter()
        .filter(|i| {
            let due = schedule.missed.contains(&i.id)
                || gate(
                    i,
                    schedule.env.now(),
                    schedule.env.idle_secs(),
                    schedule.env.on_ac(),
                ) == Gate::Go;
            due && plan_changed(i, &settings)
        })
        .map(|i| i.id)
        .collect();
    for id in to_ask {
        if !schedule.changed.contains(&id) {
            schedule.changed.push(id);
        }
        if !schedule.missed.contains(&id) {
            schedule.missed.push(id);
        }
    }
    if let Some(due) = ai.schedule.next_due().cloned()
        && ready
        && ai.page_can_take(&due, on_ai_tab)
    {
        send(app, ctx, due.id, lang);
        return;
    }
    if let Some(id) = app.ai.schedule.missed.first().copied() {
        missed_window(app, ctx, id, ready, on_ai_tab, lang, &settings);
    }
}

/// Takes the analysis `id` out of the file and sends it, with the dossier it kept.
fn send(app: &mut App, ctx: &egui::Context, id: u64, lang: Lang) {
    let Some(item) = app.ai.schedule.remove(id) else {
        return;
    };
    let settings: Settings = app
        .settings
        .read()
        .map(|s| s.clone())
        .unwrap_or_else(|_| Settings::default());
    app.ai.send_frozen(&item, ctx, &settings, lang);
    app.ai.schedule.sending = Some(item);
}

/// "Send it now?" for an analysis whose time came while the interface was closed.
fn missed_window(
    app: &mut App,
    ctx: &egui::Context,
    id: u64,
    ready: bool,
    on_ai_tab: bool,
    lang: Lang,
    settings: &Settings,
) {
    let Some(item) = app.ai.schedule.items.iter().find(|i| i.id == id).cloned() else {
        app.ai.schedule.missed.retain(|m| *m != id);
        app.ai.schedule.changed.retain(|m| *m != id);
        return;
    };
    let changed = app.ai.schedule.changed.contains(&id);
    let zone = app.ai.schedule.env.zone();
    let when = match item.trigger {
        Trigger::At(at) => local_time::format_in(at, &zone, "%Y-%m-%d %H:%M"),
        _ => local_time::format_in(item.created, &zone, "%Y-%m-%d %H:%M"),
    };
    let can_take = app.ai.page_can_take(&item, on_ai_tab);
    let (mut send_now, mut discard) = (false, false);
    let title = if changed {
        tr!("jobs.later.changed_title")
    } else {
        tr!("jobs.later.missed_title")
    };
    egui::Window::new(title)
        .id(egui::Id::unique("scheduled_analysis_missed"))
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            let body = if changed {
                tr!(
                    "jobs.later.changed_body",
                    provider = plan_text(settings, &item.subject)
                )
            } else {
                tr!("jobs.later.missed_body", who = &item.who, when = &when)
            };
            ui.add(egui::Label::new(body).wrap());
            ui.horizontal(|ui| {
                let button = egui::Button::new(if changed {
                    tr!("jobs.later.changed_send")
                } else {
                    tr!("jobs.later.send_now")
                });
                let why = if ready {
                    tr!("jobs.later.status_busy")
                } else {
                    tr!("jobs.later.status_provider")
                };
                send_now = ui
                    .add_enabled(ready && can_take, button)
                    .on_disabled_hover_text(why)
                    .clicked();
                discard = ui
                    .button(if changed {
                        tr!("jobs.later.changed_cancel")
                    } else {
                        tr!("jobs.later.discard")
                    })
                    .clicked();
            });
        });
    if send_now {
        app.ai.schedule.missed.retain(|m| *m != id);
        app.ai.schedule.changed.retain(|m| *m != id);
        send(app, ctx, id, lang);
    } else if discard {
        app.ai.schedule.remove(id);
    }
}

// ---------------------------------------------------------------------------------------------
// The page

fn trigger_text(trigger: Trigger, zone: &TimeZone) -> String {
    match trigger {
        Trigger::Now => tr!("jobs.later.row_now").to_string(),
        Trigger::WhenIdle => tr!("jobs.later.row_idle").to_string(),
        Trigger::At(at) => tr!(
            "jobs.later.row_at",
            time = local_time::format_in(at, zone, "%Y-%m-%d %H:%M")
        ),
    }
}

/// A button whose accessible name says which analysis it acts on.
fn row_button(ui: &mut egui::Ui, label: &str, who: &str) -> bool {
    let response = ui.button(label);
    let name = format!("{label}: {who}");
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label(name);
    });
    response.clicked()
}

/// Draws the scheduling controls of the AI page: "Send later", and the analyses put off.
pub(super) fn show(ui: &mut egui::Ui, ai: &mut AiUi, settings: &Settings) {
    ai.schedule.load();
    let env = ai.schedule.env.clone();
    let zone = env.zone();
    let can_schedule = ai.frozen_dossier().is_some();
    let mut event = None;

    let label = format!("{} {}", icons::TIMER, tr!("jobs.later.button"));
    let button = ui
        .add_enabled(can_schedule, egui::Button::new(label))
        .on_hover_text(tr!("jobs.later.button_hint"));
    if button.clicked() {
        ai.schedule.form.open = !ai.schedule.form.open;
    }
    if ai.schedule.form.open && can_schedule {
        let t = theme::current(ui.ctx());
        let power_known = env.on_ac().is_some();
        let schedule = &mut ai.schedule;
        ui.group(|ui| {
            ui.add(egui::Label::new(RichText::new(tr!("jobs.later.note")).weak()).wrap());
            let form = &mut schedule.form;
            ui.radio_value(&mut form.when, When::Now, tr!("jobs.later.trigger_now"));
            ui.radio_value(&mut form.when, When::Idle, tr!("jobs.later.trigger_idle"));
            ui.radio_value(&mut form.when, When::At, tr!("jobs.later.trigger_at"));
            if form.when == When::At {
                ui.horizontal(|ui| {
                    let label = ui.label(tr!("jobs.later.time_label"));
                    ui.add(
                        egui::TextEdit::singleline(&mut form.time)
                            .hint_text(tr!("jobs.later.time_hint"))
                            .desired_width(80.0),
                    )
                    .labelled_by(label.id);
                });
            }
            ui.checkbox(&mut form.only_on_ac, tr!("jobs.later.ac_only"));
            if form.only_on_ac && !power_known {
                ui.add(
                    egui::Label::new(RichText::new(tr!("jobs.later.power_unknown")).weak()).wrap(),
                );
            }
            if form.bad_time {
                ui.label(
                    RichText::new(format!(
                        "{} {}",
                        theme::Level::Warn.icon(),
                        tr!("jobs.later.bad_time")
                    ))
                    .color(t.warn),
                );
            }
            if let Some(problem) = &schedule.problem {
                ui.label(
                    RichText::new(format!(
                        "{} {}",
                        theme::Level::Warn.icon(),
                        tr!("jobs.later.save_failed", detail = problem)
                    ))
                    .color(t.warn),
                );
            }
            ui.horizontal(|ui| {
                if ui.button(tr!("jobs.later.confirm")).clicked() {
                    let trigger = match schedule.form.when {
                        When::Now => Some(Trigger::Now),
                        When::Idle => Some(Trigger::WhenIdle),
                        When::At => {
                            next_occurrence(env.now(), &schedule.form.time, &zone).map(Trigger::At)
                        }
                    };
                    schedule.form.bad_time = trigger.is_none();
                    if let Some(trigger) = trigger {
                        let conditions = Conditions {
                            only_on_ac: schedule.form.only_on_ac,
                            only_if_idle: false,
                        };
                        event = Some(Event::Schedule(trigger, conditions));
                    }
                }
                if ui.button(tr!("jobs.later.close")).clicked() {
                    schedule.form.open = false;
                }
            });
        });
    }

    list(ui, ai, &zone, &mut event);

    match event {
        Some(Event::Schedule(trigger, conditions)) => {
            if ai.schedule_current(trigger, conditions, settings) {
                ai.schedule.form.open = false;
            }
        }
        Some(Event::Cancel(id)) => {
            ai.schedule.remove(id);
        }
        Some(Event::Abandon) => {
            // The provider is told to stop, and its answer is dropped.
            ai.reset_for_target();
            ai.schedule.sending = None;
        }
        None => {}
    }
}

/// The analyses put off, with what each waits for, and the one being sent.
fn list(ui: &mut egui::Ui, ai: &AiUi, zone: &TimeZone, event: &mut Option<Event>) {
    let schedule = &ai.schedule;
    if schedule.items.is_empty() && schedule.sending.is_none() {
        return;
    }
    ui.add_space(4.0);
    ui.label(theme::semibold(tr!("jobs.later.list_title")));
    let (now, idle, ac) = (
        schedule.env.now(),
        schedule.env.idle_secs(),
        schedule.env.on_ac(),
    );
    if let Some(item) = &schedule.sending {
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "{} {}: {}",
                icons::CIRCLE_NOTCH,
                tr!("jobs.later.sending"),
                item.who
            ));
            // A request that left cannot be paused, only given up.
            if row_button(ui, tr!("jobs.later.abandon"), &item.who) {
                *event = Some(Event::Abandon);
            }
        });
    }
    for item in &schedule.items {
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "{} {}: {}",
                icons::CLOCK_COUNTER_CLOCKWISE,
                item.who,
                trigger_text(item.trigger, zone)
            ));
            let status = match gate(item, now, idle, ac) {
                Gate::Wait(reason) => Some(jobs_view::wait_text(reason, item.trigger, zone)),
                Gate::Go if schedule.missed.contains(&item.id) => None,
                Gate::Go if !ai.page_can_take(item, true) => {
                    Some(tr!("jobs.later.status_busy").to_string())
                }
                Gate::Go if !schedule.ready => Some(tr!("jobs.later.status_provider").to_string()),
                Gate::Go => None,
            };
            if let Some(status) = status {
                ui.label(RichText::new(status).weak());
            }
            if row_button(ui, tr!("jobs.later.cancel"), &item.who) {
                *event = Some(Event::Cancel(item.id));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_is_taken_only_when_nothing_would_be_lost() {
        // Free, and nobody looks at it.
        assert!(page_is_free(false, false, false, false));
        // Somebody looks at another dossier on the page: it is not replaced under their eyes.
        assert!(!page_is_free(false, false, true, false));
        assert!(page_is_free(false, false, true, true));
        // A request in flight, or a conversation: never.
        assert!(!page_is_free(true, false, false, true));
        assert!(!page_is_free(false, true, false, true));
    }
}
