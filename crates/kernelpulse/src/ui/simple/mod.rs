//! Owned by T31.
//!
//! Simple mode: the application view for non-expert users. A timeline, the list of the running
//! applications (one row per application), the card of the selected one, and the feed of the
//! alerts in plain language.

pub mod alerts_feed;
pub mod app_card;
pub mod app_list;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;

use super::timeline::{self, TimelineData, TimelineEnv, TimelineState};
use super::{App, PendingAction, Tab};
use crate::tr;
use alerts_feed::{AlertItem, FeedAction};
use app_card::CardAction;
use app_list::{AppRow, ROW_HEIGHT, build_rows};
use kernelpulse_core::actions::{Action, Scope};
use kernelpulse_core::analyzer::Severity;
use kernelpulse_core::config::Os;
use kernelpulse_core::diag::activity::idle_capability;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::identity::{self, AppIdentity, Signature};
use kernelpulse_core::lang::Lang;

/// Period shown by the timeline of the simple mode.
const TIMELINE_SECS: f64 = 3600.0;
/// Points per curve.
const TIMELINE_BUCKETS: usize = 240;
/// The timeline is reloaded from the history at most this often.
const TIMELINE_REFRESH: Duration = Duration::from_secs(30);
/// An identity is looked up again after this long (a signature check that failed is retried).
const IDENTITY_TTL: Duration = Duration::from_secs(60);
/// Width of the side panel (card and alert feed).
const SIDE_WIDTH: f32 = 360.0;

/// Where the identity of a program comes from: the system in the real application, a scripted
/// one in the tests.
pub trait IdentityProvider {
    fn identify(&self, exe: &Path, lang: Lang) -> AppIdentity;
}

/// The identities of the machine: signature, publisher, catalog description, icon.
pub struct SystemIdentity;

impl IdentityProvider for SystemIdentity {
    fn identify(&self, exe: &Path, lang: Lang) -> AppIdentity {
        identity::identify(exe, lang)
    }
}

/// What is known without reading anything: the name of the file, no publisher, no signature
/// check. The provider of an app that was not given another one (tests).
pub struct PlainIdentity;

impl IdentityProvider for PlainIdentity {
    fn identify(&self, exe: &Path, _lang: Lang) -> AppIdentity {
        let name = exe
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        plain_identity(&name)
    }
}

fn plain_identity(name: &str) -> AppIdentity {
    AppIdentity {
        display_name: name.to_string(),
        publisher: None,
        signature: Signature::Unknown,
        description: None,
        icon_key: None,
        package: None,
        impersonation: None,
    }
}

/// State of the simple mode kept between frames.
pub struct SimpleUi {
    /// Program (name) whose card is open.
    pub selected: Option<String>,
    pub timeline: TimelineState,
    data: TimelineData,
    loaded_at: Option<Instant>,
    store: Option<Store>,
    identities: HashMap<(String, Lang), (Instant, AppIdentity)>,
    /// Offset of the local time zone, for the clock labels of the timeline.
    pub utc_offset_secs: i32,
    /// Identities are looked up on the calling thread instead of a worker (tests only: it makes
    /// the first frame deterministic). The application always uses the worker.
    pub identity_lookup_inline: bool,
}

impl SimpleUi {
    pub fn new() -> Self {
        Self {
            selected: None,
            timeline: TimelineState::default(),
            data: TimelineData::default(),
            loaded_at: None,
            store: None,
            identities: HashMap::new(),
            utc_offset_secs: timeline::local_utc_offset_secs(),
            identity_lookup_inline: false,
        }
    }

    /// Forgets the identities looked up so far.
    pub fn clear_identities(&mut self) {
        self.identities.clear();
    }

    /// The period the timeline data was loaded for; `None` until a load happened.
    pub fn timeline_range(&self) -> Option<(f64, f64)> {
        self.loaded_at.map(|_| self.data.range)
    }

    /// Reads the curves again from the history when the last reading is old enough.
    pub fn refresh_timeline(&mut self, db_path: &Path, now: f64, mem_total: u64) {
        // Until the live source delivers its first sample the shared snapshot is the default
        // seed (clock 0, no RAM size): loading then would read 1970 and block the real load for
        // a whole refresh period.
        if now <= 0.0 || mem_total == 0 {
            return;
        }
        if self
            .loaded_at
            .is_some_and(|at| at.elapsed() < TIMELINE_REFRESH)
        {
            return;
        }
        self.loaded_at = Some(Instant::now());
        if self.store.is_none() {
            // The collector is the one that creates and writes the history: only read it.
            self.store = Store::open_read_only(db_path).ok();
        }
        let since = now - TIMELINE_SECS;
        self.data = match &self.store {
            // The idle periods are not recorded by lot 1: no band is drawn.
            Some(store) => {
                TimelineData::from_store(store, since, now, TIMELINE_BUCKETS, mem_total, &[])
            }
            None => TimelineData {
                range: (since, now),
                ..TimelineData::default()
            },
        };
    }
}

impl Default for SimpleUi {
    fn default() -> Self {
        Self::new()
    }
}

/// The identity of the program at `exe` (or named `name` when its path is unknown), kept for a
/// while: the system is not asked again at every frame.
fn identity_for(
    cache: &mut HashMap<(String, Lang), (Instant, AppIdentity)>,
    provider: &dyn IdentityProvider,
    name: &str,
    exe: Option<&str>,
    lang: Lang,
) -> AppIdentity {
    let Some(exe) = exe else {
        return plain_identity(name);
    };
    let key = (exe.to_string(), lang);
    if let Some((at, identity)) = cache.get(&key)
        && at.elapsed() < IDENTITY_TTL
    {
        return identity.clone();
    }
    let identity = provider.identify(Path::new(exe), lang);
    cache.insert(key, (Instant::now(), identity.clone()));
    identity
}

