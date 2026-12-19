//! "By incident" view of the Problems tab: the alerts of the last day grouped into incidents
//! (local statistics, see `kernelpulse_core::insights::incidents`). The history is read and
//! grouped on a worker thread, never in a frame; the list is redrawn from what it returned.

use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};

use super::local_time::format_local;
use super::theme::{self, Level};
use crate::tr;
use kernelpulse_core::analyzer::Severity;
use kernelpulse_core::history::store::{IncidentData, Store, StoredAnomaly};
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

type Answer = Result<IncidentData, String>;

/// State of the "By incident" view: the choice, and the last reading of the history.
#[derive(Default)]
pub struct IncidentsUi {
    by_incident: bool,
    read: Option<(Instant, IncidentData)>,
    error: Option<String>,
    pending: Option<Receiver<Answer>>,
}

impl IncidentsUi {
    fn poll(&mut self) {
        let Some(rx) = &self.pending else { return };
        match rx.try_recv() {
            Ok(Ok(data)) => self.read = Some((Instant::now(), data)),
            Ok(Err(e)) => self.error = Some(e),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => self.error = Some(String::new()),
        }
        self.pending = None;
    }

    /// Starts a reading when there is none and the last one is old.
    fn refresh(&mut self, ctx: &egui::Context, db_path: &Path) {
        let fresh = self
            .read
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() < REFRESH);
        if fresh || self.pending.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let (ctx, db_path) = (ctx.clone(), db_path.to_path_buf());
        std::thread::spawn(move || {
            let _ = tx.send(read(&db_path));
            ctx.request_repaint();
        });
        self.pending = Some(rx);
    }
}

fn read(db_path: &Path) -> Answer {
    let now = now_ts();
    let store = Store::open_read_only(db_path).map_err(|e| format!("{e:#}"))?;
    store
        .incident_data((now - PERIOD_SECS, now), MAX_ALERTS)
        .map_err(|e| format!("{e:#}"))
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

/// The alerts an incident groups, newest first. The ones of programs the incident does not list
/// (it lists ten at most) are not found: the caller says how many are missing.
fn alerts_of<'a>(data: &'a IncidentData, i: &Incident) -> Vec<&'a StoredAnomaly> {
    data.anomalies
        .iter()
        .filter(|a| a.ts >= i.from && a.ts <= i.to && i.programs.contains(&a.name))
        .collect()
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
    let kept = IncidentData {
        anomalies: data
            .anomalies
            .iter()
            .filter(|a| show_info || severity_of(&a.severity) != Severity::Info)
            .cloned()
            .collect(),
        parents: data.parents.clone(),
    };
    let incidents = kept.incidents(DEFAULT_GAP_SECS);
    if incidents.is_empty() {
        ui.label(tr!("insights.incidents.none"));
        return;
    }
    ui.label(RichText::new(counter_text(kept.anomalies.len(), incidents.len())).strong());
    ui.label(RichText::new(tr!("insights.incidents.period")).weak());
    if incidents.len() > MAX_SHOWN {
        ui.label(tr!("insights.incidents.truncated", n = MAX_SHOWN));
    }
    let t = theme::current(ui.ctx());
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Newest first: the grouping gives the oldest first.
            for (n, i) in incidents.iter().rev().take(MAX_SHOWN).enumerate() {
                let alerts = alerts_of(&kept, i);
                let header =
                    RichText::new(header_text(i)).color(level_of(i.max_severity).color(&t));
                egui::CollapsingHeader::new(header)
                    .id_salt(("incident", n, i.from.to_bits()))
                    .show(ui, |ui| {
                        for a in &alerts {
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
