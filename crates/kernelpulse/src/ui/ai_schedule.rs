//! Putting an analysis off ("Send later"): the part of the AI page that schedules it, and what
//! sends it afterwards.
//!
//! The user chooses when (as soon as the conditions hold, when the PC is idle, at a time) and
//! whether it needs AC power. What is kept is the dossier the page showed, as it was: that exact
//! text, and no other, is sent, so the click on "Schedule" is the consent for it, and so are the
//! provider, the model, the effort and the language the page showed: if they differ when the
//! time comes, the interface asks before sending.
//!
//! The analysis lives in `scheduled_analyses.json` and is sent by the interface itself, only
//! while it is open and what was chosen holds; the collector never sees it. That file is plain
//! text anybody who can write to the data folder can edit, so what it holds is never trusted:
//! only an analysis the user scheduled in this very run leaves by itself. Every entry read from
//! the file, whatever its trigger, waits for a click, in a window that shows the text that would
//! leave. The file is cleaned when the analysis is sent, cancelled or discarded.
//!
//! Two interfaces of the same user may run: every change of the list is read-change-write under
//! a lock beside the file, and an analysis is taken out of the file before its request leaves,
//! so that only one of them sends it and a cancel in one is not undone by the other.

mod file;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, RichText};
use jiff::tz::TimeZone;

use super::ai_view::{AiUi, provider_name};
use super::{App, Tab, icons, jobs_view, local_time, theme};
use crate::tr;
use file::{MAX_DOSSIER_BYTES, State};
pub use file::{file_beside, read_file, write_file};
use kernelpulse_ai::factory;
use kernelpulse_ai::subject::AiSubject;
use kernelpulse_core::config::{ProviderKind, Settings};
use kernelpulse_core::diag::activity::IDLE_THRESHOLD_SECS;
use kernelpulse_core::jobs::{Conditions, Trigger, WaitReason};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::now_ts;
use kernelpulse_core::platform::idle::idle_seconds;
use kernelpulse_core::platform::power;

/// How often the conditions are looked at while something is scheduled, and how long a failed
/// read or lock waits before it is tried again (seconds).
const TICK: Duration = Duration::from_secs(5);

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
    /// The effort the page showed, when the provider has one the program sets.
    pub effort: Option<String>,
    /// The language the answer was to be written in.
    pub lang: Lang,
}

/// What a request uses besides the dossier: what the page says before the send button, and what
/// is frozen with the dossier.
#[derive(Debug, Clone, PartialEq)]
struct Plan {
    provider: ProviderKind,
    model: Option<String>,
    effort: Option<String>,
    lang: Lang,
}

impl ScheduledAnalysis {
    fn plan(&self) -> Plan {
        Plan {
            provider: self.provider,
            model: self.model.clone(),
            effort: self.effort.clone(),
            lang: self.lang,
        }
    }
}

/// The provider, model, effort and language a request about `subject` uses with `settings`.
fn plan_of(settings: &Settings, subject: &AiSubject, lang: Lang) -> Plan {
    let plan = factory::call_plan(settings, subject.kind());
    Plan {
        provider: settings.ai_provider,
        model: plan.model,
        effort: plan.effort.map(str::to_string),
        lang,
    }
}

/// Whether sending `item` with `settings` would use something else than the user saw.
fn plan_changed(item: &ScheduledAnalysis, settings: &Settings, lang: Lang) -> bool {
    plan_of(settings, &item.subject, lang) != item.plan()
}

/// What `plan` is, as one phrase.
fn plan_text(plan: &Plan) -> String {
    let mut text = provider_name(plan.provider).to_string();
    if let Some(model) = &plan.model {
        text = format!("{text} ({model})");
    }
    if let Some(effort) = &plan.effort {
        text = tr!("jobs.later.plan_effort", plan = text, effort = effort);
    }
    let language = match plan.lang {
        Lang::En => tr!("common.lang.en"),
        Lang::Fr => tr!("common.lang.fr"),
    };
    tr!("jobs.later.plan_lang", plan = text, language = language)
}

/// Why the list could not be changed: a sentence of the catalogue for the page, and the words of
/// the system for the hover and the log.
#[derive(Debug, Clone)]
struct Failure {
    text: String,
    detail: String,
}

