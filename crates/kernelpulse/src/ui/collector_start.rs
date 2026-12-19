//! The banner of an absent collector: the last record of the history, the advice about the
//! automatic start, and the button that starts the collector.
//!
//! The collector is the only program the interface starts by itself, and only the one in its own
//! folder: no argument, no shell, no search in `PATH`. It is detached: it goes on when the
//! window is closed. Reading the facts and starting the program both run on worker threads.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};

use kernelpulse_core::history::store::Store;
use kernelpulse_core::ipc::client::COLLECTOR_EXE;
use kernelpulse_core::platform::detached::{Detached, spawn_detached};
use kernelpulse_core::platform::startup_entry;

use super::help::next_step::{ErrorKind, with_next_step};
use super::live::{FallbackReason, SourceMode};
use super::local_time::format_local;
use super::{icons, theme};
use crate::tr;

/// A collector that ends with an error this soon after its start is a failed start.
const EARLY_EXIT_WATCH: Duration = Duration::from_millis(1_500);
/// How often the started collector is looked at during [`EARLY_EXIT_WATCH`].
const EARLY_EXIT_POLL: Duration = Duration::from_millis(50);
/// Longest wait for a started collector to answer. The live source looks for it every 10 s.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);
/// The facts are read again this often: the user may install the automatic start meanwhile.
const FACTS_TTL: Duration = Duration::from_secs(30);

/// Why the collector could not be started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartError {
    /// It is not in the folder of the interface.
    Missing,
    /// The system refused to start it, for this reason.
    Failed(String),
    /// It started and ended at once with an error (its exit code, when there is one).
    Exited(Option<i32>),
    /// It was started, but the interface cannot reach it.
    NoAnswer,
}

impl StartError {
    /// What happened and what to do, in the current language.
    fn text(&self) -> String {
        match self {
            Self::Missing => with_next_step(
                tr!("common.banner.start_missing"),
                ErrorKind::CollectorMissing,
            ),
            Self::Failed(detail) => with_next_step(
                &tr!("common.banner.start_failed", detail = detail),
                ErrorKind::CollectorStartFailed,
            ),
            Self::Exited(code) => {
                let code = code.map_or_else(|| "?".to_string(), |c| c.to_string());
                with_next_step(
                    &tr!("common.banner.start_exited", code = code),
                    ErrorKind::CollectorStartFailed,
                )
            }
            Self::NoAnswer => with_next_step(
                tr!("common.banner.start_no_answer"),
                ErrorKind::CollectorStartFailed,
            ),
        }
    }
}

/// What the interface knows of a collector it started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Started {
    /// See [`Detached::may_stop_with_parent`].
    pub may_stop_with_parent: bool,
}

/// What the banner asks of the system. A trait so that no test starts a real collector nor
/// looks at the automatic start of the machine.
pub trait CollectorControl: Send + Sync {
    /// Starts the collector; may take a second or two.
    fn start(&self) -> Result<Started, StartError>;
    /// Whether the collector is registered to start with the session.
    fn autostart_installed(&self) -> bool;
}

/// Starts nothing (tests that do not give another control).
pub struct NoCollectorControl;

impl CollectorControl for NoCollectorControl {
    fn start(&self) -> Result<Started, StartError> {
        Err(StartError::Missing)
    }

    fn autostart_installed(&self) -> bool {
        false
    }
}

/// The collector installed next to the interface.
pub struct SystemCollector {
    folder: Option<PathBuf>,
    autostart: Box<dyn Fn() -> bool + Send + Sync>,
}

impl SystemCollector {
    pub fn new() -> Self {
        let folder = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf));
        Self::with(folder, startup_entry::exists)
    }

    /// With the folder of the programs, and what tells whether the automatic start is installed
    /// (tests never look at the real entry).
    pub fn with(
        folder: Option<PathBuf>,
        autostart: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            folder,
            autostart: Box::new(autostart),
        }
    }
}

impl Default for SystemCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl CollectorControl for SystemCollector {
    fn start(&self) -> Result<Started, StartError> {
        let folder = self.folder.as_deref().ok_or(StartError::Missing)?;
        start_in_folder(folder, EARLY_EXIT_WATCH, spawn_detached)
    }

    fn autostart_installed(&self) -> bool {
        (self.autostart)()
    }
}

