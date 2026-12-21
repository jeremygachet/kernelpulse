//! Simple mode: the application view for non-expert users. A timeline, the list of the running
//! applications (one row per application), the card of the selected one, and the feed of the
//! alerts in plain language.

mod access_icons;
pub mod alerts_feed;
pub mod app_card;
pub mod app_list;
mod events_window;
pub mod file_details;
pub mod list_layout;
mod preview;
pub mod row_menu;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui;

use super::collector_start::StartAdvice;
use super::help::{GeneralTopic, HelpTopic, SimpleTopic, help_icon};
use super::live::SourceMode;
use super::period::{
    self, CurveQuery, Env, Load, LoadKey, Period, PeriodUi, Shown, TopAppLookup, Window,
};
use super::theme::Level;
use super::timeline::{self, TimelineData, TimelineEnv, TimelineState};
use super::tour::{steps, tour_anchor_rect};
use super::{App, PendingAction, Tab};
use crate::tr;
use alerts_feed::{AlertItem, FeedAction};
use app_card::{CardAction, CardFacts, CardMeasures};
use app_list::{AppRow, ListSort, ROW_HEIGHT, build_rows, signature_rank, sort_rows};
use events_window::EventsWindow;
use file_details::{FileCache, FileInfoProvider, FileState, NoFiles};
use kernelpulse_ai::subject::AiSubject;
use kernelpulse_core::actions::{Action, ProcTarget, Scope};
use kernelpulse_core::analyzer::Severity;
use kernelpulse_core::config::Os;
use kernelpulse_core::diag::activity::idle_capability;
use kernelpulse_core::history::History;
use kernelpulse_core::history::curve::Sample;
use kernelpulse_core::identity::{self, AppIdentity, Signature};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::Snapshot;
use row_menu::RowAction;

/// The command that makes the collector start with the user's session. The interface shows it
/// and copies it; it never runs it (the only program the interface starts is the collector, see
/// `ui/collector_start.rs`).
pub const AUTOSTART_COMMAND: &str = "kernelpulse-collector --install-autostart";

/// An identity is looked up again after this long (a signature check that failed is retried).
const IDENTITY_TTL: Duration = Duration::from_secs(60);
/// Rows drawn above and below the ones in view, so that Tab finds the next row.
const ROWS_KEPT_BEYOND_VIEW: usize = 2;
/// Width of the side panel (card and alert feed).
const SIDE_WIDTH: f32 = 360.0;

/// Where the identity of a program comes from: the system in the real application, a scripted
/// one in the tests. It may be slow (external commands, signature checks that reach the
/// network): the interface only calls it from a worker thread.
pub trait IdentityProvider: Send + Sync {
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

/// Key of an identity: the executable and the language of the descriptions.
type IdentityKey = (String, Lang);

/// The identities looked up so far. The lookups (signature check, package manager, files) are
/// slow and may reach the network: they run on one worker thread, never on the interface
/// thread. Until an answer lands the interface shows the plain identity (or the previous answer
/// when it is only stale), and the worker asks for a repaint when it has one.
struct IdentityCache {
    provider: Arc<dyn IdentityProvider>,
    entries: HashMap<IdentityKey, (Instant, AppIdentity)>,
    in_flight: HashSet<IdentityKey>,
    worker: Option<IdentityWorker>,
    /// Changes with every answer: tells when an order based on the identities is out of date.
    generation: u64,
}

/// The worker thread of an [`IdentityCache`]; it stops when the cache drops its sender.
struct IdentityWorker {
    requests: Sender<IdentityKey>,
    results: Receiver<(IdentityKey, AppIdentity)>,
}

impl IdentityCache {
    fn new(provider: Arc<dyn IdentityProvider>) -> Self {
        Self {
            provider,
            entries: HashMap::new(),
            in_flight: HashSet::new(),
            worker: None,
            generation: 0,
        }
    }

    /// Replaces the provider; what was looked up with the previous one is forgotten (the answer
    /// of a worker still busy with it is dropped with its channel).
    fn set_provider(&mut self, provider: Arc<dyn IdentityProvider>) {
        self.provider = provider;
        self.entries.clear();
        self.in_flight.clear();
        self.worker = None;
        self.generation += 1;
    }