impl Failure {
    fn of(e: &io::Error) -> Self {
        log::warn!("the list of scheduled analyses cannot be changed: {e}");
        let text = match e.kind() {
            io::ErrorKind::WouldBlock => tr!("jobs.later.list_busy"),
            io::ErrorKind::InvalidInput => tr!("jobs.later.list_too_big"),
            _ => tr!("jobs.later.list_unavailable"),
        };
        Self {
            text: text.to_string(),
            detail: e.to_string(),
        }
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

/// What the file did that the user is told once.
#[derive(Debug, Clone, PartialEq)]
enum Notice {
    /// The file (or part of it) made no sense: it is kept under this name.
    PutAside(String),
    /// The file cannot be read now and is left alone.
    Unreadable,
}

/// What the clock and the machine said at the start of a frame: read once, and passed down.
#[derive(Debug, Clone, Copy)]
struct Reading {
    now: f64,
    idle: Option<f64>,
    ac: Option<bool>,
}

impl Reading {
    fn of(env: &dyn ScheduleEnv) -> Self {
        Self {
            now: env.now(),
            idle: env.idle_secs(),
            ac: env.on_ac(),
        }
    }
}

/// The analyses put off, and what is known about them.
pub struct Schedule {
    /// Where they are kept; none keeps them in memory only (tests that do not look at the file).
    path: Option<PathBuf>,
    env: Arc<dyn ScheduleEnv>,
    items: Vec<ScheduledAnalysis>,
    /// The file was read.
    loaded: bool,
    /// Waiting for a click: read from the file (so it may have been written by anybody), or
    /// about to go out with something else than the user saw.
    missed: Vec<u64>,
    /// The ones of `missed` whose provider, model, effort or language changed since they were
    /// scheduled.
    changed: Vec<u64>,
    /// The ones the user scheduled by a click in this run, as they were written: the only ones
    /// that leave without another click.
    mine: Vec<u64>,
    /// The provider can be asked (as of the last look).
    ready: bool,
    /// What the last frame that looked at the list read from the clock and the machine.
    reading: Option<Reading>,
    /// The one whose request is in flight.
    sending: Option<ScheduledAnalysis>,
    form: Form,
    /// Why the last analysis could not be saved.
    problem: Option<Failure>,
    /// Why the list could not be changed (a cancel, a discard).
    update_problem: Option<Failure>,
    /// The last try to take an analysis out of the list failed (it is tried again by itself).
    claim_failed: bool,
    /// What the file did, until the user has read it.
    notice: Option<Notice>,
    /// The user was told the file cannot be read (once, not at every try).
    told_unreadable: bool,
    /// The file is not read again before this time (Unix seconds).
    load_retry_at: Option<f64>,
    /// Nothing is taken out of the file by itself before this time (Unix seconds).
    claim_retry_at: Option<f64>,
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
            mine: Vec::new(),
            ready: false,
            reading: None,
            sending: None,
            form: Form::default(),
            problem: None,
            update_problem: None,
            claim_failed: false,
            notice: None,
            told_unreadable: false,
            load_retry_at: None,
            claim_retry_at: None,
        }
    }

    /// Keeps the analyses in memory only, away from the data folder (tests of the whole
    /// application).
    pub(super) fn isolated() -> Self {
        Self::new(None, Arc::new(SystemEnv))
    }

    /// Reads the file, once it can be. What it holds was written by an earlier launch, or by
    /// anybody: it all waits for a click. A file that is being used by the other interface, or
    /// cannot be read now, is tried again a few seconds later, and never written over meanwhile.
    fn load(&mut self) {
        if self.loaded {
            return;
        }
        let Some(path) = self.path.clone() else {
            self.loaded = true;
            return;
        };
        let now = self.env.now();
        if self.load_retry_at.is_some_and(|at| now < at) {
            return;
        }
        let lock = match file::lock(&path) {
            Ok(lock) => Some(lock),
            // The other interface is changing the list: the next frame.
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return,
            Err(e) => {
                log::warn!("the lock of the scheduled analyses cannot be taken: {e}");
                None
            }
        };
        let opened = if lock.is_some() {
            file::remove_stale_temporaries(&path);
            file::open(&path)
        } else {
            file::Opened {
                items: read_file(&path),
                state: State::Readable,
            }
        };
        drop(lock);
        match opened.state {
            State::Unreadable(e) => {
                log::warn!("the scheduled analyses cannot be read: {e}");
                self.load_retry_at = Some(now + TICK.as_secs_f64());
                if !self.told_unreadable {
                    self.told_unreadable = true;
                    self.notice = Some(Notice::Unreadable);
                }
                return;
            }
            State::PutAside(name) => self.notice = Some(Notice::PutAside(name)),
            State::Readable => {}
        }
        self.told_unreadable = false;
        self.loaded = true;
        self.adopt(opened.items);
    }

