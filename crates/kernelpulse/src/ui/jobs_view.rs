//! "Background tasks" section of the Diagnostic tab: what the collector runs for the lot 3
//! functions (updating the usual ranges, scanning the history, scheduled analyses), with the
//! state of each, and the buttons to suspend, resume or cancel it.
//!
//! The collector is asked rarely (every few seconds), and only while the section is drawn: the
//! panel has no thread of its own, a frame starts the request and a worker thread waits for the
//! answer, so that no frame ever waits for the collector. The state of a task is always a word
//! next to its icon, never a colour alone.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use jiff::tz::TimeZone;

use super::live::LiveLink;
use super::{icons, local_time, theme};
use crate::i18n::tr_dynamic;
use crate::tr;
use kernelpulse_core::ipc::client::IpcClient;
use kernelpulse_core::ipc::{Request, Response};
use kernelpulse_core::jobs::{
    JobAction, JobInfo, JobKind, JobState, Trigger, UnknownSources, WaitReason,
};

/// How often the collector is asked while the section is drawn.
pub const POLL_INTERVAL: Duration = Duration::from_secs(5);
/// How long the collector has to answer.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
/// How long a frame waits before looking again at a request in flight.
const WORKER_POLL: Duration = Duration::from_millis(100);

/// Where the tasks come from. The collector in production, a fake in tests.
pub trait JobSource: Send + Sync {
    /// Every task the collector knows, the finished ones included while it keeps them.
    fn list(&self) -> anyhow::Result<Vec<JobInfo>>;
    /// Asks the collector to suspend, resume or cancel a task.
    fn control(&self, id: u64, action: JobAction) -> anyhow::Result<()>;
}

/// The collector, over the same connection checks as every other request of the interface. The
/// connection is kept for the next calls (checking it may hash the collector's executable); any
/// error drops it.
pub struct IpcJobs {
    link: LiveLink,
    client: Mutex<Option<IpcClient>>,
}

impl IpcJobs {
    pub fn new(link: LiveLink) -> Self {
        Self {
            link,
            client: Mutex::new(None),
        }
    }

    fn request(&self, request: &Request) -> anyhow::Result<Response> {
        let mut kept = self.client.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.is_none() {
            *kept = Some(IpcClient::connect(&self.link.endpoint, &self.link.policy)?);
        }
        let client = kept.as_mut().expect("the client was just connected");
        match client.request_within(request, REQUEST_TIMEOUT) {
            Ok(answer) => Ok(answer),
            Err(e) => {
                *kept = None;
                Err(e.into())
            }
        }
    }
}

impl JobSource for IpcJobs {
    fn list(&self) -> anyhow::Result<Vec<JobInfo>> {
        match self.request(&Request::Jobs)? {
            Response::Jobs(jobs) => Ok(jobs),
            Response::Error(message) => anyhow::bail!("{message}"),
            other => anyhow::bail!("unexpected answer from the collector: {other:?}"),
        }
    }

    fn control(&self, id: u64, action: JobAction) -> anyhow::Result<()> {
        match self.request(&Request::JobControl { id, action })? {
            Response::Error(message) => anyhow::bail!("{message}"),
            _ => Ok(()),
        }
    }
}

type Listing = Result<Vec<JobInfo>, String>;

/// State of the section.
pub struct JobsPanel {
    source: Option<Arc<dyn JobSource>>,
    /// The source was chosen by hand (tests): the link of the collector does not replace it.
    pinned: bool,
    interval: Duration,
    zone: TimeZone,
    jobs: Vec<JobInfo>,
    /// The collector said what its tasks are (an empty list included).
    loaded: bool,
    /// Why the list could not be read.
    error: Option<String>,
    /// Why the last button was refused.
    refused: Option<String>,
    fetch: Option<Receiver<Listing>>,
    control: Option<Receiver<Result<(), String>>>,
    last_fetch: Option<Instant>,
}

impl Default for JobsPanel {
    fn default() -> Self {
        Self {
            source: None,
            pinned: false,
            interval: POLL_INTERVAL,
            zone: TimeZone::system(),
            jobs: Vec::new(),
            loaded: false,
            error: None,
            refused: None,
            fetch: None,
            control: None,
            last_fetch: None,
        }
    }
}

impl JobsPanel {
    /// Reads the tasks from `source` instead of the collector (tests).
    pub fn set_source(&mut self, source: Arc<dyn JobSource>) {
        self.source = Some(source);
        self.pinned = true;
    }

    /// Replaces [`POLL_INTERVAL`] (tests do not wait that long).
    pub fn set_interval(&mut self, interval: Duration) {
        self.interval = interval;
    }

