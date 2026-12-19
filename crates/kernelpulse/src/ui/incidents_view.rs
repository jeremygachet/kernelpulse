//! "By incident" view of the Problems tab: the alerts of the last day grouped into incidents
//! (local statistics, see `kernelpulse_core::insights::incidents`). The history is read and
//! grouped on a worker thread, never in a frame: it returns the two lists the chip of the tab
//! switches between, and a frame only draws the one that is chosen.

use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};

use super::local_time::format_local;
use super::theme::{self, Level};
use crate::tr;
use kernelpulse_core::analyzer::Severity;
use kernelpulse_core::history::store::{IncidentList, Store, StoredAnomaly};
use kernelpulse_core::insights::Incident;
use kernelpulse_core::insights::incidents::{DEFAULT_GAP_SECS, kind_of, severity_of};
use kernelpulse_core::model::now_ts;

/// Length of the period the incidents are built from (s).
const PERIOD_SECS: f64 = 86_400.0;
/// Alerts read at most; a day of a machine in a restart loop stays well under it.
const MAX_ALERTS: usize = 5_000;
/// Incidents drawn at most (the newest): the list is not virtualised.
const MAX_SHOWN: usize = 200;
/// What was read is read again after this long while the view is open.
const REFRESH: Duration = Duration::from_secs(30);

/// What a reading gives: the incidents with and without the information alerts.
struct Lists {
    with_info: IncidentList,
    without_info: IncidentList,
}

type Answer = Result<Lists, String>;

/// State of the "By incident" view: the choice, and the last reading of the history.
#[derive(Default)]
pub struct IncidentsUi {
    by_incident: bool,
    read: Option<(Instant, Lists)>,
    /// When the last reading started, whether it worked or not: a failure waits `REFRESH` too.
    last_try: Option<Instant>,
    error: Option<String>,
    pending: Option<Receiver<Answer>>,
}

impl IncidentsUi {
    fn poll(&mut self) {
        let Some(rx) = &self.pending else { return };
        match rx.try_recv() {
            Ok(Ok(data)) => {
                self.read = Some((Instant::now(), data));
                self.error = None;
            }
            Ok(Err(e)) => self.error = Some(e),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => self.error = Some(String::new()),
        }
        self.pending = None;
    }

    /// Starts a reading when there is none and the last one is old.
    fn refresh(&mut self, ctx: &egui::Context, db_path: &Path) {
        if !reading_due(self.last_try, self.pending.is_some(), Instant::now()) {
            return;
        }
        self.last_try = Some(Instant::now());
        let (tx, rx) = channel();
        let (ctx, db_path) = (ctx.clone(), db_path.to_path_buf());
        std::thread::spawn(move || {
            let _ = tx.send(read(&db_path));
            ctx.request_repaint();
        });
        self.pending = Some(rx);
    }
}

/// Whether a reading starts now: none in flight, and the last try (good or failed) is old.
fn reading_due(last_try: Option<Instant>, pending: bool, now: Instant) -> bool {
    !pending && last_try.is_none_or(|at| now.duration_since(at) >= REFRESH)
}

fn read(db_path: &Path) -> Answer {
    let now = now_ts();
    let store = Store::open_read_only(db_path).map_err(|e| format!("{e:#}"))?;
    let data = store
        .incident_data((now - PERIOD_SECS, now), MAX_ALERTS)
        .map_err(|e| format!("{e:#}"))?;
    Ok(Lists {
        with_info: data.list(true, DEFAULT_GAP_SECS, MAX_SHOWN),
        without_info: data.list(false, DEFAULT_GAP_SECS, MAX_SHOWN),
    })
}

/// The choice between the two groupings, drawn above the list. Returns whether the incidents are
/// the ones to show: never when the local analysis is switched off.
pub fn grouping_toggle(ui: &mut egui::Ui, state: &mut IncidentsUi, enabled: bool) -> bool {
    if !enabled {
        return false;
    }
    ui.horizontal(|ui| {
        let by_program = !state.by_incident;
        if ui
            .selectable_label(by_program, tr!("insights.incidents.by_program"))
            .clicked()
        {
            state.by_incident = false;
        }
        if ui
            .selectable_label(state.by_incident, tr!("insights.incidents.by_incident"))
            .clicked()
        {
            state.by_incident = true;
        }
    });
    state.by_incident
}

