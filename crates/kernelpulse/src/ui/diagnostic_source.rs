//! Feeds the Diagnostic tab.
//!
//! What has to be read from the machine (hardware, platform, database) is read on a worker
//! thread, when the tab is opened and when the user asks for it, and shown with the date of the
//! reading. The activity and the state of the collector are already in memory: they are taken
//! from the running samples on every frame.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use eframe::egui;

use super::diagnostic_view::{self, DbInfo, DiagnosticInput, DiagnosticUi, NotifyInfo, Unread};
use super::live::{FallbackReason, Shared, SourceMode};
use super::{App, icons, theme};
use crate::tr;
use kernelpulse_core::diag::Inventory;
use kernelpulse_core::diag::capabilities::{CollectorState, PlatformEnv, capabilities};
use kernelpulse_core::diag::inventory::inventory;
use kernelpulse_core::diag::platform_env::read_platform_env;
use kernelpulse_core::model::now_ts;

/// How long a frame waits before looking again at a running reading.
const JOB_POLL: Duration = Duration::from_millis(100);
/// A reading that takes longer has failed: a driver or a disk does not answer.
pub const READING_TIMEOUT: Duration = Duration::from_secs(20);
/// A thread that hangs cannot be stopped: no reading starts while this many are left behind.
const MAX_ABANDONED: usize = 2;

/// What is read from the machine.
#[derive(Debug, Clone)]
pub struct MachineFacts {
    pub inventory: Inventory,
    pub platform: PlatformEnv,
    pub db: DbInfo,
    pub notify: NotifyInfo,
    /// When the reading ended (Unix seconds).
    pub read_at: f64,
}

/// Reads the machine and the database at the given path (tests inject their own).
pub type FactsReader = Arc<dyn Fn(&Path) -> MachineFacts + Send + Sync>;

/// The real reader. Slow (graphics driver, registry, disk): worker thread only.
pub fn read_machine(db_path: &Path) -> MachineFacts {
    let inventory = inventory();
    let platform = read_platform_env(inventory.gpu.is_some());
    MachineFacts {
        platform,
        inventory,
        db: diagnostic_view::read_db_info(db_path),
        notify: diagnostic_view::read_notify_info(db_path),
        read_at: now_ts(),
    }
}

/// With the display `paused`, `shared.status` is frozen: whether the history is written is then
/// not told, rather than told from a state that is no longer the present one.
fn collector_state(shared: &Shared, paused: bool) -> CollectorState {
    match shared.mode {
        SourceMode::Connecting => CollectorState::Searching,
        SourceMode::Collector => match &shared.status {
            None => CollectorState::Connected,
            Some(_) if paused => CollectorState::Connected,
            Some(s) if s.store_error.is_some() => CollectorState::WriteFailed,
            Some(_) => CollectorState::Recording,
        },
        SourceMode::InProcess(FallbackReason::VersionMismatch) => CollectorState::OtherVersion,
        SourceMode::InProcess(FallbackReason::PeerRejected) => CollectorState::Refused,
        SourceMode::InProcess(FallbackReason::NoCollector) | SourceMode::Fixed => {
            CollectorState::Absent
        }
    }
}

/// The content of the screen: the last reading of the machine (or why there is none), and the
/// samples in `shared`, which are the current ones unless the display is `paused`.
pub fn build_input(
    facts: Result<&MachineFacts, Unread>,
    shared: &Shared,
    paused: bool,
    now: f64,
) -> DiagnosticInput {
    let (read_at, inventory, caps, db, notify) = match facts {
        Ok(facts) => (
            Ok(facts.read_at),
            facts.inventory.clone(),
            capabilities(&PlatformEnv {
                collector: collector_state(shared, paused),
                ..facts.platform
            }),
            facts.db.clone(),
            facts.notify.clone(),
        ),
        Err(unread) => (
            Err(unread),
            Inventory::default(),
            Vec::new(),
            DbInfo::default(),
            NotifyInfo::default(),
        ),
    };
    DiagnosticInput {
        inventory,
        system: shared.snapshot.system.clone(),
        capabilities: caps,
        source: shared.mode,
        status: shared.status.clone(),
        db,
        notify,
        read_at,
        paused,
        now,
    }
}

/// A reading on its worker thread.
struct Job {
    answer: Receiver<MachineFacts>,
    started: Instant,
}

/// State of the Diagnostic tab: the screen, and the reading of the machine.
pub struct DiagnosticTab {
    pub view: DiagnosticUi,
    /// `None` reads nothing: the machine is then shown as unread.
    reader: Option<FactsReader>,
    timeout: Duration,
    facts: Option<MachineFacts>,
    job: Option<Job>,
    /// Readings that did not end in time. Their answer is taken if it comes after all.
    abandoned: Vec<Receiver<MachineFacts>>,
    /// The last reading gave nothing.
    failed: bool,
    /// Frame in which the tab was last drawn: a gap means it was left and opened again.
    last_shown_frame: Option<u64>,
}