/// Starts the collector of `folder` with `spawn` and watches it for `watch`: one that ends with
/// an error in that time did not start. One that ends well found another collector running, about
/// which this start tells nothing.
pub fn start_in_folder(
    folder: &Path,
    watch: Duration,
    spawn: impl FnOnce(&Path) -> io::Result<Detached>,
) -> Result<Started, StartError> {
    let exe = folder.join(COLLECTOR_EXE);
    if !exe.is_file() {
        return Err(StartError::Missing);
    }
    let Detached {
        mut child,
        may_stop_with_parent,
    } = spawn(&exe).map_err(|e| StartError::Failed(e.to_string()))?;
    let deadline = Instant::now() + watch;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => {
                return Ok(Started {
                    may_stop_with_parent: false,
                });
            }
            Ok(Some(status)) => return Err(StartError::Exited(status.code())),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(EARLY_EXIT_POLL),
            Ok(None) | Err(_) => break,
        }
    }
    // Unix keeps an ended child as a zombie until its parent has waited for it.
    #[cfg(unix)]
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(Started {
        may_stop_with_parent,
    })
}

/// What the banner says besides the absence itself.
#[derive(Debug, Clone, Copy)]
struct Facts {
    /// Time of the newest measure of the history, if there is one.
    last_record: Option<f64>,
    autostart_installed: bool,
}

impl Facts {
    fn read(control: &dyn CollectorControl, db_path: &Path) -> Self {
        Self {
            last_record: Store::last_record_in(db_path).ok().flatten(),
            autostart_installed: control.autostart_installed(),
        }
    }
}

enum Start {
    Idle,
    /// Asked at `since`; `outcome` is there until the worker has answered.
    Starting {
        since: Instant,
        outcome: Option<Receiver<Result<Started, StartError>>>,
    },
    Failed(StartError),
}

/// How a screen without history can tell to start the collector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StartAdvice {
    /// The command that installs the automatic start, which is missing.
    Command,
    /// The button of the banner.
    Button,
    /// Nothing: there is no button, and the command would not help.
    None,
}

/// State of the banner.
pub struct CollectorStart {
    control: Arc<dyn CollectorControl>,
    facts: Option<Facts>,
    facts_at: Option<Instant>,
    facts_rx: Option<Receiver<Facts>>,
    start: Start,
    /// The started collector may stop with the program that opened the interface: told until the
    /// user has read it, or that collector is gone.
    may_stop_with_parent: bool,
    /// The banner, so its button, is shown.
    absent: bool,
    /// Longest wait for a started collector to answer.
    pub answer_timeout: Duration,
    /// The system is asked on the calling thread instead of a worker (tests only: it makes the
    /// first frame deterministic).
    pub inline: bool,
}

impl CollectorStart {
    pub(super) fn new(control: Arc<dyn CollectorControl>) -> Self {
        Self {
            control,
            facts: None,
            facts_at: None,
            facts_rx: None,
            start: Start::Idle,
            may_stop_with_parent: false,
            absent: false,
            answer_timeout: ANSWER_TIMEOUT,
            inline: false,
        }
    }

    /// Replaces the control; what was read with the previous one is forgotten.
    pub(super) fn set_control(&mut self, control: Arc<dyn CollectorControl>) {
        self.control = control;
        self.forget_facts();
    }

    /// What an empty history advises. While the facts are not known yet the command is left out,
    /// rather than given for a moment when it is of no use.
    pub(super) fn advice(&self) -> StartAdvice {
        if self.facts.is_some_and(|f| !f.autostart_installed) {
            StartAdvice::Command
        } else if self.absent {
            StartAdvice::Button
        } else {
            StartAdvice::None
        }
    }

    fn forget_facts(&mut self) {
        self.facts = None;
        self.facts_at = None;
        self.facts_rx = None;
    }

    /// Follows the source of the data, once per frame: reads the facts while no collector is
    /// connected, and watches a start that was asked for.
    pub(super) fn update(&mut self, ctx: &egui::Context, mode: SourceMode, db_path: &Path) {
        self.absent = mode == SourceMode::InProcess(FallbackReason::NoCollector);
        // A start that has not answered yet is still listened to: it may have something to tell.
        let pending = matches!(
            self.start,
            Start::Starting {
                outcome: Some(_),
                ..
            }
        );
        if !self.absent && !pending {
            self.start = Start::Idle;
        }
        self.update_start(ctx);
        let coming = matches!(mode, SourceMode::Collector | SourceMode::Connecting);
        // Not connected, not about to be, and no start under way (a refusal included): the
        // collector that was started is gone, or it is not the one that answers.
        if !coming && !matches!(self.start, Start::Starting { .. }) {
            self.may_stop_with_parent = false;
        }
        if coming {
            self.forget_facts();
            return;
        }
        self.update_facts(ctx, db_path);
    }