    /// Takes in the answers the worker has produced.
    fn poll(&mut self) {
        let Some(worker) = &self.worker else { return };
        while let Ok((key, identity)) = worker.results.try_recv() {
            self.in_flight.remove(&key);
            self.entries.insert(key, (Instant::now(), identity));
            self.generation += 1;
        }
    }

    /// Asks the worker for `key` (once), starting it when needed.
    fn request(&mut self, ctx: &egui::Context, key: &IdentityKey) {
        if self.in_flight.contains(key) {
            return;
        }
        if self.worker.is_none() {
            self.worker = Some(self.spawn_worker(ctx.clone()));
        }
        let sent = self
            .worker
            .as_ref()
            .is_some_and(|w| w.requests.send(key.clone()).is_ok());
        if sent {
            self.in_flight.insert(key.clone());
        } else {
            // The worker is gone (its provider panicked): the next request starts a new one.
            self.worker = None;
        }
    }

    fn spawn_worker(&self, ctx: egui::Context) -> IdentityWorker {
        let (requests, requested) = channel::<IdentityKey>();
        let (answer, results) = channel();
        let provider = self.provider.clone();
        let spawned = std::thread::Builder::new()
            .name("identity".into())
            .spawn(move || {
                while let Ok(key) = requested.recv() {
                    let identity = provider.identify(Path::new(&key.0), key.1);
                    if answer.send((key, identity)).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
        if let Err(e) = spawned {
            log::warn!("cannot start the identity thread: {e}");
        }
        IdentityWorker { requests, results }
    }

    /// The identity of the program at `exe` when it is known and recent. Otherwise `None`, and
    /// the lookup is under way (inline: done on the spot).
    fn resolve(
        &mut self,
        ctx: &egui::Context,
        inline: bool,
        exe: &str,
        lang: Lang,
    ) -> Option<AppIdentity> {
        self.poll();
        let key = (exe.to_string(), lang);
        if let Some((at, identity)) = self.entries.get(&key)
            && at.elapsed() < IDENTITY_TTL
        {
            return Some(identity.clone());
        }
        if inline {
            let identity = self.provider.identify(Path::new(exe), lang);
            self.entries.insert(key, (Instant::now(), identity.clone()));
            self.generation += 1;
            return Some(identity);
        }
        self.request(ctx, &key);
        None
    }

    /// The identity to show for the program at `exe` (or named `name` when its path is
    /// unknown): the recent answer, else the previous one, else the plain identity.
    fn display(
        &mut self,
        ctx: &egui::Context,
        inline: bool,
        name: &str,
        exe: Option<&str>,
        lang: Lang,
    ) -> AppIdentity {
        let Some(exe) = exe else {
            return plain_identity(name);
        };
        self.resolve(ctx, inline, exe, lang)
            .or_else(|| {
                self.entries
                    .get(&(exe.to_string(), lang))
                    .map(|(_, identity)| identity.clone())
            })
            .unwrap_or_else(|| plain_identity(name))
    }

    /// The identity to sort a program by: like [`IdentityCache::display`], but an answer already
    /// there is never looked up again. Sorting reaches every program of the list, and only the
    /// ones on screen are worth a fresh signature check.
    fn known(
        &mut self,
        ctx: &egui::Context,
        inline: bool,
        name: &str,
        exe: Option<&str>,
        lang: Lang,
    ) -> AppIdentity {
        let entry = exe.and_then(|exe| self.entries.get(&(exe.to_string(), lang)));
        match entry {
            Some((_, identity)) => identity.clone(),
            None => self.display(ctx, inline, name, exe, lang),
        }
    }
}

/// What the order of the rows was computed from: the snapshot, the chosen order, the language
/// and, when it matters, the state of the identities.
type OrderKey = (u64, ListSort, Lang, u64);

/// State of the simple mode kept between frames.
pub struct SimpleUi {
    /// Program (name) whose card is open.
    pub selected: Option<String>,
    pub timeline: TimelineState,
    data: TimelineData,
    timeline_load: Load<TimelineData>,
    /// What `data` stands for: it is only drawn while it is for the window shown.
    curves_shown: Shown,
    /// The window `timeline` was zoomed in and selected on (see [`Window::key`]).
    window: Option<LoadKey>,
    top_app: TopAppLookup,
    identities: IdentityCache,
    /// The facts about the file of the program whose card is open.
    files: FileCache,
    /// The measures of the open card, with the program and the collector cycle they are for: the
    /// access records are searched once per cycle, not once per frame.
    measures: Option<(String, u64, CardMeasures)>,
    /// "Ignore in future" clicked on an alert whose program is not identified yet: the rule is
    /// bound to the identity, so it is added once the lookup has landed.
    pending_ignore: Option<(PathBuf, kernelpulse_core::analyzer::AnomalyKind)>,
    /// The time zone of the clock labels of the timeline and the period.
    pub zone: jiff::tz::TimeZone,
    /// Identities are looked up on the calling thread instead of a worker (tests only: it makes
    /// the first frame deterministic). The application always uses the worker.
    pub identity_lookup_inline: bool,
    /// The rows of the last snapshot, with the fingerprint of the snapshot they come from: the
    /// rows (and the parent -> children map behind their counts) are built once per collector
    /// cycle, not once per frame.
    rows: Option<(u64, Vec<AppRow>)>,
    rows_builds: usize,
    /// The curves of the programs, one more point per collection.
    curves: preview::Curves,
    /// Order of the list, remembered between launches.
    pub sort: ListSort,
    /// The rows in that order.
    ordered: Option<(OrderKey, Arc<[AppRow]>)>,
    /// The "Events" window, while it is open.
    events: Option<EventsWindow>,
}

impl SimpleUi {
    /// Closes the Events window, if it is open.
    pub fn close_events(&mut self) {
        self.events = None;
    }

    pub fn new() -> Self {
        Self {
            selected: None,
            timeline: TimelineState::default(),
            data: TimelineData::default(),
            timeline_load: Load::default(),
            curves_shown: Shown::Fresh,
            window: None,
            top_app: TopAppLookup::default(),
            identities: IdentityCache::new(Arc::new(PlainIdentity)),
            files: FileCache::new(Arc::new(NoFiles)),
            measures: None,
            pending_ignore: None,
            zone: jiff::tz::TimeZone::system(),
            identity_lookup_inline: false,
            rows: None,
            rows_builds: 0,
            curves: preview::Curves::default(),
            sort: ListSort::default(),
            ordered: None,
            events: None,
        }
    }

    /// How many times the rows were built (once per cycle of the collector).
    pub fn rows_builds(&self) -> usize {
        self.rows_builds
    }

    /// Rebuilds the rows when `snapshot` changed.
    fn refresh_rows(&mut self, snapshot: &Snapshot, history: &History) {
        let key = snapshot_fingerprint(snapshot);
        if self.rows.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let mut rows = build_rows(
            &snapshot.processes,
            &snapshot.system,
            super::confirm::own_pid(),
        );
        preview::fill(
            &mut self.curves,
            &mut rows,
            snapshot.system.ts,
            history,
            &snapshot.extras,
            snapshot.system.per_core.len(),
            snapshot.system.mem_total,
        );
        let access = snapshot.extras.access.as_deref();
        access_icons::fill(&mut rows, access, snapshot.system.ts);
        self.rows_builds += 1;
        self.rows = Some((key, rows));
    }

    /// The rows in the chosen order, sorted again only when something it depends on changed.
    fn ordered_rows(&mut self, ctx: &egui::Context, lang: Lang) -> Arc<[AppRow]> {
        // A row must not slip away under an open menu: the list waits until it is closed.
        if let Some((_, rows)) = &self.ordered
            && egui::Popup::is_any_open(ctx)
        {
            return rows.clone();
        }
        self.identities.poll();
        let sort = self.sort;
        let generation = if sort.by_identity() {
            self.identities.generation
        } else {
            0
        };
        let Some((snapshot, rows)) = &self.rows else {
            return Arc::default();
        };
        let key = (*snapshot, sort, lang, generation);
        if let Some((k, rows)) = &self.ordered
            && *k == key
        {
            return rows.clone();
        }
        let inline = self.identity_lookup_inline;
        let identities = &mut self.identities;
        let rows: Arc<[AppRow]> = sort_rows(rows.clone(), sort, |row| {
            let identity = identities.known(ctx, inline, &row.name, row.exe.as_deref(), lang);
            (
                identity.display_name.to_lowercase(),
                signature_rank(&identity.signature),
            )
        })
        .into();
        self.ordered = Some((key, rows.clone()));
        rows
    }

    /// Replaces where the identities come from; the ones looked up so far are forgotten.
    pub fn set_identity_provider(&mut self, provider: Arc<dyn IdentityProvider>) {
        self.identities.set_provider(provider);
    }

    /// The measures of the card of the selected program (`None` when there is no card), taken
    /// from the rows of the last snapshot, whatever order the list is shown in.
    fn selected_measures(&mut self, snapshot: &Snapshot) -> Option<CardMeasures> {
        let name = self.selected.as_ref()?;
        let row = self
            .rows
            .as_ref()?
            .1
            .iter()
            .find(|r| &r.name == name)?
            .clone();
        Some(self.measures_for(snapshot, &row))
    }

    /// The measures of the card of `row`, recomputed when the cycle or the program changed.
    fn measures_for(&mut self, snapshot: &Snapshot, row: &AppRow) -> CardMeasures {
        let cycle = snapshot.system.ts.to_bits();
        match &self.measures {
            Some((name, at, measures)) if *name == row.name && *at == cycle => measures.clone(),
            _ => {
                let measures = CardMeasures::new(snapshot, row);
                self.measures = Some((row.name.clone(), cycle, measures.clone()));
                measures
            }
        }
    }

    /// Replaces where the facts about a program's file come from; what was read is forgotten.
    pub fn set_file_info_provider(&mut self, provider: Arc<dyn FileInfoProvider>) {
        self.files.set_provider(provider);
    }

    /// The identity to show for a program (see [`IdentityCache::display`]).
    fn identity_for(
        &mut self,
        ctx: &egui::Context,
        name: &str,
        exe: Option<&str>,
        lang: Lang,
    ) -> AppIdentity {
        self.identities
            .display(ctx, self.identity_lookup_inline, name, exe, lang)
    }

    /// The period shown by the timeline; `None` until its curves were asked for.
    pub fn timeline_range(&self) -> Option<(f64, f64)> {
        self.window.as_ref().map(|_| self.data.range)
    }

    /// Follows the displayed period, and reads the curves again when it changed or when the last
    /// reading is old enough. A zoom reads its own part, in more detail.
    pub fn refresh_timeline(
        &mut self,
        ctx: &egui::Context,
        period: &mut PeriodUi,
        env: &Env,
        live: &[Sample],
    ) {
        // Until the live source delivers its first sample the shared snapshot is the default
        // seed (clock 0, no RAM size): loading then would read 1970 and block the real load for
        // a whole refresh period.
        if env.now <= 0.0 || env.mem_total == 0 {
            return;
        }
        period.poll_waiting(ctx, env, live, true);
        let window = period.window(env);
        let shown = Some(window.key(""));
        if self.window != shown {
            self.window = shown;
            self.timeline = TimelineState::default();
        }
        let part = self.timeline.zoom.map_or(window, |(from, to)| Window {
            from,
            to,
            live: false,
        });
        let key = period.key(&part);
        if self
            .timeline_load
            .is_due(ctx, env, &key, period::refresh_every(part.span()))
        {
            let query = CurveQuery::new(env, &part, period.waiting(), live);
            self.timeline_load.start(ctx, env, key, move |store| {
                TimelineData::load(&query, store)
            });
        }
        match self.timeline_load.poll() {
            Some(Ok(data)) => self.data = data,
            Some(Err(e)) => log::warn!("cannot read the history: {e}"),
            None => {}
        }
        // What was read for another window, or not at all, is not drawn under this one.
        self.curves_shown = self.timeline_load.shown(&period.key(&part));
        if self.curves_shown != Shown::Fresh {
            self.data.curves = Default::default();
        }
        self.data.range = window.range();
    }
}

/// A cheap fingerprint of what the rows are made of (one pass, no allocation).
fn snapshot_fingerprint(snapshot: &Snapshot) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    snapshot.system.ts.to_bits().hash(&mut h);
    snapshot.system.mem_total.hash(&mut h);
    snapshot.system.per_core.len().hash(&mut h);
    for p in &snapshot.processes {
        (p.pid, p.ppid, p.start_time, p.mem, p.cpu.to_bits()).hash(&mut h);
    }
    h.finish()
}

impl Default for SimpleUi {
    fn default() -> Self {
        Self::new()
    }
}

/// Draws the simple mode.
pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let lang = app.current_lang();
    let shared = app.collector.shared.clone();
    // Everything the screen shows is copied out, so that the lock is not held while drawing.
    let (anomalies, now, mem_total, mode, access_measured, live, measures) = {
        let Ok(g) = shared.lock() else { return };
        app.simple.refresh_rows(&g.snapshot, &g.history);
        let measures = app.simple.selected_measures(&g.snapshot);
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
            anomalies,
            g.snapshot.system.ts,
            g.snapshot.system.mem_total,
            g.mode,
            g.snapshot.extras.access.is_some(),
            period::live_samples(&g.history),
            measures,
        )
    };
    let rows = app.simple.ordered_rows(ui.ctx(), lang);
    let env = Env::new(app, Period::Hour, now, mem_total);
    app.simple
        .refresh_timeline(ui.ctx(), &mut app.period, &env, &live);