/// "N alerts in M incidents", with the singular forms.
fn counter_text(alerts: usize, incidents: usize) -> String {
    match (alerts, incidents) {
        (1, _) => tr!("insights.incidents.count.one").to_string(),
        (_, 1) => tr!("insights.incidents.count.one_incident", alerts = alerts),
        _ => tr!(
            "insights.incidents.count",
            alerts = alerts,
            incidents = incidents
        ),
    }
}

fn alerts_text(n: usize) -> String {
    if n == 1 {
        tr!("insights.incident.alerts.one").to_string()
    } else {
        tr!("insights.incident.alerts.many", n = n)
    }
}

fn level_of(severity: Severity) -> Level {
    Level::from(severity)
}

/// The line of an incident: when, who, what, how many; the severity and the cause in words.
fn header_text(i: &Incident) -> String {
    let when = format!(
        "{} - {}",
        format_local(i.from, "%d/%m %H:%M"),
        format_local(i.to, "%H:%M")
    );
    let programs = i.programs.join(", ");
    let kinds = i
        .kinds
        .iter()
        .map(|k| tr!(k.label_key()))
        .collect::<Vec<_>>()
        .join(", ");
    let mut text = format!(
        "{when} - {} - {programs} - {kinds} - {}",
        tr!(i.max_severity.label_key()),
        alerts_text(i.alerts)
    );
    if let Some(parent) = i.restarting_parent() {
        text.push_str(" - ");
        text.push_str(&tr!("insights.incident.cause", parent = parent));
    }
    text
}

/// Draws the incidents of the last day. `show_info` is the choice of the "info alerts" chip of
/// the tab: information alerts are left out of the grouping unless it is on.
pub fn show_incidents(ui: &mut egui::Ui, state: &mut IncidentsUi, db_path: &Path, show_info: bool) {
    state.poll();
    state.refresh(ui.ctx(), db_path);
    ui.ctx().request_repaint_after(REFRESH);
    let Some((_, data)) = &state.read else {
        let text = match &state.error {
            Some(e) => RichText::new(tr!("insights.incidents.error", error = e)),
            None => RichText::new(tr!("insights.incidents.loading")).weak(),
        };
        ui.label(text);
        return;
    };
    let list = if show_info {
        &data.with_info
    } else {
        &data.without_info
    };
    if list.total == 0 {
        ui.label(tr!("insights.incidents.none"));
        return;
    }
    ui.label(RichText::new(counter_text(list.alerts, list.total)).strong());
    ui.label(RichText::new(tr!("insights.incidents.period")).weak());
    if list.total > MAX_SHOWN {
        ui.label(tr!("insights.incidents.truncated", n = MAX_SHOWN));
    }
    let t = theme::current(ui.ctx());
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (n, listed) in list.shown.iter().enumerate() {
                let (i, alerts) = (&listed.incident, &listed.alerts);
                let header =
                    RichText::new(header_text(i)).color(level_of(i.max_severity).color(&t));
                egui::CollapsingHeader::new(header)
                    .id_salt(("incident", n, i.from.to_bits()))
                    .show(ui, |ui| {
                        for a in alerts {
                            ui.label(alert_line(a));
                        }
                        let missing = i.alerts.saturating_sub(alerts.len());
                        if missing > 0 {
                            ui.label(
                                RichText::new(tr!("insights.incident.not_listed", n = missing))
                                    .weak(),
                            );
                        }
                    });
            }
        });
}

fn alert_line(a: &StoredAnomaly) -> String {
    format!(
        "{} - {} - {} - {}",
        format_local(a.ts, "%H:%M:%S"),
        kind_of(&a.kind).map_or_else(|| a.kind.clone(), |k| tr!(k.label_key()).to_string()),
        a.name,
        tr!(severity_of(&a.severity).label_key())
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_reading_is_not_retried_before_the_refresh_delay() {
        let t0 = Instant::now();
        // never tried: read now
        assert!(reading_due(None, false, t0));
        // tried (and failed, so nothing was stored) a moment ago: wait
        assert!(!reading_due(Some(t0), false, t0 + Duration::from_secs(1)));
        // the delay is over: try again
        assert!(reading_due(Some(t0), false, t0 + REFRESH));
        // a reading in flight is never doubled
        assert!(!reading_due(None, true, t0));
    }
}