impl Default for DiagnosticTab {
    fn default() -> Self {
        Self {
            view: DiagnosticUi::default(),
            reader: None,
            timeout: READING_TIMEOUT,
            facts: None,
            job: None,
            abandoned: Vec::new(),
            failed: false,
            last_shown_frame: None,
        }
    }
}

impl DiagnosticTab {
    /// Says how the machine is read.
    pub fn set_reader(&mut self, reader: FactsReader) {
        self.reader = Some(reader);
    }

    /// Replaces [`READING_TIMEOUT`] (tests do not wait that long).
    pub fn set_reading_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout;
    }

    /// Too many readings hang to start another one.
    fn blocked(&self) -> bool {
        self.abandoned.len() >= MAX_ABANDONED
    }

    /// Starts a reading, unless one runs or too many hang.
    fn start_reading(&mut self, ctx: &egui::Context, db_path: &Path) {
        if self.job.is_some() || self.blocked() {
            return;
        }
        let Some(reader) = self.reader.clone() else {
            self.failed = true;
            return;
        };
        let (path, ctx) = (db_path.to_path_buf(), ctx.clone());
        let (tx, answer) = channel();
        let spawned = std::thread::Builder::new()
            .name("diagnostic".into())
            .spawn(move || {
                let _ = tx.send(reader(&path));
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => {
                self.job = Some(Job {
                    answer,
                    started: Instant::now(),
                });
            }
            Err(e) => {
                log::warn!("cannot read the machine for the diagnostic: {e}");
                self.failed = true;
            }
        }
    }

    /// Collects the answers that arrived, and gives up on a reading that takes too long.
    fn poll(&mut self) {
        // Several may answer at once: the one that was read last is the one to keep, whatever
        // the order in which the readings were started.
        let mut late: Option<MachineFacts> = None;
        self.abandoned.retain(|answer| match answer.try_recv() {
            Ok(facts) => {
                if late
                    .as_ref()
                    .is_none_or(|kept| kept.read_at < facts.read_at)
                {
                    late = Some(facts);
                }
                false
            }
            Err(e) => e == TryRecvError::Empty,
        });
        if let Some(facts) = late
            && self
                .facts
                .as_ref()
                .is_none_or(|known| known.read_at < facts.read_at)
        {
            self.accept(facts);
        }
        let Some(job) = self.job.take() else { return };
        match job.answer.try_recv() {
            Ok(facts) => self.accept(facts),
            Err(TryRecvError::Empty) if job.started.elapsed() < self.timeout => {
                self.job = Some(job);
            }
            Err(TryRecvError::Empty) => {
                log::warn!("the reading of the machine for the diagnostic does not end");
                self.abandoned.push(job.answer);
                self.failed = true;
            }
            Err(TryRecvError::Disconnected) => self.failed = true,
        }
    }

    fn accept(&mut self, facts: MachineFacts) {
        self.facts = Some(facts);
        self.failed = false;
    }

    /// The last reading, which stays when a later one fails.
    fn facts(&self) -> Result<&MachineFacts, Unread> {
        self.facts.as_ref().ok_or(if self.job.is_some() {
            Unread::Running
        } else {
            Unread::Failed
        })
    }
}

/// Draws the Diagnostic tab.
pub fn show(app: &mut App, ui: &mut egui::Ui) {
    egui::CentralPanel::default().show(ui, |ui| content(app, ui));
}

fn content(app: &mut App, ui: &mut egui::Ui) {
    let tab = &mut app.diagnostic;
    let frame = ui.ctx().cumulative_frame_nr();
    let opened = tab.last_shown_frame.is_none_or(|last| frame > last + 1);
    tab.last_shown_frame = Some(frame);
    tab.poll();
    if opened {
        tab.start_reading(ui.ctx(), &app.db_path);
    }
    ui.horizontal(|ui| {
        let label = format!("{} {}", icons::ARROWS_CLOCKWISE, tr!("diagnostic.refresh"));
        let can_read = tab.job.is_none() && !tab.blocked();
        if ui.add_enabled(can_read, egui::Button::new(label)).clicked() {
            tab.start_reading(ui.ctx(), &app.db_path);
        }
        if tab.job.is_some() {
            ui.label(tr!("diagnostic.reading"));
        } else if tab.blocked() {
            diagnostic_view::level_line(ui, theme::Level::Crit, tr!("diagnostic.read_blocked"));
        } else if tab.failed {
            diagnostic_view::level_line(ui, theme::Level::Crit, tr!("diagnostic.read_failed"));
        }
    });
    if tab.job.is_some() {
        ui.ctx().request_repaint_after(JOB_POLL);
    }
    let paused = app.collector.paused.load(Ordering::Relaxed);
    let Ok((input, link)) = app.collector.shared.lock().map(|shared| {
        (
            build_input(tab.facts(), &shared, paused, now_ts()),
            shared.link.clone(),
        )
    }) else {
        return;
    };
    tab.view.jobs.use_link(link.as_ref());
    let Ok(settings) = app.settings.read() else {
        return;
    };
    diagnostic_view::show(ui, &mut tab.view, &input, &settings);
}