    /// Takes `items` (what the file holds now) as the list. What was not scheduled by a click of
    /// this run, or no longer is what that click wrote, waits for a click.
    fn adopt(&mut self, items: Vec<ScheduledAnalysis>) {
        let old = std::mem::replace(&mut self.items, items);
        let items = &self.items;
        let there = |id: &u64| items.iter().any(|i| i.id == *id);
        self.mine
            .retain(|id| items.iter().any(|i| i.id == *id && old.contains(i)));
        self.missed.retain(there);
        self.changed.retain(there);
        for item in items {
            if !self.mine.contains(&item.id) && !self.missed.contains(&item.id) {
                self.missed.push(item.id);
            }
        }
    }

    /// Changes the list the way `change` says, on what the file holds right now: the lock is
    /// taken, the file is read again, changed and written, so that nothing another interface did
    /// is undone. Nothing is written over a file that cannot be read, and the lock is never
    /// waited for.
    fn with_file<R>(
        &mut self,
        change: impl FnOnce(&mut Vec<ScheduledAnalysis>) -> R,
    ) -> io::Result<R> {
        let Some(path) = self.path.clone() else {
            let mut items = self.items.clone();
            let result = change(&mut items);
            self.adopt(items);
            return Ok(result);
        };
        let _lock = file::lock(&path)?;
        let file::Opened { mut items, state } = file::open(&path);
        match state {
            State::Unreadable(e) => return Err(e),
            State::PutAside(name) => self.notice = Some(Notice::PutAside(name)),
            State::Readable => {}
        }
        let before = items.clone();
        let result = change(&mut items);
        if items != before {
            file::write_or_remove(&path, &items)?;
        }
        self.loaded = true;
        self.adopt(items);
        Ok(result)
    }

    /// Takes the analysis `id` out of the file, for it to be sent: it is gone from the file
    /// before its request leaves, and only if it is still there as this interface has it (the
    /// other one may have sent or cancelled it). None when it is not to be sent, and the file is
    /// tried again later when it could not be used.
    fn claim(&mut self, id: u64) -> Option<ScheduledAnalysis> {
        let expected = self.items.iter().find(|i| i.id == id)?.clone();
        let taken = self.with_file(|items| {
            let at = items.iter().position(|i| *i == expected)?;
            Some(items.remove(at))
        });
        match taken {
            Ok(item) => {
                self.update_problem = None;
                self.claim_failed = false;
                item
            }
            Err(e) => {
                log::warn!("a scheduled analysis cannot be taken out of the file: {e}");
                self.claim_failed = true;
                self.claim_retry_at = Some(self.env.now() + TICK.as_secs_f64());
                None
            }
        }
    }

    /// Cancels (or discards) the analysis `id`.
    fn remove(&mut self, id: u64) {
        let Some(expected) = self.items.iter().find(|i| i.id == id).cloned() else {
            return;
        };
        self.update_problem = match self.with_file(|items| items.retain(|i| *i != expected)) {
            Ok(()) => None,
            Err(e) => Some(Failure::of(&e)),
        };
    }

    /// The first analysis that is the user's own of this run, whose conditions hold.
    fn next_due(&self, now: Reading) -> Option<&ScheduledAnalysis> {
        if self.claim_retry_at.is_some_and(|at| now.now < at) {
            return None;
        }
        self.items.iter().find(|i| {
            self.mine.contains(&i.id)
                && !self.missed.contains(&i.id)
                && gate(i, now.now, now.idle, now.ac) == Gate::Go
        })
    }