    /// The zone the times of the section are written in (tests; the system zone otherwise).
    pub fn set_zone(&mut self, zone: TimeZone) {
        self.zone = zone;
    }

    /// Reaches the collector at `link`, unless a source was chosen by hand.
    pub fn use_link(&mut self, link: Option<&LiveLink>) {
        if self.pinned || self.source.is_some() {
            return;
        }
        if let Some(link) = link {
            self.source = Some(Arc::new(IpcJobs::new(link.clone())));
        }
    }

    /// Collects the answers of the workers, when they are done.
    fn poll(&mut self) {
        if let Some(rx) = &self.fetch {
            match rx.try_recv() {
                Ok(Ok(jobs)) => {
                    self.jobs = jobs;
                    self.loaded = true;
                    self.error = None;
                    self.fetch = None;
                }
                Ok(Err(e)) => {
                    self.error = Some(e);
                    self.fetch = None;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.error = Some(tr!("jobs.view.worker_stopped").to_string());
                    self.fetch = None;
                }
            }
        }
        if let Some(rx) = &self.control {
            match rx.try_recv() {
                Ok(outcome) => {
                    self.refused = outcome.err();
                    self.control = None;
                    // The list is read again at once: the button changed something.
                    self.last_fetch = None;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.control = None,
            }
        }
    }

    fn due(&self) -> bool {
        self.fetch.is_none()
            && self.control.is_none()
            && self
                .last_fetch
                .is_none_or(|at| at.elapsed() >= self.interval)
    }

    fn start_fetch(&mut self, ctx: &egui::Context, source: &Arc<dyn JobSource>) {
        let (tx, rx) = channel();
        let (source, ctx) = (source.clone(), ctx.clone());
        let spawned = std::thread::Builder::new()
            .name("jobs".into())
            .spawn(move || {
                let _ = tx.send(source.list().map_err(|e| format!("{e:#}")));
                ctx.request_repaint();
            });
        self.last_fetch = Some(Instant::now());
        match spawned {
            Ok(_) => self.fetch = Some(rx),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn start_control(
        &mut self,
        ctx: &egui::Context,
        source: &Arc<dyn JobSource>,
        id: u64,
        action: JobAction,
    ) {
        let (tx, rx) = channel();
        let (source, ctx) = (source.clone(), ctx.clone());
        let spawned = std::thread::Builder::new()
            .name("jobs-control".into())
            .spawn(move || {
                let _ = tx.send(source.control(id, action).map_err(|e| format!("{e:#}")));
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => self.control = Some(rx),
            Err(e) => self.refused = Some(e.to_string()),
        }
    }
}

/// Which buttons a task in `state` offers, and which of them can be pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Buttons {
    suspend: bool,
    resume: bool,
    cancel: bool,
}

fn buttons_for(state: &JobState) -> Buttons {
    let (suspend, resume, cancel) = match state {
        JobState::Scheduled | JobState::Waiting(_) | JobState::Running => (true, false, true),
        JobState::Suspended => (false, true, true),
        JobState::Done | JobState::Failed(_) | JobState::Cancelled => (false, false, false),
    };
    Buttons {
        suspend,
        resume,
        cancel,
    }
}

fn state_icon(state: &JobState) -> &'static str {
    match state {
        JobState::Scheduled => icons::CLOCK_COUNTER_CLOCKWISE,
        JobState::Waiting(_) => icons::TIMER,
        JobState::Running => icons::CIRCLE_NOTCH,
        JobState::Suspended => icons::PAUSE,
        JobState::Done => icons::CHECK_CIRCLE,
        JobState::Failed(_) => icons::WARNING_OCTAGON,
        JobState::Cancelled => icons::PROHIBIT,
    }
}

/// A key of the catalog, or the key itself when it is missing (visible, and caught by the tests).
fn text_of(key: &'static str) -> &'static str {
    tr_dynamic(key).unwrap_or(key)
}

/// Why a task waits, in words.
pub(super) fn wait_text(reason: WaitReason, trigger: Trigger, zone: &TimeZone) -> String {
    match (reason, trigger) {
        (WaitReason::OnBattery, _) => tr!("jobs.view.wait_ac").to_string(),
        (WaitReason::NotIdle, _) => tr!("jobs.view.wait_idle").to_string(),
        (WaitReason::NotYet, Trigger::At(at)) => tr!(
            "jobs.view.wait_until",
            time = local_time::format_in(at, zone, "%H:%M")
        ),
        (WaitReason::NotYet, _) => text_of(reason.label_key()).to_string(),
    }
}

/// What cannot be checked for a task, when something cannot: the condition holds nothing back.
fn unchecked_text(unchecked: UnknownSources) -> Option<String> {
    match (unchecked.idle, unchecked.power) {
        (false, false) => None,
        (true, false) => Some(tr!("jobs.view.unchecked_idle").to_string()),
        (false, true) => Some(tr!("jobs.view.unchecked_power").to_string()),
        (true, true) => Some(tr!("jobs.view.unchecked_both").to_string()),
    }
}

fn progress_text(done: u64, total: u64) -> String {
    let percent = (done * 100).checked_div(total).unwrap_or(0);
    tr!(
        "jobs.view.progress",
        done = done,
        total = total,
        percent = percent
    )
}

/// One button; its accessible name says which task it acts on.
fn action_button(ui: &mut egui::Ui, enabled: bool, label: &str, task: &str) -> bool {
    let response = ui.add_enabled(enabled, egui::Button::new(label));
    let name = format!("{label}: {task}");
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label(name);
    });
    response.clicked()
}

/// Draws the section.
pub fn show(ui: &mut egui::Ui, panel: &mut JobsPanel) {
    ui.add_space(8.0);
    ui.label(theme::semibold(format!("{} {}", icons::TIMER, tr!("jobs.view.title"))).size(16.0));
    ui.separator();
    panel.poll();
    let Some(source) = panel.source.clone() else {
        ui.label(tr!("jobs.view.no_collector"));
        return;
    };
    if panel.due() {
        panel.start_fetch(ui.ctx(), &source);
    }
    // The next reading comes by itself while the section is drawn, and not otherwise.
    let wait = if panel.fetch.is_some() || panel.control.is_some() {
        WORKER_POLL
    } else {
        panel.interval
    };
    ui.ctx().request_repaint_after(wait);

    let t = theme::current(ui.ctx());
    if let Some(e) = &panel.error {
        ui.label(
            RichText::new(format!(
                "{} {}",
                theme::Level::Warn.icon(),
                tr!("jobs.view.unavailable", detail = e)
            ))
            .color(t.warn),
        );
    } else if panel.loaded && panel.jobs.is_empty() {
        ui.label(tr!("jobs.view.none"));
    }
    if let Some(e) = &panel.refused {
        ui.label(
            RichText::new(format!(
                "{} {}",
                theme::Level::Warn.icon(),
                tr!("jobs.view.refused", detail = e)
            ))
            .color(t.warn),
        );
    }

    let busy = panel.control.is_some();
    let mut clicked: Option<(u64, JobAction)> = None;
    for job in &panel.jobs {
        let kind = text_of(job.kind.label_key());
        let can = buttons_for(&job.state);
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::semibold(kind));
            // The word and its icon, together: the state is never told by colour alone.
            ui.label(format!(
                "{} {}",
                state_icon(&job.state),
                text_of(job.state.label_key())
            ));
            if let Some((done, total)) = job.progress {
                ui.label(progress_text(done, total));
            }
            if let JobState::Waiting(reason) = job.state {
                ui.label(RichText::new(wait_text(reason, job.trigger, &panel.zone)).weak());
            }
            if let JobState::Failed(reason) = &job.state {
                ui.label(RichText::new(reason).weak());
            }
            if let Some(note) = unchecked_text(job.unchecked) {
                ui.label(RichText::new(note).weak());
            }
            // A request already sent to the AI provider cannot be paused, only given up.
            if job.kind == JobKind::ScheduledAnalysis && job.state == JobState::Running {
                if action_button(ui, !busy, tr!("jobs.view.abandon"), kind) {
                    clicked = Some((job.id, JobAction::Cancel));
                }
                return;
            }
            if action_button(ui, can.suspend && !busy, tr!("jobs.view.suspend"), kind) {
                clicked = Some((job.id, JobAction::Suspend));
            }
            if action_button(ui, can.resume && !busy, tr!("jobs.view.resume"), kind) {
                clicked = Some((job.id, JobAction::Resume));
            }
            if action_button(ui, can.cancel && !busy, tr!("jobs.view.cancel"), kind) {
                clicked = Some((job.id, JobAction::Cancel));
            }
        });
    }
    if let Some((id, action)) = clicked {
        panel.start_control(ui.ctx(), &source, id, action);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_follow_the_state() {
        let b = |s| buttons_for(&s);
        assert_eq!(
            b(JobState::Running),
            Buttons {
                suspend: true,
                resume: false,
                cancel: true
            }
        );
        assert!(b(JobState::Suspended).resume && !b(JobState::Suspended).suspend);
        for s in [
            JobState::Done,
            JobState::Failed(String::new()),
            JobState::Cancelled,
        ] {
            assert_eq!(
                b(s),
                Buttons {
                    suspend: false,
                    resume: false,
                    cancel: false
                }
            );
        }
    }
}