    fn update_facts(&mut self, ctx: &egui::Context, db_path: &Path) {
        if let Some(rx) = &self.facts_rx {
            match rx.try_recv() {
                Ok(facts) => {
                    self.facts = Some(facts);
                    self.facts_rx = None;
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.facts_rx = None,
            }
        }
        if self.facts_at.is_some_and(|at| at.elapsed() < FACTS_TTL) {
            return;
        }
        self.facts_at = Some(Instant::now());
        if self.inline {
            self.facts = Some(Facts::read(self.control.as_ref(), db_path));
            return;
        }
        let (control, db_path) = (self.control.clone(), db_path.to_path_buf());
        self.facts_rx = Some(ask(ctx, move || Facts::read(control.as_ref(), &db_path)));
    }

    fn update_start(&mut self, ctx: &egui::Context) {
        let Start::Starting { since, outcome } = &mut self.start else {
            return;
        };
        let failed = match outcome.as_ref().map(Receiver::try_recv) {
            Some(Ok(Ok(started))) => {
                *outcome = None;
                self.may_stop_with_parent = started.may_stop_with_parent;
                None
            }
            Some(Ok(Err(e))) => Some(e),
            // The worker ended without an answer.
            Some(Err(TryRecvError::Disconnected)) => Some(StartError::NoAnswer),
            Some(Err(TryRecvError::Empty)) => None,
            None => (since.elapsed() >= self.answer_timeout).then_some(StartError::NoAnswer),
        };
        match failed {
            Some(e) => {
                log::warn!("the collector could not be started: {e:?}");
                self.start = Start::Failed(e);
            }
            None => ctx.request_repaint_after(Duration::from_millis(500)),
        }
    }

    fn start_now(&mut self, ctx: &egui::Context) {
        let control = self.control.clone();
        self.start = if self.inline {
            match control.start() {
                Ok(started) => {
                    self.may_stop_with_parent = started.may_stop_with_parent;
                    Start::Starting {
                        since: Instant::now(),
                        outcome: None,
                    }
                }
                Err(e) => Start::Failed(e),
            }
        } else {
            Start::Starting {
                since: Instant::now(),
                outcome: Some(ask(ctx, move || control.start())),
            }
        };
    }

    /// Whether something is left to tell once the collector is connected.
    pub(super) fn has_notice(&self) -> bool {
        self.may_stop_with_parent
    }

    /// Draws what is left to tell, with the button that ends it.
    pub(super) fn show_notice(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            let level = theme::Level::Info;
            ui.label(format!(
                "{} {}",
                level.icon(),
                tr!("common.banner.may_stop_with_parent")
            ));
            if ui.button(tr!("simple.notice.close")).clicked() {
                self.may_stop_with_parent = false;
            }
        });
    }

    /// Draws the content of the banner.
    pub(super) fn show(&mut self, ui: &mut egui::Ui) {
        let t = theme::current(ui.ctx());
        let level = theme::Level::Warn;
        let mut text = format!("{} {}", level.icon(), tr!("common.banner.collector_absent"));
        if let Some(ts) = self.facts.and_then(|f| f.last_record) {
            let time = format_local(ts, "%Y-%m-%d %H:%M");
            text = format!("{text} {}", tr!("common.banner.last_record", time = time));
        }
        let mut clicked = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(text).color(level.color(&t)));
            let starting = matches!(self.start, Start::Starting { .. });
            let label = if starting {
                tr!("common.banner.starting")
            } else {
                tr!("common.banner.start")
            };
            clicked = ui
                .add_enabled(
                    !starting,
                    egui::Button::new(format!("{} {label}", icons::PLAY)),
                )
                .clicked();
        });
        if let Start::Failed(e) = &self.start {
            let level = theme::Level::Crit;
            ui.label(
                RichText::new(format!("{} {}", level.icon(), e.text())).color(level.color(&t)),
            );
        }
        if self.may_stop_with_parent {
            ui.label(tr!("common.banner.may_stop_with_parent"));
        }
        if self.advice() == StartAdvice::Command {
            ui.label(tr!("common.banner.autostart_advice"));
        }
        if clicked {
            self.start_now(ui.ctx());
        }
    }
}

/// Runs `question` on a worker thread, which asks for a repaint once it has the answer.
fn ask<T: Send + 'static>(
    ctx: &egui::Context,
    question: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        // The interface may have stopped waiting for this answer.
        let _ = tx.send(question());
        ctx.request_repaint();
    });
    rx
}