/// Draws the simple mode.
pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let lang = app.current_lang();
    let shared = app.collector.shared.clone();
    // Everything the screen shows is copied out, so that the lock is not held while drawing.
    let (rows, anomalies, now, mem_total) = {
        let Ok(g) = shared.lock() else { return };
        let rows = build_rows(&g.snapshot.processes, &g.snapshot.system);
        let mut anomalies: Vec<_> = g
            .analyzer
            .active
            .iter()
            .map(|a| {
                let exe = g
                    .history
                    .procs
                    .get(&a.pid)
                    .and_then(|s| s.exe.as_deref())
                    .filter(|_| a.pid != 0)
                    .map(PathBuf::from);
                (a.clone(), exe)
            })
            .collect();
        anomalies.sort_by(|a, b| {
            severity_rank(b.0.severity)
                .cmp(&severity_rank(a.0.severity))
                .then(a.0.since.total_cmp(&b.0.since))
        });
        (
            rows,
            anomalies,
            g.snapshot.system.ts,
            g.snapshot.system.mem_total,
        )
    };
    app.simple.refresh_timeline(&app.db_path, now, mem_total);

    let alerts: Vec<AlertItem> = anomalies
        .into_iter()
        .map(|(anomaly, exe)| {
            let verified = exe.as_ref().is_some_and(|e| {
                let identity = identity_for(
                    &mut app.simple.identities,
                    app.identity_provider.as_ref(),
                    &anomaly.name,
                    Some(&e.display().to_string()),
                    lang,
                );
                matches!(identity.signature, Signature::Verified { .. })
            });
            AlertItem {
                scan_hint: alerts_feed::needs_scan_hint(anomaly.kind, verified),
                anomaly,
                exe,
            }
        })
        .collect();

    let mut card_action = None;
    let mut feed_action = None;
    let selected_name = app.simple.selected.clone();
    let selected_row = selected_name
        .as_ref()
        .and_then(|name| rows.iter().find(|r| &r.name == name));
    egui::Panel::right("simple_side")
        .default_size(SIDE_WIDTH)
        .resizable(true)
        .show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                if let Some(row) = selected_row {
                    let identity = identity_for(
                        &mut app.simple.identities,
                        app.identity_provider.as_ref(),
                        &row.name,
                        row.exe.as_deref(),
                        lang,
                    );
                    card_action =
                        app_card::show(ui, row, &identity, lang).map(|a| (a, row.clone()));
                    ui.separator();
                }
                feed_action = alerts_feed::show(ui, &alerts);
            });
        });

    let mut clicked: Option<String> = None;
    egui::CentralPanel::default().show(ui, |ui| {
        let simple = &mut app.simple;
        let top_app = |range| {
            simple
                .store
                .as_ref()
                .and_then(|s| s.top_app_in(range).ok().flatten())
        };
        let env = TimelineEnv {
            simple: true,
            idle_status: idle_capability(Os::current()).status,
            utc_offset_secs: simple.utc_offset_secs,
            now,
            top_app: &top_app,
        };
        timeline::show(ui, &mut simple.timeline, &simple.data, &env);
        ui.add_space(8.0);
        ui.heading(tr!("simple.apps.title"));
        let selected = simple.selected.clone();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, ROW_HEIGHT, rows.len(), |ui, range| {
                for row in &rows[range] {
                    let identity = identity_for(
                        &mut simple.identities,
                        app.identity_provider.as_ref(),
                        &row.name,
                        row.exe.as_deref(),
                        lang,
                    );
                    let is_selected = selected.as_deref() == Some(row.name.as_str());
                    if app_list::show_row(ui, row, &identity, lang, is_selected) {
                        clicked = Some(row.name.clone());
                    }
                }
            });
    });

    if let Some(name) = clicked {
        app.simple.selected = Some(name);
    }
    if let Some((action, row)) = card_action {
        apply_card_action(app, action, &row);
    }
    if let Some(FeedAction::Ignore { exe, kind }) = feed_action {
        let identity = identity_for(
            &mut app.simple.identities,
            app.identity_provider.as_ref(),
            "",
            Some(&exe.display().to_string()),
            lang,
        );
        if let Err(e) = app.ignore_program(&exe, &identity, Some(kind)) {
            app.notify(
                tr!("simple.alerts.ignore_failed", error = format!("{e:#}")),
                true,
            );
        }
    }
}

fn severity_rank(s: Severity) -> u8 {
    match s {
        Severity::Info => 0,
        Severity::Warning => 1,
        Severity::Critical => 2,
    }
}

fn apply_card_action(app: &mut App, action: CardAction, row: &AppRow) {
    match action {
        CardAction::Dismiss => app.simple.selected = None,
        CardAction::Close if app.pending.is_none() => {
            // Closing is a request to quit (not a kill), for every instance of the program; the
            // confirmation window asks for the name when one of them is protected.
            app.pending = Some(PendingAction::new(
                row.rep_pid,
                row.name.clone(),
                row.rep_start_time,
                Action::Terminate,
                Scope::Group,
            ));
        }
        CardAction::Close => {}
        CardAction::Explain => {
            app.ai.target = Some(row.rep_pid);
            app.ai.reset_for_target();
            app.tab = Tab::Ai;
        }
    }
}