    /// The first analysis waiting for a click whose time has come.
    fn next_to_ask(&self, now: f64) -> Option<u64> {
        self.missed.iter().copied().find(|id| {
            self.items
                .iter()
                .find(|i| i.id == *id)
                .is_some_and(|i| !matches!(i.trigger, Trigger::At(at) if now < at))
        })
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

    /// The analyses that wait for the user to confirm: what the file held, and what would go out
    /// with another provider, model, effort or language than the user saw.
    pub fn missed_scheduled(&self) -> Vec<u64> {
        self.schedule.missed.clone()
    }

    /// Schedules the dossier the page shows, as it is, with the provider, model, effort and
    /// language the page shows (`lang`). False when there is none to schedule (not ready yet, or
    /// something was sent already: the dossier is then part of a conversation), or when it could
    /// not be saved.
    pub fn schedule_current(
        &mut self,
        trigger: Trigger,
        conditions: Conditions,
        settings: &Settings,
        lang: Lang,
    ) -> bool {
        self.schedule.load();
        let Some((subject, name, who, dossier)) = self.frozen_dossier() else {
            return false;
        };
        if dossier.len() > MAX_DOSSIER_BYTES {
            let text = tr!("jobs.later.too_big").to_string();
            self.schedule.problem = Some(Failure {
                detail: text.clone(),
                text,
            });
            return false;
        }
        let plan = plan_of(settings, &subject, lang);
        let created = self.schedule.env.now();
        let saved = self.schedule.with_file(move |items| {
            let id = items.iter().map(|i| i.id).max().map_or(1, |m| m + 1);
            items.push(ScheduledAnalysis {
                id,
                subject,
                name,
                who,
                dossier,
                trigger,
                conditions,
                created,
                provider: plan.provider,
                model: plan.model,
                effort: plan.effort,
                lang: plan.lang,
            });
            id
        });
        match saved {
            Ok(id) => {
                // The click is the consent for this one, as written.
                self.schedule.mine.push(id);
                self.schedule.missed.retain(|m| *m != id);
                self.schedule.problem = None;
                true
            }
            Err(e) => {
                self.schedule.problem = Some(Failure::of(&e));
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

/// Looks at what is scheduled, once per frame: sends what the user scheduled in this run when it
/// is due, and asks about the rest. Does nothing at all when nothing is scheduled.
pub(super) fn tick(app: &mut App, ctx: &egui::Context) {
    let on_ai_tab = app.tab == Tab::Ai;
    let lang = app.current_lang();
    app.ai.schedule.load();
    if !app.ai.schedule.loaded {
        // Retried later, even if nobody touches the window.
        ctx.request_repaint_after(TICK);
    }
    notice_window(app, ctx);
    let ai = &mut app.ai;
    if ai.schedule.items.is_empty() && ai.schedule.sending.is_none() {
        ai.schedule.reading = None;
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

    // The clock and the machine, once for everything below.
    let reading = Reading::of(&*ai.schedule.env);
    ai.schedule.reading = Some(reading);

    // What waits for a click, or is due, is not sent with something else than the user saw.
    let schedule = &mut ai.schedule;
    let to_ask: Vec<u64> = schedule
        .items
        .iter()
        .filter(|i| {
            let due = schedule.missed.contains(&i.id)
                || gate(i, reading.now, reading.idle, reading.ac) == Gate::Go;
            due && plan_changed(i, &settings, lang)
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
    if let Some(due) = ai.schedule.next_due(reading).cloned()
        && ready
        && ai.page_can_take(&due, on_ai_tab)
    {
        send(app, ctx, due.id, lang);
        return;
    }
    if let Some(id) = app.ai.schedule.next_to_ask(reading.now) {
        missed_window(app, ctx, id, ready, on_ai_tab, lang, &settings);
    }
}

/// Takes the analysis `id` out of the file and sends it, with the dossier it kept.
fn send(app: &mut App, ctx: &egui::Context, id: u64, lang: Lang) {
    let Some(item) = app.ai.schedule.claim(id) else {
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

/// Says once that the file was put aside or cannot be read.
fn notice_window(app: &mut App, ctx: &egui::Context) {
    let Some(notice) = app.ai.schedule.notice.clone() else {
        return;
    };
    let text = match &notice {
        Notice::PutAside(name) => tr!("jobs.later.file_aside", file = name),
        Notice::Unreadable => tr!("jobs.later.file_unreadable").to_string(),
    };
    let mut close = false;
    egui::Window::new(tr!("jobs.later.notice_title"))
        .id(egui::Id::unique("scheduled_analysis_notice"))
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            ui.add(egui::Label::new(text).wrap());
            close = ui.button(tr!("jobs.later.close")).clicked();
        });
    if close {
        app.ai.schedule.notice = None;
    }
}

/// The longest row of the dossier window, in characters: a line that long is shown on several
/// rows, so that no row is costly to lay out whatever the file held.
const ROW_CHARS: usize = 400;

/// The rows of `text`: its lines, the long ones cut every [`ROW_CHARS`] characters. Nothing is
/// left out and nothing is added but the cuts.
fn rows_of(text: &str) -> impl Iterator<Item = &str> {
    text.lines().flat_map(|line| {
        let mut rest = Some(line);
        std::iter::from_fn(move || {
            let current = rest?;
            let cut = current
                .char_indices()
                .nth(ROW_CHARS)
                .map_or(current.len(), |(at, _)| at);
            let (row, tail) = current.split_at(cut);
            rest = (!tail.is_empty()).then_some(tail);
            Some(row)
        })
    })
}

/// The text of a dossier, as rows: only the rows in view are laid out, so that a long dossier
/// costs no more than a short one.
fn dossier_rows(ui: &mut egui::Ui, dossier: &str) {
    let row = ui.text_style_height(&egui::TextStyle::Monospace);
    let count = rows_of(dossier).count();
    egui::ScrollArea::both()
        .max_height(240.0)
        .auto_shrink([false, true])
        .show_rows(ui, row, count, |ui, rows| {
            for line in rows_of(dossier).skip(rows.start).take(rows.len()) {
                ui.add(egui::Label::new(RichText::new(line).monospace()).extend());
            }
        });
}

/// "Send it now?" for an analysis that waits for a click: the text that would leave and where it
/// would go, then Send or Cancel.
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
    let plan = plan_text(&plan_of(settings, &item.subject, lang));
    let was = plan_text(&item.plan());
    let claim_failed = app.ai.schedule.claim_failed;
    let (mut send_now, mut discard) = (false, false);
    let title = if changed {
        tr!("jobs.later.changed_title")
    } else {
        tr!("jobs.later.missed_title")
    };
    egui::Window::new(title)
        .id(egui::Id::unique(("scheduled_analysis_missed", id)))
        .collapsible(false)
        .resizable(false)
        .default_width(520.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            let body = if changed {
                tr!("jobs.later.changed_body", provider = &plan)
            } else {
                tr!("jobs.later.missed_body", who = &item.who, when = &when)
            };
            ui.add(egui::Label::new(body).wrap());
            if changed {
                ui.add(egui::Label::new(tr!("jobs.later.changed_was", plan = &was)).wrap());
            } else {
                ui.add(egui::Label::new(tr!("jobs.later.sent_to", plan = &plan)).wrap());
            }
            if claim_failed {
                ui.add(egui::Label::new(tr!("jobs.later.claim_failed")).wrap());
            }
            ui.add(
                egui::Label::new(RichText::new(tr!(
                    "jobs.later.dossier_size",
                    chars = item.dossier.chars().count()
                )))
                .wrap(),
            );
            dossier_rows(ui, &item.dossier);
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
        // Taken out of the file first; it leaves the waiting list with it.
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
    // A greyed button shows its tooltip only through `on_disabled_hover_text`.
    let button = ui
        .add_enabled(can_schedule, egui::Button::new(label))
        .on_hover_text(tr!("jobs.later.button_hint"))
        .on_disabled_hover_text(tr!("jobs.later.button_disabled"));
    if button.clicked() {
        ai.schedule.form.open = !ai.schedule.form.open;
    }
    if ai.schedule.form.open && can_schedule {
        let t = theme::current(ui.ctx());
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
            if form.only_on_ac && env.on_ac().is_none() {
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
                        tr!("jobs.later.save_failed", detail = &problem.text)
                    ))
                    .color(t.warn),
                )
                .on_hover_text(&problem.detail);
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
            if ai.schedule_current(trigger, conditions, settings, crate::i18n::lang()) {
                ai.schedule.form.open = false;
            }
        }
        Some(Event::Cancel(id)) => ai.schedule.remove(id),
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
    // What the frame's tick read; a frame that has none yet reads once for the whole list.
    let Reading { now, idle, ac } = schedule
        .reading
        .unwrap_or_else(|| Reading::of(&*schedule.env));
    if let Some(problem) = &schedule.update_problem {
        ui.label(RichText::new(tr!("jobs.later.update_failed", detail = &problem.text)).weak())
            .on_hover_text(&problem.detail);
    }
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

    #[test]
    fn long_lines_are_cut_into_rows_and_nothing_is_lost() {
        assert_eq!(rows_of("a\n\nb").collect::<Vec<_>>(), ["a", "", "b"]);
        let long = "é".repeat(ROW_CHARS * 2 + 5);
        let rows: Vec<&str> = rows_of(&long).collect();
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|r| r.chars().count() <= ROW_CHARS));
        assert_eq!(rows.concat(), long);
        assert_eq!(rows_of("").count(), 0);
    }
}
