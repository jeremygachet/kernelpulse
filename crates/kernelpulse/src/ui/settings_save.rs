//! Writes the settings file, then tells the collector, on a worker thread: a slow disk or a
//! collector slow to answer never holds a frame, and the writes keep their order.

use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use eframe::egui;
use kernelpulse_core::config::Settings;
use kernelpulse_core::ipc::MaintenanceRunner;

/// Writes the settings: to the settings file in the application, elsewhere in tests.
pub type SettingsWriter = Arc<dyn Fn(&Settings) -> anyhow::Result<()> + Send + Sync>;

/// How long closing the window waits for a write under way.
const CLOSE_WAIT: Duration = Duration::from_secs(10);

/// A repaint slightly later rather than at once: it is enough to show the outcome, and it does
/// not count as an animation.
const REPAINT_DELAY: Duration = Duration::from_millis(10);

struct Job {
    seq: u64,
    settings: Settings,
    /// The collector to tell once the file holds the settings.
    tell: Option<Arc<dyn MaintenanceRunner>>,
    /// Says "Settings saved" once written.
    announce: bool,
    ctx: Option<egui::Context>,
}

/// What became of a write.
pub(super) enum Outcome {
    Saved { announce: bool },
    SaveFailed(String),
    TellFailed(String),
}

pub(super) struct SettingsSaver {
    write: SettingsWriter,
    /// Started with the first write.
    worker: Option<(Sender<Job>, Receiver<Outcome>)>,
    sent: u64,
    /// The last job whose write is over, whatever its result.
    written: Arc<(Mutex<u64>, Condvar)>,
    ctx: Option<egui::Context>,
    /// The last write failed: the settings page says so until a write succeeds.
    pub(super) failed: bool,
}

impl SettingsSaver {
    pub(super) fn new(write: SettingsWriter) -> Self {
        Self {
            write,
            worker: None,
            sent: 0,
            written: Arc::default(),
            ctx: None,
            failed: false,
        }
    }

    /// Writes `settings` after the writes asked before, then tells `tell`. Settings asked while a
    /// write is under way replace each other: only the last ones are written.
    pub(super) fn save(
        &mut self,
        settings: Settings,
        tell: Option<Arc<dyn MaintenanceRunner>>,
        announce: bool,
    ) {
        self.sent += 1;
        let job = Job {
            seq: self.sent,
            settings,
            tell,
            announce,
            ctx: self.ctx.clone(),
        };
        let (jobs, _) = self.worker.get_or_insert_with(|| {
            let (jobs, rx) = channel();
            let (tx, outcomes) = channel();
            let write = self.write.clone();
            let written = self.written.clone();
            std::thread::spawn(move || run(&*write, &rx, &tx, &written));
            (jobs, outcomes)
        });
        if jobs.send(job).is_err() {
            // The worker is gone: nothing more can be written.
            self.failed = true;
        }
    }

    /// The outcomes since the last call, oldest first. `ctx` is repainted when the next ones
    /// come.
    pub(super) fn poll(&mut self, ctx: &egui::Context) -> Vec<Outcome> {
        if self.ctx.is_none() {
            self.ctx = Some(ctx.clone());
        }
        let Some((_, outcomes)) = &self.worker else {
            return Vec::new();
        };
        let mut done = Vec::new();
        loop {
            match outcomes.try_recv() {
                Ok(outcome) => {
                    match outcome {
                        Outcome::Saved { .. } => self.failed = false,
                        Outcome::SaveFailed(_) => self.failed = true,
                        Outcome::TellFailed(_) => {}
                    }
                    done.push(outcome);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if !done.is_empty() || *lock(&self.written) < self.sent {
                        self.failed = true;
                    }
                    break;
                }
            }
        }
        done
    }
}

fn lock(written: &(Mutex<u64>, Condvar)) -> std::sync::MutexGuard<'_, u64> {
    written.0.lock().unwrap_or_else(|e| e.into_inner())
}

impl Drop for SettingsSaver {
    /// A change made just before the window closes is still written.
    fn drop(&mut self) {
        // Without its jobs the worker stops after the last one.
        self.worker = None;
        let sent = self.sent;
        let _ = self
            .written
            .1
            .wait_timeout_while(lock(&self.written), CLOSE_WAIT, |done| *done < sent);
    }
}

fn run(
    write: &(dyn Fn(&Settings) -> anyhow::Result<()> + Send + Sync),
    jobs: &Receiver<Job>,
    outcomes: &Sender<Outcome>,
    written: &(Mutex<u64>, Condvar),
) {
    // The collector of a change whose write failed is told with the next write.
    let mut untold: Option<Arc<dyn MaintenanceRunner>> = None;
    while let Ok(mut job) = jobs.recv() {
        while let Ok(next) = jobs.try_recv() {
            job = Job {
                tell: next.tell.or(job.tell),
                announce: next.announce || job.announce,
                ctx: next.ctx.or(job.ctx),
                ..next
            };
        }
        let tell = job.tell.or_else(|| untold.take());
        let saved = write(&job.settings);
        *lock(written) = job.seq;
        written.1.notify_all();
        let repaint = || {
            if let Some(ctx) = &job.ctx {
                ctx.request_repaint_after(REPAINT_DELAY);
            }
        };
        if let Err(e) = saved {
            untold = tell;
            let _ = outcomes.send(Outcome::SaveFailed(format!("{e:#}")));
            repaint();
            continue;
        }
        let _ = outcomes.send(Outcome::Saved {
            announce: job.announce,
        });
        repaint();
        if let Some(collector) = tell
            && let Err(e) = collector.reload_settings()
        {
            let _ = outcomes.send(Outcome::TellFailed(format!("{e:#}")));
            repaint();
        }
    }
}
