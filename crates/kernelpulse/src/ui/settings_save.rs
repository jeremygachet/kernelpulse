//! Writes the settings file, then tells the collector, off the frame: a slow disk or a collector
//! slow to answer never holds a frame. Two threads: one writes, in order, and never waits for
//! the collector; the other tells it, and a request made while it is busy is replaced by the
//! newer one.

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

/// How long closing the window then waits for the collector to be told: a collector that does
/// not answer soon will read the file when it starts again.
const TELL_WAIT: Duration = Duration::from_secs(1);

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

/// What the two threads have done, for the window that closes.
#[derive(Default)]
struct Progress {
    /// The last job whose write is over, whatever its result.
    written: u64,
    /// The collector told to read the file again, and the ones that were told or given up.
    asked: u64,
    told: u64,
}

type Shared = Arc<(Mutex<Progress>, Condvar)>;

/// A collector to tell, once the file holds the settings.
struct Tell {
    collector: Arc<dyn MaintenanceRunner>,
    ctx: Option<egui::Context>,
}

pub(super) struct SettingsSaver {
    write: SettingsWriter,
    /// Started with the first write.
    worker: Option<(Sender<Job>, Receiver<Outcome>)>,
    sent: u64,
    progress: Shared,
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
            progress: Arc::default(),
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
            let progress = self.progress.clone();
            std::thread::spawn(move || run(&*write, &rx, &tx, &progress));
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
                    if !done.is_empty() || lock(&self.progress).written < self.sent {
                        self.failed = true;
                    }
                    break;
                }
            }
        }
        done
    }
}

fn lock(progress: &(Mutex<Progress>, Condvar)) -> std::sync::MutexGuard<'_, Progress> {
    progress.0.lock().unwrap_or_else(|e| e.into_inner())
}

impl Drop for SettingsSaver {
    /// A change made just before the window closes is still written, and the collector is told
    /// if it answers within a second. Past that it reads the file when it starts again.
    fn drop(&mut self) {
        // Without its jobs the worker stops after the last one.
        self.worker = None;
        let sent = self.sent;
        let (_, changed) = &*self.progress;
        let guard = changed
            .wait_timeout_while(lock(&self.progress), CLOSE_WAIT, |p| p.written < sent)
            .unwrap_or_else(|e| e.into_inner())
            .0;
        let _ = changed.wait_timeout_while(guard, TELL_WAIT, |p| p.told < p.asked);
    }
}

fn run(
    write: &(dyn Fn(&Settings) -> anyhow::Result<()> + Send + Sync),
    jobs: &Receiver<Job>,
    outcomes: &Sender<Outcome>,
    progress: &Shared,
) {
    let (tells, requests) = channel();
    {
        let outcomes = outcomes.clone();
        let progress = progress.clone();
        std::thread::spawn(move || tell_collector(&requests, &outcomes, &progress));
    }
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
        let repaint = || {
            if let Some(ctx) = &job.ctx {
                ctx.request_repaint_after(REPAINT_DELAY);
            }
        };
        match saved {
            Err(e) => {
                untold = tell;
                let _ = outcomes.send(Outcome::SaveFailed(format!("{e:#}")));
            }
            Ok(()) => {
                let _ = outcomes.send(Outcome::Saved {
                    announce: job.announce,
                });
                if let Some(collector) = tell {
                    // Counted before the write is, so that a closing window sees it.
                    lock(progress).asked += 1;
                    let _ = tells.send(Tell {
                        collector,
                        ctx: job.ctx.clone(),
                    });
                }
            }
        }
        lock(progress).written = job.seq;
        progress.1.notify_all();
        repaint();
    }
}

/// Tells the collector, one request at a time: the ones that came while it was busy are
/// replaced by the last, which makes it read the file as it is now.
fn tell_collector(requests: &Receiver<Tell>, outcomes: &Sender<Outcome>, progress: &Shared) {
    while let Ok(mut tell) = requests.recv() {
        let mut taken = 1;
        while let Ok(next) = requests.try_recv() {
            tell = next;
            taken += 1;
        }
        // A panic is a collector that could not be told: this thread must go on, or no one is
        // told again and every close waits for it.
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            tell.collector.reload_settings()
        }))
        .unwrap_or_else(|_| Err(anyhow::anyhow!("the collector failed while it was told.")));
        lock(progress).told += taken;
        progress.1.notify_all();
        // A collector that was told has nothing to show: no frame for it.
        if let Err(e) = failed {
            let _ = outcomes.send(Outcome::TellFailed(format!("{e:#}")));
            if let Some(ctx) = &tell.ctx {
                ctx.request_repaint_after(REPAINT_DELAY);
            }
        }
    }
}
