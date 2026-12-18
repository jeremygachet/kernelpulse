//! Window "Events" of the simple mode: the recorded starts, stops and alerts of one program. The
//! history is read once, on a worker thread, when the window opens.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui::{self, RichText};

use super::super::{icons, local_time, theme};
use crate::i18n::tr_dynamic;
use crate::tr;
use kernelpulse_core::history::store::{Store, StoredAnomaly, StoredEvent};
use kernelpulse_core::model::{ProcEvent, ProcEventKind};

/// How far back the window looks.
const PERIOD_SECS: f64 = 7.0 * 86_400.0;
/// Most lines shown, newest first.
const MAX_LINES: usize = 200;
/// Height of a line.
const LINE_HEIGHT: f32 = 24.0;

/// What is shown on one line.
#[derive(Debug, Clone, PartialEq)]
enum What {
    Started,
    Stopped,
    /// Kind and message, as recorded.
    Alert(String, String),
}

type Lines = Vec<(f64, What)>;

/// The window, for the program it was opened on.
pub struct EventsWindow {
    /// Name the list shows the program with.
    title: String,
    /// What the interface saw itself: the last minutes are not written to the database yet.
    live: Lines,
    answer: Option<Receiver<Result<Lines, String>>>,
    lines: Result<Lines, String>,
}

impl EventsWindow {
    /// Opens the window on the program `name` (shown as `title`) and starts reading its history.
    pub fn open(
        ctx: &egui::Context,
        db_path: PathBuf,
        name: String,
        title: String,
        live: &[ProcEvent],
        now: f64,
    ) -> Self {
        let live = live
            .iter()
            .map(|e| {
                let what = match e.kind {
                    ProcEventKind::Started => What::Started,
                    ProcEventKind::Exited => What::Stopped,
                };
                (e.ts, what)
            })
            .collect();
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(read(&db_path, &name, now - PERIOD_SECS));
            ctx.request_repaint();
        });
        Self {
            title,
            live,
            answer: Some(rx),
            lines: Ok(Vec::new()),
        }
    }

    fn poll(&mut self) {
        let Some(rx) = &self.answer else { return };
        let read = match rx.try_recv() {
            Ok(read) => read,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(String::new()),
        };
        self.answer = None;
        self.lines = read.map(|stored| merge(stored, &self.live));
    }

    /// Draws the window; false once it is closed.
    pub fn show(&mut self, ctx: &egui::Context) -> bool {
        self.poll();
        let mut open = true;
        egui::Window::new(tr!("simple.events.title", name = &self.title))
            .id(egui::Id::unique("simple_events"))
            .open(&mut open)
            .collapsible(false)
            .default_size([520.0, 320.0])
            .show(ctx, |ui| {
                if self.answer.is_some() {
                    ui.label(tr!("simple.events.loading"));
                    return;
                }
                match &self.lines {
                    Err(e) => {
                        let level = theme::Level::Crit;
                        let text = tr!("history.open_error", error = e);
                        ui.label(
                            RichText::new(format!("{} {text}", level.icon()))
                                .color(level.color(&theme::current(ui.ctx()))),
                        );
                    }
                    Ok(lines) if lines.is_empty() => {
                        ui.label(tr!("simple.events.empty"));
                    }
                    Ok(lines) => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show_rows(ui, LINE_HEIGHT, lines.len(), |ui, range| {
                                for (ts, what) in &lines[range] {
                                    line(ui, *ts, what);
                                }
                            });
                    }
                }
            });
        open && !ctx.input(|i| i.key_pressed(egui::Key::Escape))
    }
}

fn line(ui: &mut egui::Ui, ts: f64, what: &What) {
    let (icon, word, detail) = match what {
        What::Started => (icons::PLAY, tr!("simple.events.started"), None),
        What::Stopped => (icons::STOP, tr!("simple.events.stopped"), None),
        What::Alert(kind, message) => (
            icons::WARNING,
            tr_dynamic(kind).unwrap_or(kind.as_str()),
            Some(message),
        ),
    };
    let time = local_time::format_local(ts, "%d/%m %H:%M:%S");
    ui.allocate_ui(egui::vec2(ui.available_width(), LINE_HEIGHT), |ui| {
        ui.horizontal_centered(|ui| {
            ui.monospace(time);
            ui.label(format!("{icon} {word}"));
            if let Some(message) = detail {
                ui.add(egui::Label::new(RichText::new(message).weak()).truncate());
            }
        });
    });
}

/// The recorded events of `name` since `since`. No database yet: nothing was recorded.
fn read(db_path: &Path, name: &str, since: f64) -> Result<Lines, String> {
    if !db_path.exists() {
        return Ok(Vec::new());
    }
    let read = || -> anyhow::Result<(Vec<StoredEvent>, Vec<StoredAnomaly>)> {
        let store = Store::open_read_only(db_path)?;
        Ok((
            store.events_for(name, since, MAX_LINES)?,
            store.anomalies_for(name, MAX_LINES)?,
        ))
    };
    let (events, anomalies) = read().map_err(|e| format!("{e:#}"))?;
    let events = events.into_iter().map(|e| {
        let started = e.kind == ProcEventKind::Started.as_str();
        (
            e.ts,
            if started {
                What::Started
            } else {
                What::Stopped
            },
        )
    });
    let anomalies = anomalies
        .into_iter()
        .filter(|a| a.ts >= since)
        .map(|a| (a.ts, What::Alert(a.kind, a.message)));
    Ok(events.chain(anomalies).collect())
}

/// The recorded lines and the ones seen since the last recorded start or stop, newest first.
fn merge(mut stored: Lines, live: &[(f64, What)]) -> Lines {
    let written = stored
        .iter()
        .filter(|(_, what)| !matches!(what, What::Alert(..)))
        .map(|(ts, _)| *ts)
        .fold(f64::NEG_INFINITY, f64::max);
    stored.extend(live.iter().filter(|(ts, _)| *ts > written).cloned());
    stored.sort_by(|a, b| b.0.total_cmp(&a.0));
    stored.truncate(MAX_LINES);
    stored
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_written_yet_is_added_once() {
        let alert = What::Alert("spike".into(), "text".into());
        let stored = vec![
            (10.0, What::Started),
            (20.0, What::Stopped),
            (35.0, alert.clone()),
        ];
        let live = [
            (20.0, What::Stopped),
            (30.0, What::Started),
            (40.0, What::Stopped),
        ];
        assert_eq!(
            merge(stored, &live),
            [
                (40.0, What::Stopped),
                (35.0, alert),
                (30.0, What::Started),
                (20.0, What::Stopped),
                (10.0, What::Started),
            ]
        );
    }
}