    let alerts: Vec<AlertItem> = anomalies
        .into_iter()
        .map(|(anomaly, exe)| {
            let verified = exe.as_ref().is_some_and(|e| {
                let identity = app.simple.identity_for(
                    ui.ctx(),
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
                if let (Some(row), Some(measures)) = (selected_row, &measures) {
                    let identity =
                        app.simple
                            .identity_for(ui.ctx(), &row.name, row.exe.as_deref(), lang);
                    let inline = app.simple.identity_lookup_inline;
                    let file = match row.exe.as_deref() {
                        Some(exe) => app.simple.files.info(ui.ctx(), inline, exe),
                        None => FileState::Loading,
                    };
                    let launch_failed = row
                        .exe
                        .as_deref()
                        .is_some_and(|exe| app.simple.files.launch_failed(ui.ctx(), exe));
                    let sources = app.simple.files.access_sources(ui.ctx(), inline);
                    let facts = CardFacts {
                        measures,
                        file: &file,
                        sources,
                        launch_failed,
                        can_show_properties: app.simple.files.provider().has_properties(),
                        usual: app.collector.baseline.get().get(&row.name).copied(),
                        show_usual: app.settings.read().is_ok_and(|s| s.insights.enabled),
                    };
                    card_action =
                        app_card::show(ui, row, &identity, lang, &facts).map(|a| (a, row.clone()));
                    ui.separator();
                }
                let triage_notes = app.settings.read().is_ok_and(|s| s.insights.enabled);
                let feed = ui.scope(|ui| alerts_feed::show(ui, &alerts, triage_notes));
                tour_anchor_rect(ui, steps::ANCHOR_ALERTS, feed.response.rect);
                feed_action = feed.inner;
            });
        });

    let advice = app.collector_start.advice();
    let mut row_action: Option<(RowAction, AppRow)> = None;
    egui::CentralPanel::default().show(ui, |ui| {
        // What the panel was given. A line that cannot wrap would stretch it, and the columns
        // would then be laid out past the side panel.
        let panel_width = ui.available_width();
        let simple = &mut app.simple;
        let ctx = ui.ctx().clone();
        let lookup = RefCell::new(&mut simple.top_app);
        let top_app = |range| lookup.borrow_mut().get(&ctx, &env, range);
        let timeline_env = TimelineEnv {
            simple: true,
            idle_status: idle_capability(Os::current()).status,
            zone: simple.zone.clone(),
            now,
            top_app: &top_app,
        };
        let timeline_title = ui.horizontal(|ui| {
            ui.strong(tr!("timeline.simple_title"));
            help_icon(ui, HelpTopic::Simple(SimpleTopic::Timeline));
            // On the title line when there is room: the list below keeps its height.
            app.period
                .fits_one_line(ui)
                .then(|| app.period.show(ui, &env, &live))
        });
        tour_anchor_rect(ui, steps::ANCHOR_TIMELINE, timeline_title.response.rect);
        let on_title_line = timeline_title.inner;
        if on_title_line.unwrap_or_else(|| app.period.show(ui, &env, &live)) {
            app.tab = Tab::Settings;
        }
        app.period.note(ui, &simple.curves_shown);
        period::programs_note(ui, &app.period.window(&env), &env);
        if app.period.nothing_recorded() && !matches!(mode, SourceMode::Collector) {
            empty_history(ui, advice);
        }
        timeline::show(ui, &mut simple.timeline, &simple.data, &timeline_env);
        ui.add_space(8.0);
        let apps_title = ui.horizontal(|ui| {
            ui.heading(tr!("simple.apps.title"));
            help_icon(ui, HelpTopic::Simple(SimpleTopic::Impact));
        });
        tour_anchor_rect(ui, steps::ANCHOR_APPS, apps_title.response.rect);
        if rows.is_empty() {
            ui.horizontal(|ui| {
                ui.label(tr!("help_simple.empty.apps"));
                help_icon(ui, HelpTopic::General(GeneralTopic::GettingStarted));
            });
        }
        let selected = simple.selected.clone();
        let layout = app_list::layout_for(ui, panel_width);
        if !rows.is_empty()
            && let Some(sort) = app_list::show_headers(ui, &layout, simple.sort, access_measured)
        {
            simple.sort = sort;
        }
        // Only the rows in view are drawn, and a few more on each side: Tab can only go to a
        // widget that exists, and the one it reaches is scrolled into view.
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, viewport| {
                let step = ROW_HEIGHT + ui.spacing().item_spacing.y;
                let count = rows.len();
                ui.set_height((step * count as f32 - ui.spacing().item_spacing.y).max(0.0));
                let first = ((viewport.min.y / step).floor().max(0.0) as usize)
                    .saturating_sub(ROWS_KEPT_BEYOND_VIEW);
                let last = (((viewport.max.y / step).ceil().max(0.0) as usize)
                    + ROWS_KEPT_BEYOND_VIEW)
                    .min(count);
                let (left, top, width) = (
                    ui.max_rect().min.x,
                    ui.max_rect().min.y,
                    ui.max_rect().width(),
                );
                for (index, row) in rows.iter().enumerate().take(last).skip(first) {
                    let place = egui::Rect::from_min_size(
                        egui::pos2(left, top + index as f32 * step),
                        egui::vec2(width, ROW_HEIGHT),
                    );
                    let identity =
                        simple.identity_for(ui.ctx(), &row.name, row.exe.as_deref(), lang);
                    let is_selected = selected.as_deref() == Some(row.name.as_str());
                    let action = ui
                        .scope_builder(
                            egui::UiBuilder::new().max_rect(place).id_salt(&row.name),
                            |ui| app_list::show_row(ui, &layout, row, &identity, lang, is_selected),
                        )
                        .inner;
                    if let Some(action) = action {
                        row_action = Some((action, row.clone()));
                    }
                }
            });
    });

