//! Icons of the camera, the microphone and the location next to an application that uses them, or
//! did in the last day. They say that an access took place, never that it was wrong; nothing is
//! shown, and nothing is claimed, when the system keeps no such record.

use eframe::egui::{self, RichText};

use super::super::{icons, local_time, theme};
use super::app_list::{AppRow, name_label};
use crate::tr;
use kernelpulse_core::access::access_of;
use kernelpulse_core::model::{AccessKind, AppAccess};

/// An access older than this is left out of the list (seconds).
const RECENT_SECS: f64 = 24.0 * 3600.0;

/// The last use of one device by an application.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RowAccess {
    pub kind: AccessKind,
    pub in_use: bool,
    /// Unix seconds: the end of the last access, or its start while it lasts or when its end is
    /// not known.
    pub ts: Option<f64>,
    /// The access is over and the system does not tell since when.
    pub end_unknown: bool,
}

/// Fills in the accesses of `rows` at the time `now`, matched by the full path of every file the
/// program runs from.
pub fn fill(rows: &mut [AppRow], records: Option<&[AppAccess]>, now: f64) {
    let Some(records) = records.filter(|r| !r.is_empty()) else {
        return;
    };
    for row in rows {
        let mut found: Vec<RowAccess> = row
            .exes
            .iter()
            .flat_map(|exe| access_of(records, exe))
            .map(|a| RowAccess {
                kind: a.kind,
                in_use: a.in_use,
                ts: if a.in_use {
                    a.last_start
                } else {
                    a.last_stop.or(a.last_start)
                },
                end_unknown: !a.in_use && a.last_stop.is_none(),
            })
            .filter(|a| a.in_use || a.ts.is_some_and(|ts| now - ts < RECENT_SECS))
            .collect();
        // One icon per device: the access in progress, else the most recent one.
        found.sort_by(|a, b| {
            a.kind
                .cmp(&b.kind)
                .then(b.in_use.cmp(&a.in_use))
                .then(b.ts.unwrap_or(0.0).total_cmp(&a.ts.unwrap_or(0.0)))
        });
        found.dedup_by_key(|a| a.kind);
        row.accesses = found;
    }
}

/// Draws one icon per access: filled on a badge while it lasts, discreet afterwards.
pub fn show(ui: &mut egui::Ui, accesses: &[RowAccess]) {
    let t = theme::current(ui.ctx());
    for access in accesses {
        let (icon, device) = match access.kind {
            AccessKind::Camera => (icons::VIDEO_CAMERA, tr!("simple.access.camera")),
            AccessKind::Microphone => (icons::MICROPHONE, tr!("simple.access.microphone")),
            AccessKind::Location => (icons::MAP_PIN, tr!("simple.access.location")),
        };
        let time = access
            .ts
            .map(|ts| local_time::format_local(ts, "%d/%m %H:%M"));
        let text = match (access.in_use, time) {
            (true, Some(time)) => tr!("simple.access.in_use_since", device = device, time = time),
            (true, None) => tr!("simple.access.in_use", device = device),
            (false, Some(time)) if access.end_unknown => {
                tr!("simple.access.end_unknown", device = device, time = time)
            }
            (false, time) => tr!(
                "simple.access.last_used",
                device = device,
                time = time.unwrap_or_default()
            ),
        };
        let label = if access.in_use {
            let level = theme::Level::Info;
            egui::Frame::new()
                .fill(level.bg(&t))
                .corner_radius(theme::RADIUS_CONTROL)
                .inner_margin(egui::Margin::symmetric(4, 0))
                .show(ui, |ui| {
                    ui.add(egui::Label::new(icons::filled(icon).color(level.color(&t))).extend())
                })
                .inner
        } else {
            ui.add(egui::Label::new(RichText::new(icon).color(t.text_muted)).extend())
        };
        name_label(&label, &text);
        label.on_hover_text(text);
    }
}
