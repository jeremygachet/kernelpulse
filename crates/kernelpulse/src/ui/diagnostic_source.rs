//! Feeds the Diagnostic tab.
//!
//! What has to be read from the machine (hardware, platform, database) is read on a worker
//! thread, when the tab is opened and when the user asks for it, and shown with the date of the
//! reading. The activity and the state of the collector are already in memory: they are taken
//! from the running samples on every frame.

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use eframe::egui;

use super::diagnostic_view::{self, DbInfo, DiagnosticInput, DiagnosticUi, NotifyInfo};
use super::live::{FallbackReason, Shared, SourceMode};
use super::{App, icons, theme};
use crate::tr;
use kernelpulse_core::diag::Inventory;
use kernelpulse_core::diag::capabilities::{PlatformEnv, capabilities};
use kernelpulse_core::diag::inventory::inventory;
use kernelpulse_core::diag::platform_env::read_platform_env;
use kernelpulse_core::model::now_ts;

/// How long a frame waits before looking again at a running reading.
const JOB_POLL: Duration = Duration::from_millis(100);

/// What is read from the machine. The default is a machine nothing is known about.
#[derive(Debug, Clone, Default)]
pub struct MachineFacts {
    pub inventory: Inventory,
    /// `None` when the platform could not be read.
    pub platform: Option<PlatformEnv>,
    pub db: DbInfo,
    pub notify: NotifyInfo,
    /// When the reading ended (Unix seconds), `None` when it did not.
    pub read_at: Option<f64>,
}

/// Reads the machine and the database at the given path (tests inject their own).
pub type FactsReader = Arc<dyn Fn(&Path) -> MachineFacts + Send + Sync>;

/// The real reader. Slow (graphics driver, registry, disk): worker thread only.
pub fn read_machine(db_path: &Path) -> MachineFacts {
    let inventory = inventory();
    let platform = read_platform_env(inventory.gpu.is_some());
    MachineFacts {
        platform: Some(platform),
        inventory,
        db: diagnostic_view::read_db_info(db_path),
        notify: diagnostic_view::read_notify_info(db_path),
        read_at: Some(now_ts()),
    }
}

/// The content of the screen: the last reading of the machine, and the live state in `shared`.
pub fn build_input(facts: &MachineFacts, shared: &Shared, now: f64) -> DiagnosticInput {
    let collector_running = matches!(
        shared.mode,
        // One of another version records the history too, it only cannot be talked to.
        SourceMode::Collector | SourceMode::InProcess(FallbackReason::VersionMismatch)
    );
    let mut caps = facts.platform.map_or_else(Vec::new, |env| {
        capabilities(&PlatformEnv {
            collector_running,
            ..env
        })
    });
    if shared.mode == SourceMode::Connecting {
        // Not known yet, so not said to be stopped.
        caps.retain(|c| c.metric != "collector.history");
    }
    DiagnosticInput {
        inventory: facts.inventory.clone(),
        system: shared.snapshot.system.clone(),
        capabilities: caps,
        source: shared.mode,
        status: shared.status.clone(),
        db: facts.db.clone(),
        notify: facts.notify.clone(),
        read_at: facts.read_at,
        now,
    }
}

/// State of the Diagnostic tab: the screen, and the reading of the machine.
pub struct DiagnosticTab {
    pub view: DiagnosticUi,
    reader: FactsReader,
    facts: Option<MachineFacts>,
    job: Option<Receiver<MachineFacts>>,
    /// The last reading stopped before its end.
    failed: bool,
    /// Frame in which the tab was last drawn: a gap means it was left and opened again.
    last_shown_frame: Option<u64>,
}

impl Default for DiagnosticTab {
    /// Reads nothing from the machine until [`DiagnosticTab::set_reader`] says how.
    fn default() -> Self {
        Self {
            view: DiagnosticUi::default(),
            reader: Arc::new(|_| MachineFacts::default()),
            facts: None,
            job: None,
            failed: false,
            last_shown_frame: None,
        }
    }
}

impl DiagnosticTab {
    /// Replaces how the machine is read.
    pub fn set_reader(&mut self, reader: FactsReader) {
        self.reader = reader;
    }

    fn start_reading(&mut self, ctx: &egui::Context, db_path: &Path) {
        let (reader, path, ctx) = (self.reader.clone(), db_path.to_path_buf(), ctx.clone());
        let (tx, rx) = channel();
        let spawned = std::thread::Builder::new()
            .name("diagnostic".into())
            .spawn(move || {
                let _ = tx.send(reader(&path));
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => self.job = Some(rx),
            Err(e) => {
                log::warn!("cannot read the machine for the diagnostic: {e}");
                self.reading_failed();
            }
        }
    }

    /// Collects the result of the reading, if it is done.
    fn poll(&mut self) {
        let Some(rx) = &self.job else { return };
        match rx.try_recv() {
            Ok(facts) => {
                self.facts = Some(facts);
                self.failed = false;
                self.job = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.job = None;
                self.reading_failed();
            }
        }
    }

    /// The last reading, if any, stays; without one the rest of the screen is shown anyway.
    fn reading_failed(&mut self) {
        self.failed = true;
        self.facts.get_or_insert_with(|| MachineFacts {
            db: DbInfo::unreadable(tr!("diagnostic.read_failed")),
            ..MachineFacts::default()
        });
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
    if opened && tab.job.is_none() {
        tab.start_reading(ui.ctx(), &app.db_path);
    }
    ui.horizontal(|ui| {
        let label = format!("{} {}", icons::ARROWS_CLOCKWISE, tr!("diagnostic.refresh"));
        if ui
            .add_enabled(tab.job.is_none(), egui::Button::new(label))
            .clicked()
        {
            tab.start_reading(ui.ctx(), &app.db_path);
        }
        if tab.job.is_some() {
            ui.label(tr!("diagnostic.reading"));
        } else if tab.failed {
            diagnostic_view::level_line(ui, theme::Level::Crit, tr!("diagnostic.read_failed"));
        }
    });
    if tab.job.is_some() {
        ui.ctx().request_repaint_after(JOB_POLL);
    }
    let Some(facts) = &tab.facts else { return };
    let Ok(input) = app
        .collector
        .shared
        .lock()
        .map(|shared| build_input(facts, &shared, now_ts()))
    else {
        return;
    };
    let Ok(settings) = app.settings.read() else {
        return;
    };
    diagnostic_view::show(ui, &mut tab.view, &input, &settings);
}