    if let Some((action, row)) = row_action {
        apply_row_action(app, ui.ctx(), action, &row, lang);
    }
    if let Some(events) = &mut app.simple.events
        && (app.tour.is_active() || !events.show(ui.ctx()))
    {
        app.simple.events = None;
    }
    if let Some((action, row)) = card_action {
        apply_card_action(app, action, &row);
    }
    match feed_action {
        Some(FeedAction::Ignore { exe, kind }) => app.simple.pending_ignore = Some((exe, kind)),
        Some(FeedAction::Explain(alert)) => {
            app.ai.open(AiSubject::Alert(alert));
            app.tab = Tab::Ai;
        }
        None => {}
    }
    apply_pending_ignore(app, ui.ctx(), lang);
}

/// Empty timeline while no collector records: what is missing, and how to start the collector:
/// the exact command to copy, or where the button of the banner is. Nothing is started from here.
fn empty_history(ui: &mut egui::Ui, advice: StartAdvice) {
    ui.label(format!(
        "{} {}",
        Level::Info.icon(),
        tr!("timeline.empty.title")
    ));
    if advice != StartAdvice::Command {
        if advice == StartAdvice::Button {
            ui.label(tr!("timeline.empty.start"));
        }
        ui.add_space(4.0);
        return;
    }
    ui.label(tr!("timeline.empty.command"));
    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::Label::new(egui::RichText::new(AUTOSTART_COMMAND).monospace()).selectable(true),
        );
        if ui.button(tr!("timeline.empty.copy")).clicked() {
            ui.ctx().copy_text(AUTOSTART_COMMAND.to_string());
        }
    });
    ui.add_space(4.0);
}

/// Adds the ignore rule asked for on the feed once the identity of its program is known (the
/// rule is bound to the publisher or to the hash, depending on it). Until then the request waits
/// and the repaint of the lookup brings the next frame here.
fn apply_pending_ignore(app: &mut App, ctx: &egui::Context, lang: Lang) {
    let Some((exe, kind)) = app.simple.pending_ignore.clone() else {
        return;
    };
    let inline = app.simple.identity_lookup_inline;
    let Some(identity) =
        app.simple
            .identities
            .resolve(ctx, inline, &exe.display().to_string(), lang)
    else {
        return;
    };
    app.simple.pending_ignore = None;
    if let Err(e) = app.ignore_program(&exe, &identity, Some(kind)) {
        app.notify(
            tr!("simple.alerts.ignore_failed", error = format!("{e:#}")),
            true,
        );
    }
}

fn severity_rank(s: Severity) -> u8 {
    match s {
        Severity::Info => 0,
        Severity::Warning => 1,
        Severity::Critical => 2,
    }
}

fn apply_row_action(
    app: &mut App,
    ctx: &egui::Context,
    action: RowAction,
    row: &AppRow,
    lang: Lang,
) {
    match action {
        RowAction::Select => app.simple.selected = Some(row.name.clone()),
        RowAction::Kill if app.pending.is_none() => {
            // The program and everything it started, after a confirmation that counts them.
            app.pending = Some(PendingAction::new(
                row.rep_pid,
                row.name.clone(),
                row.rep_start_time,
                Action::Kill,
                Scope::GroupTree,
            ));
        }
        RowAction::Kill => {}
        RowAction::Priority(level) => {
            let targets: Vec<ProcTarget> = match app.collector.shared.lock() {
                Ok(g) => g
                    .snapshot
                    .processes
                    .iter()
                    .filter(|p| p.name == row.name && row.members.contains(&(p.pid, p.start_time)))
                    .map(ProcTarget::from_proc)
                    .collect(),
                Err(_) => return,
            };
            let name = shown_name(app, ctx, row, lang);
            let word = tr!(level.label_key()).to_lowercase();
            super::confirm::change_priority(app, &name, &targets, level.nice(), &word);
        }
        RowAction::Events => {
            let (live, now) = match app.collector.shared.lock() {
                Ok(g) => (
                    g.history
                        .events
                        .iter()
                        .filter(|e| e.name == row.name)
                        .cloned()
                        .collect::<Vec<_>>(),
                    g.snapshot.system.ts,
                ),
                Err(_) => return,
            };
            let title = shown_name(app, ctx, row, lang);
            app.simple.events = Some(EventsWindow::open(
                ctx,
                app.db_path.clone(),
                row.name.clone(),
                title,
                &live,
                now,
            ));
        }
        RowAction::OpenLocation => {
            if let Some(exe) = &row.exe {
                super::confirm::open_location(app, exe);
            }
        }
    }
}

/// The name the list shows `row` with.
fn shown_name(app: &mut App, ctx: &egui::Context, row: &AppRow, lang: Lang) -> String {
    app.simple
        .identity_for(ctx, &row.name, row.exe.as_deref(), lang)
        .display_name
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
            // A card is a program, also with one process: only the dossier of the program has
            // the usual range and the trend.
            app.ai.open(AiSubject::Program(row.name.clone()));
            app.tab = Tab::Ai;
        }
        CardAction::OpenLocation | CardAction::Properties => {
            let Some(exe) = row.exe.as_deref().map(Path::new) else {
                return;
            };
            app.simple
                .files
                .launch(&exe.to_string_lossy(), action == CardAction::Properties);
        }
    }
}
