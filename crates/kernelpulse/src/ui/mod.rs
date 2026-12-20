//! Graphical interface (egui / eframe).

pub mod about;
pub mod ai_schedule;
mod ai_view;
pub mod app_icon;
pub mod collector_start;
pub mod columns;
pub mod confirm;
pub mod details_panel;
pub mod diagnostic_source;
pub mod diagnostic_view;
pub mod help;
mod history_view;
pub mod icons;
mod incidents_view;
pub mod jobs_view;
pub mod live;
pub mod local_time;
pub mod period;
pub mod problems_view;
pub mod process_table;
mod process_view;
pub mod retention_view;
mod settings_save;
mod settings_view;
pub mod simple;
pub mod theme;
pub mod timeline;
pub mod tour;
pub mod widgets;

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, RwLock};
use std::time::Instant;

use eframe::egui::{self, RichText};

use kernelpulse_core::actions::{Action, ProcTarget, Scope};
use kernelpulse_core::config::{
    Settings, SettingsFault, SettingsRead, SharedFault, ThemePref, UiMode,
};
use kernelpulse_core::history::store::default_db_path;
use kernelpulse_core::ipc::client::{IpcMaintenance, IpcWriteControl};
use kernelpulse_core::ipc::{LiveState, MaintenanceRunner, NoWriteControl, WriteControl};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{Pid, ProcInfo, Snapshot};

use crate::i18n;
use crate::tr;
use live::{Collector, FallbackReason, LiveLink, LiveSource, SourceMode};
use process_table::{NoPriority, PriorityCache, PriorityProvider, SystemPriority};

/// Whether the live states are worth receiving: false when the window is minimized or hidden
/// (nobody sees them, so nothing is sampled, pushed or repainted).
pub fn should_subscribe(info: &egui::ViewportInfo) -> bool {
    info.minimized != Some(true) && info.occluded != Some(true)
}

/// Installs the fonts and applies the theme and the text scale. Called once when the window is
/// created (and by the test harness); afterwards [`App`] re-applies them when the settings change.
pub fn init_context(ctx: &egui::Context, pref: ThemePref, scale: f32) {
    theme::install_fonts(ctx);
    theme::apply(ctx, pref, scale);
}

/// The maintenance runner that fits the way the data is obtained: the collector does it when one
/// is connected (it is the only writer), the interface itself otherwise.
fn maintenance_for(
    link: Option<&LiveLink>,
    db_path: &std::path::Path,
    settings: &Arc<RwLock<Settings>>,
    fault: &SharedFault,
) -> Arc<dyn MaintenanceRunner> {
    match link {
        Some(link) => Arc::new(IpcMaintenance::new(
            link.endpoint.clone(),
            link.policy.clone(),
        )),
        None => Arc::new(retention_view::LocalMaintenance {
            db_path: db_path.to_path_buf(),
            settings: settings.clone(),
            fault: fault.clone(),
        }),
    }
}

/// The control of the write buffer that fits the way the data is obtained: the collector's, over
/// IPC, when one is connected; none otherwise (no collector, one refused, or one of another
/// version: the curves then come from the database alone).
fn write_control_for(link: Option<&LiveLink>) -> Arc<dyn WriteControl> {
    match link {
        Some(link) => Arc::new(IpcWriteControl::new(
            link.endpoint.clone(),
            link.policy.clone(),
        )),
        None => Arc::new(NoWriteControl),
    }
}

/// Whether a key of the tour belongs to something else right now: Enter is the focused card
/// button's own (it clicks it), and Enter and the arrows edit text while a text field has the
/// focus (`typing`). Escape always leaves the tour.
fn tour_key_is_not_ours(key: egui::Key, typing: bool, on_card: bool) -> bool {
    match key {
        egui::Key::Escape => false,
        egui::Key::Enter => typing || on_card,
        _ => typing,
    }
}

/// Key under which the height of the meters panel of the Processes tab is stored in the egui
/// context, so that layout tests can check it.
const METERS_HEIGHT_KEY: &str = "kernelpulse.meters_panel_height";

/// Height (in points) of the meters panel of the Processes tab, as laid out in the last frame.
pub fn meters_panel_height(ctx: &egui::Context) -> Option<f32> {
    ctx.data(|d| d.get_temp(egui::Id::unique(METERS_HEIGHT_KEY)))
}

fn store_meters_panel_height(ctx: &egui::Context, height: f32) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique(METERS_HEIGHT_KEY), height));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Tab {
    Processes,
    Problems,
    History,
    Diagnostic,
    Ai,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum SortKey {
    Pid,
    User,
    Priority,
    State,
    Cpu,
    Gpu,
    Mem,
    Threads,
    Read,
    Write,
    Time,
    Name,
}

/// Action request awaiting confirmation.
pub struct PendingAction {
    pub pid: Pid,
    pub name: String,
    /// Start time of the process when the request was made: the action is refused if the PID
    /// belongs to another process by the time the user confirms.
    pub start_time: u64,
    pub action: Action,
    pub scope: Scope,
    /// What the user typed to confirm a protected process.
    pub typed: String,
    /// The frame the confirmation window was first drawn in: the keys of that frame belong to
    /// whatever opened it.
    pub opened_in: Option<u64>,
}

impl PendingAction {
    pub fn new(
        pid: Pid,
        name: impl Into<String>,
        start_time: u64,
        action: Action,
        scope: Scope,
    ) -> Self {
        Self {
            pid,
            name: name.into(),
            start_time,
            action,
            scope,
            typed: String::new(),
            opened_in: None,
        }
    }

    /// A request on the process as it is shown in `p`.
    pub fn from_proc(p: &ProcInfo, action: Action, scope: Scope) -> Self {
        Self::new(p.pid, p.name.clone(), p.start_time, action, scope)
    }

    pub fn target(&self) -> ProcTarget {
        ProcTarget {
            pid: self.pid,
            start_time: self.start_time,
            name: self.name.clone(),
        }
    }
}

/// Space between two elements of the top bar.
const BAR_SPACING: f32 = 8.0;

/// Layout of the top bar, from its last frame: when the logo, the tabs and the menus do not fit
/// on one row, the tabs take a second one.
#[derive(Debug, Clone, Copy, Default)]
struct TopBar {
    /// Width of everything on one row.
    need: f32,
    stacked: bool,
}

impl TopBar {
    /// Whether the tabs go on a second row. The way back asks for a little more room: widths are
    /// rounded, and the bar must not go back and forth at the limit.
    fn stacks(self, available: f32) -> bool {
        let margin = if self.stacked { 4.0 } else { 0.0 };
        available < self.need + margin
    }
}

pub struct App {
    pub settings: Arc<RwLock<Settings>>,
    pub collector: Collector,
    /// Maintenance of the history database: asked of the collector over IPC while one runs, done
    /// directly (nobody else writes) otherwise.
    pub maintenance: Arc<dyn MaintenanceRunner>,
    /// The source mode `maintenance` was chosen for.
    maintenance_mode: SourceMode,
    /// History database read by the History and AI tabs.
    pub db_path: PathBuf,
    pub tab: Tab,
    // Process view
    pub filter: String,
    pub focus_filter: bool,
    pub tree: bool,
    pub sort: SortKey,
    pub sort_desc: bool,
    /// Shown columns and their order.
    pub columns: columns::ColumnConfig,
    /// Width of the details panel, remembered between launches.
    pub panel_width: f32,
    /// The table groups the processes by program; remembered between launches.
    pub group_by_program: bool,
    pub selected: Option<Pid>,
    pub pending: Option<PendingAction>,
    /// Plans and sends the actions on processes (tests replace it with a simulated one).
    action_runner: Box<dyn confirm::ActionRunner>,
    pub nice_value: i32,
    /// Priorities of the rows shown, read on demand and kept a few seconds.
    pub priority_cache: PriorityCache,
    pub status: Option<(String, bool, Instant)>,
    /// The displayed period, common to the simple mode, the Processes tab and the History tab.
    pub period: period::PeriodUi,
    // Other tabs
    pub history: history_view::HistoryUi,
    pub ai: ai_view::AiUi,
    /// The Diagnostic tab, and how it reads the machine.
    pub diagnostic: diagnostic_source::DiagnosticTab,
    top_bar: TopBar,
    /// What the settings tab edits: ahead of `settings` only while an edit is in progress.
    pub settings_draft: Settings,
    /// State of the settings tab.
    settings_ui: settings_view::SettingsUi,
    /// State of the retention section of the settings tab.
    pub retention_ui: retention_view::RetentionUi,
    /// Signature checks of the programs listed in the problems tab.
    problems: problems_view::SignatureChecks,
    /// The "By incident" view of the problems tab.
    incidents: incidents_view::IncidentsUi,
    /// Theme preference and text scale (as bits) last applied to the egui context.
    applied_theme: Option<(ThemePref, u32)>,
    /// Language of the system, used while the settings do not choose one.
    system_lang: Lang,
    /// Writes the settings file and tells the collector, in order, off the interface thread.
    settings_saver: settings_save::SettingsSaver,
    /// Set while `settings.json` exists but could not be read: the settings in force are then
    /// the defaults, and nothing is saved over the file until the user chooses to.
    pub settings_fault: SharedFault,
    /// Reads the settings file again ("Retry" of the settings page).
    settings_reader: Arc<dyn Fn() -> SettingsRead + Send + Sync>,
    /// State of the simple mode.
    pub simple: simple::SimpleUi,
    /// Where the identity (publisher, signature, icon) of a program comes from (shared with the
    /// simple mode's lookup worker and the signature checks of the problems tab).
    identity_provider: Arc<dyn simple::IdentityProvider>,
    /// The banner of an absent collector, and the start of the collector.
    pub collector_start: collector_start::CollectorStart,
    /// The first-launch "not an antivirus" notice is open.
    notice_open: bool,
    /// The About window is open.
    about_open: bool,
    /// State of the Help panel and the Help menu.
    pub help: help::HelpUi,
    /// The guided tour being shown, if any (G2 draws it; G3 decides when it starts).
    pub tour: tour::TourUi,
    /// The tab that was shown when the tour started: restored when it ends.
    tour_origin_tab: Tab,
    /// The running tour is the real one: it follows the interface mode (its steps are swapped
    /// when the mode changes), and `tour_mode` is the mode its steps were chosen for.
    tour_follows_mode: bool,
    tour_mode: UiMode,
    /// "Later" was chosen on the offer card: not offered again until the next start.
    tour_offer_later: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let SettingsRead { settings, fault } = Settings::read();
        init_context(&cc.egui_ctx, settings.theme, settings.text_scale);
        let draft = settings.clone();
        let settings = Arc::new(RwLock::new(settings));
        let db_path = default_db_path();
        let refresh_ms = draft.refresh_ms;
        // The thread of the source looks for the collector: a slow or stuck one must not keep
        // the window from opening.
        let source = LiveSource::connecting(LiveLink::for_current_user(), refresh_ms);
        let collector = Collector::spawn(
            settings.clone(),
            cc.egui_ctx.clone(),
            source,
            db_path.clone(),
        );
        let mut app = Self::with_parts(
            settings,
            draft,
            collector,
            db_path,
            i18n::resolve_lang(None, &i18n::system_locale),
        );
        if let Some(storage) = cc.storage {
            app.restore_state(storage);
        }
        // Settings that come from a failed read are the defaults: the file they replace is kept.
        let fault_cell = app.settings_fault.clone();
        app.set_settings_writer(move |settings: &Settings| {
            let unread = fault_cell
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref()
                .is_some_and(SettingsFault::retention_unknown);
            if unread {
                settings.save_replacing_unread()?;
                // The file holds written settings now: a second queued save is a normal one.
                *fault_cell
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                Ok(())
            } else {
                settings.save()
            }
        });
        app.set_settings_reader(Arc::new(Settings::read));
        app.set_settings_fault(fault);
        app.set_priority_provider(Box::new(SystemPriority));
        app.set_action_runner(Box::new(confirm::SystemActions::new()));
        app.set_identity_provider(Box::new(simple::SystemIdentity));
        app.set_file_info_provider(Box::new(simple::file_details::SystemFiles::new(
            app.db_path.clone(),
        )));
        app.set_collector_control(Box::new(collector_start::SystemCollector::new()));
        app.diagnostic
            .set_reader(Arc::new(diagnostic_source::read_machine));
        app.applied_theme = Some((
            app.settings_draft.theme,
            app.settings_draft.text_scale.to_bits(),
        ));
        app
    }

    /// App for tests: no `CreationContext`, no collector thread (the source is `Fixed`), and
    /// neither the real settings nor the real history database are touched.
    pub fn new_for_test(settings: Settings, snapshot: Snapshot, db_path: PathBuf) -> Self {
        Self::new_for_test_with_locale(settings, snapshot, db_path, &|| None)
    }

    /// Like [`App::new_for_test`], with the system locale injected (no read of the machine's).
    pub fn new_for_test_with_locale(
        settings: Settings,
        snapshot: Snapshot,
        db_path: PathBuf,
        read_locale: &dyn Fn() -> Option<String>,
    ) -> Self {
        let source = LiveSource::Fixed(Box::new(LiveState::from_snapshot(snapshot.clone())));
        Self::new_for_test_with_source_and_locale(settings, snapshot, db_path, source, read_locale)
    }

    /// Like [`App::new_for_test`], with an explicit live source. Nothing is sampled: `snapshot`
    /// is what the screens show (a `Fixed` source shows its own), and the source decides the
    /// banner and the kind of maintenance.
    pub fn new_for_test_with_source(
        settings: Settings,
        snapshot: Snapshot,
        db_path: PathBuf,
        source: LiveSource,
    ) -> Self {
        Self::new_for_test_with_source_and_locale(settings, snapshot, db_path, source, &|| None)
    }

    fn new_for_test_with_source_and_locale(
        settings: Settings,
        snapshot: Snapshot,
        db_path: PathBuf,
        source: LiveSource,
        read_locale: &dyn Fn() -> Option<String>,
    ) -> Self {
        let draft = settings.clone();
        let collector = Collector::without_thread(settings.memory_window_secs, &source, snapshot);
        let mut app = Self::with_parts(
            Arc::new(RwLock::new(settings)),
            draft,
            collector,
            db_path,
            i18n::resolve_lang(None, read_locale),
        );
        // No test depends on the environment of the machine it runs on.
        app.ai.force_key_present(false);
        app.diagnostic.view.isolate();
        // The clock labels of the timeline do not depend on the machine's time zone.
        app.simple.zone = jiff::tz::TimeZone::UTC;
        // Identities are looked up inline: the first frame does not depend on a worker thread.
        app.simple.identity_lookup_inline = true;
        // So is the history.
        app.period.read_inline = true;
        app.collector_start.inline = true;
        app
    }

    fn with_parts(
        settings: Arc<RwLock<Settings>>,
        draft: Settings,
        collector: Collector,
        db_path: PathBuf,
        system_lang: Lang,
    ) -> Self {
        let (mode, link) = {
            let shared = collector.shared.lock();
            shared.map_or((SourceMode::Fixed, None), |s| (s.mode, s.link.clone()))
        };
        let settings_fault = SharedFault::default();
        let maintenance = maintenance_for(link.as_ref(), &db_path, &settings, &settings_fault);
        let mut retention_ui = retention_view::RetentionUi::default();
        retention_ui.write_control = write_control_for(link.as_ref());
        let notice_seen = settings.read().is_ok_and(|s| s.not_antivirus_notice_seen);
        let mut ai = ai_view::AiUi::default();
        ai.keep_schedule_beside(&db_path);
        Self {
            settings,
            collector,
            maintenance,
            maintenance_mode: mode,
            db_path,
            tab: Tab::Processes,
            filter: String::new(),
            focus_filter: false,
            tree: false,
            sort: SortKey::Cpu,
            sort_desc: true,
            columns: columns::ColumnConfig::default(),
            panel_width: columns::DEFAULT_PANEL_WIDTH,
            group_by_program: false,
            selected: None,
            pending: None,
            // Tests never touch the real processes; `App::new` installs the system runner.
            action_runner: Box::new(confirm::DisabledActions),
            nice_value: 0,
            // Tests never look at the real processes; `App::new` installs the system provider.
            priority_cache: PriorityCache::new(Box::new(NoPriority)),
            status: None,
            period: period::PeriodUi::default(),
            history: history_view::HistoryUi::default(),
            ai,
            // Tests never read the machine; `App::new` installs the system reader.
            diagnostic: diagnostic_source::DiagnosticTab::default(),
            top_bar: TopBar::default(),
            settings_draft: draft,
            settings_ui: settings_view::SettingsUi::default(),
            retention_ui,
            problems: problems_view::SignatureChecks::default(),
            incidents: incidents_view::IncidentsUi::default(),
            applied_theme: None,
            system_lang,
            // Tests never write the real settings file.
            settings_saver: settings_save::SettingsSaver::new(Arc::new(|_| Ok(()))),
            settings_fault,
            // Tests never read the real settings file; `App::new` installs the real reader.
            settings_reader: Arc::new(SettingsRead::default),
            simple: simple::SimpleUi::new(),
            // Tests never read the files of the machine; `App::new` installs the system one.
            identity_provider: Arc::new(simple::PlainIdentity),
            // Tests never start a program; `App::new` installs the system control.
            collector_start: collector_start::CollectorStart::new(Arc::new(
                collector_start::NoCollectorControl,
            )),
            notice_open: !notice_seen,
            about_open: false,
            help: help::HelpUi::default(),
            tour: tour::TourUi::default(),
            tour_origin_tab: Tab::Processes,
            tour_follows_mode: false,
            tour_mode: UiMode::Simple,
            tour_offer_later: false,
        }
    }

    /// What the table remembers between launches.
    pub fn table_state(&self) -> columns::TableState {
        columns::TableState {
            columns: self.columns.clone(),
            sort: (self.sort, self.sort_desc),
            tab: self.tab,
            panel_width: self.panel_width,
            group_by_program: self.group_by_program,
        }
    }

    /// Writes the remembered table state and period to `storage`.
    pub fn save_state(&self, storage: &mut dyn eframe::Storage) {
        self.table_state().save(storage);
        self.settings_ui.save(storage);
        self.simple.sort.save(storage);
        self.period.save(storage);
    }

    /// Restores the remembered table state and period from `storage` (defaults when missing or
    /// damaged).
    pub fn restore_state(&mut self, storage: &dyn eframe::Storage) {
        self.settings_ui.restore(storage);
        self.period.restore(storage);
        let state = columns::TableState::load(storage);
        self.columns = state.columns;
        (self.sort, self.sort_desc) = state.sort;
        self.tab = state.tab;
        self.panel_width = state.panel_width;
        self.group_by_program = state.group_by_program;
        self.simple.sort = simple::app_list::ListSort::load(storage);
    }

    /// Replaces where the priority of the displayed processes is read (tests count the calls).
    pub fn set_priority_provider(&mut self, provider: Box<dyn PriorityProvider>) {
        self.priority_cache = PriorityCache::new(provider);
    }

    /// Replaces what plans and sends the actions on processes (tests use a simulated one).
    pub fn set_action_runner(&mut self, runner: Box<dyn confirm::ActionRunner>) {
        self.action_runner = runner;
    }

    /// Where the settings are written: the settings file in the application, nowhere in tests
    /// unless they give their own.
    pub fn set_settings_writer(
        &mut self,
        write: impl Fn(&Settings) -> anyhow::Result<()> + Send + Sync + 'static,
    ) {
        self.settings_saver = settings_save::SettingsSaver::new(Arc::new(write));
    }

    /// Says whether `settings.json` could not be read (nothing is saved over it by itself
    /// while it is set). The application sets it from its first read, tests from theirs.
    pub fn set_settings_fault(&mut self, fault: Option<SettingsFault>) {
        *self
            .settings_fault
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = fault;
    }

    /// Replaces where "Retry" reads the settings from (tests script it).
    pub fn set_settings_reader(&mut self, reader: Arc<dyn Fn() -> SettingsRead + Send + Sync>) {
        self.settings_reader = reader;
    }

    /// The fault of the settings file, if it has one.
    pub fn settings_fault(&self) -> Option<SettingsFault> {
        self.settings_fault
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Replaces where the identity of the programs comes from (tests script it).
    pub fn set_identity_provider(&mut self, provider: Box<dyn simple::IdentityProvider>) {
        self.identity_provider = Arc::from(provider);
        self.simple
            .set_identity_provider(self.identity_provider.clone());
    }

    /// Replaces where the facts about a program's file come from (tests script it).
    pub fn set_file_info_provider(
        &mut self,
        provider: Box<dyn simple::file_details::FileInfoProvider>,
    ) {
        self.simple.set_file_info_provider(Arc::from(provider));
    }

    /// Replaces what starts the collector and knows its automatic start (tests script it).
    pub fn set_collector_control(&mut self, control: Box<dyn collector_start::CollectorControl>) {
        self.collector_start.set_control(Arc::from(control));
    }

    /// The interface mode: the chosen one; the simple mode until the user has chosen.
    pub fn ui_mode(&self) -> UiMode {
        self.settings
            .read()
            .ok()
            .and_then(|s| s.ui_mode)
            .unwrap_or(UiMode::Simple)
    }

    /// Chooses the interface mode, effective on the next frame, and remembers it.
    pub fn set_ui_mode(&mut self, mode: UiMode) {
        self.update_settings(|s| s.ui_mode = Some(mode));
    }

    /// Starts a guided tour. The Help panel and the About window close (the tour never stacks on
    /// another window) and the current tab is remembered: it comes back when the tour ends.
    pub fn start_tour(&mut self, tour: crate::ui::tour::model::Tour, content: tour::ContentFn) {
        self.tour_follows_mode = false;
        self.launch_tour(tour, content);
    }

    /// Starts the real guided tour for the current interface mode (from the offer card or the
    /// Help menu). If the mode changes while it runs, its steps follow.
    pub fn start_guided_tour(&mut self) {
        let mode = self.ui_mode();
        self.launch_tour(
            crate::ui::tour::model::Tour::full(tour::steps::steps(), mode),
            tour::steps::content,
        );
        self.tour_follows_mode = self.tour.is_active();
        self.tour_mode = mode;
    }

    fn launch_tour(&mut self, tour: crate::ui::tour::model::Tour, content: tour::ContentFn) {
        if tour.is_empty() {
            return;
        }
        if !self.tour.is_active() {
            self.tour_origin_tab = self.tab;
        }
        self.help.open = false;
        self.about_open = false;
        self.pending = None;
        self.retention_ui.dismiss_confirmation();
        self.tour.start(tour, content);
    }

    /// The tab that shows `screen`: the simple mode has one view, shown by the home tab.
    fn tab_of(screen: tour::model::ScreenId) -> Tab {
        use tour::model::ScreenId;
        match screen {
            ScreenId::Simple | ScreenId::Processes => Tab::Processes,
            ScreenId::Problems => Tab::Problems,
            ScreenId::History => Tab::History,
            ScreenId::Ai => Tab::Ai,
            ScreenId::Settings => Tab::Settings,
        }
    }

    /// Ends the tour and puts the interface back as it was: the tab shown before the tour, and
    /// the remembered state of the tutorial (finished or skipped).
    fn end_tour(&mut self, ctx: &egui::Context, finished: bool) {
        self.tour_follows_mode = false;
        let mut state = self.settings.read().map(|s| s.tutorial).unwrap_or_default();
        self.tour.end(ctx, finished, &mut state);
        self.update_settings(|s| s.tutorial = state);
        self.tab = self.tour_origin_tab;
    }

    /// The offer card is due: the notice is gone, nothing else is open, no tour runs, and the
    /// tour has not been answered (nor put off for this session).
    fn tour_offer_due(&self) -> bool {
        !self.notice_open
            && !self.tour_offer_later
            && !self.tour.is_active()
            && !self.about_open
            && !self.help.open
            && self.pending.is_none()
            && self
                .settings
                .read()
                .is_ok_and(|s| s.tutorial.should_offer())
    }

    /// The first-launch offer, shown only after the "not an antivirus" notice has been closed:
    /// never two windows at once, never imposed.
    fn show_tour_offer(&mut self, ctx: &egui::Context) {
        if !self.tour_offer_due() {
            return;
        }
        use tour::steps::OfferChoice;
        match tour::steps::show_offer(ctx) {
            Some(OfferChoice::Start) => self.start_guided_tour(),
            Some(OfferChoice::Later) => self.tour_offer_later = true,
            Some(OfferChoice::Never) => {
                self.update_settings(|s| {
                    s.tutorial.offer = kernelpulse_core::config::Offer::Declined
                });
            }
            None => {}
        }
    }

    fn run_tour_command(&mut self, ctx: &egui::Context, command: tour::TourCommand) {
        use tour::TourCommand;
        match command {
            TourCommand::Next => self.tour.next(),
            TourCommand::Previous => self.tour.back(),
            TourCommand::Skip => self.end_tour(ctx, false),
            TourCommand::Finish => self.end_tour(ctx, true),
        }
        ctx.request_repaint();
    }

    /// Remembers that the "not an antivirus" notice was shown.
    fn mark_notice_seen(&mut self) {
        self.update_settings(|s| s.not_antivirus_notice_seen = true);
    }

    /// Applies `change` to the live settings and to the settings draft (so that saving the
    /// settings tab does not undo it), then saves the settings file.
    fn update_settings(&mut self, change: impl Fn(&mut Settings)) {
        self.adopt_readable_file();
        change(&mut self.settings_draft);
        let snapshot = match self.settings.write() {
            Ok(mut s) => {
                change(&mut s);
                s.clone()
            }
            Err(_) => return,
        };
        self.save_by_itself(snapshot);
    }

    /// The settings file was unreadable when the interface started and can be read now: its
    /// settings replace the defaults in force. A small edit made right after (a language, a
    /// notice seen) is then applied on top of them by the caller, instead of on the defaults
    /// that would be written over the file.
    fn adopt_readable_file(&mut self) {
        settings_view::adopt_file_if_readable(self);
    }

    /// Saves a change nobody asked to save (a notice seen, a language chosen on the way). Not
    /// while the settings file could not be read: it may be the only copy of the user's
    /// settings, and what is in memory then is the defaults.
    fn save_by_itself(&mut self, snapshot: Settings) -> bool {
        let free = self.settings_fault().is_none();
        if free {
            self.settings_saver.save(snapshot, None, false);
        }
        free
    }

    /// Language the interface is shown in: the chosen one, otherwise the system's.
    pub fn current_lang(&self) -> Lang {
        let chosen = self.settings.read().ok().and_then(|s| s.language);
        chosen.unwrap_or(self.system_lang)
    }

    /// Chooses the interface language (`None` follows the system), effective on the next frame
    /// without a restart, and remembered in the settings file.
    pub fn set_language(&mut self, language: Option<Lang>) {
        self.adopt_readable_file();
        self.settings_draft.language = language;
        let snapshot = match self.settings.write() {
            Ok(mut s) => {
                s.language = language;
                s.clone()
            }
            Err(_) => return,
        };
        i18n::set_lang(language.unwrap_or(self.system_lang));
        self.save_by_itself(snapshot);
    }

    /// Switches `maintenance` and the write control of the retention section when the source
    /// switched between the collector and the interface's own sampling. Only a change is acted
    /// on: a runner or a control put there by hand stays.
    fn sync_maintenance(&mut self) {
        let (mode, link) = match self.collector.shared.lock() {
            Ok(shared) => (shared.mode, shared.link.clone()),
            Err(_) => return,
        };
        if mode == self.maintenance_mode {
            return;
        }
        self.maintenance_mode = mode;
        self.maintenance = maintenance_for(
            link.as_ref(),
            &self.db_path,
            &self.settings,
            &self.settings_fault,
        );
        self.retention_ui.write_control = write_control_for(link.as_ref());
    }

    /// Banner shown when the interface samples by itself: the reason decides the text, and a
    /// refused collector is a stronger warning than an absent one or one of another version. An
    /// absent one can be started from there.
    fn source_banner(&mut self, ui: &mut egui::Ui) {
        let mode = self
            .collector
            .shared
            .lock()
            .map_or(SourceMode::Fixed, |s| s.mode);
        self.collector_start.update(ui.ctx(), mode, &self.db_path);
        let (level, text) = match mode {
            SourceMode::InProcess(FallbackReason::NoCollector) => {
                egui::Panel::top("source_banner").show(ui, |ui| self.collector_start.show(ui));
                return;
            }
            SourceMode::InProcess(FallbackReason::PeerRejected) => (
                theme::Level::Crit,
                tr!("common.banner.collector_rejected").to_string(),
            ),
            SourceMode::InProcess(FallbackReason::VersionMismatch) => (
                theme::Level::Warn,
                help::next_step::with_next_step(
                    tr!("common.banner.version_mismatch"),
                    help::next_step::ErrorKind::CollectorVersion,
                ),
            ),
            SourceMode::Collector if self.collector_start.has_notice() => {
                egui::Panel::top("source_banner")
                    .show(ui, |ui| self.collector_start.show_notice(ui));
                return;
            }
            SourceMode::Connecting | SourceMode::Collector | SourceMode::Fixed => return,
        };
        let t = theme::current(ui.ctx());
        egui::Panel::top("source_banner").show(ui, |ui| {
            ui.label(RichText::new(format!("{} {text}", level.icon())).color(level.color(&t)));
        });
    }

    /// Re-applies the theme and the text scale when the settings changed.
    fn sync_theme(&mut self, ctx: &egui::Context) {
        let (pref, scale) = self
            .settings
            .read()
            .map(|s| (s.theme, s.text_scale))
            .unwrap_or((ThemePref::System, 1.0));
        let key = (pref, scale.to_bits());
        if self.applied_theme != Some(key) {
            theme::apply(ctx, pref, scale);
            self.applied_theme = Some(key);
        }
    }

    pub fn notify(&mut self, msg: impl Into<String>, error: bool) {
        self.status = Some((msg.into(), error, Instant::now()));
    }

    /// Runs the shortcuts of [`help::shortcuts::ALL`] that were pressed and are active.
    fn shortcuts(&mut self, ctx: &egui::Context) {
        let mut fired = [false; help::shortcuts::ALL.len()];
        ctx.input(|i| {
            for (slot, s) in fired.iter_mut().zip(help::shortcuts::ALL) {
                *slot = s.pressed(i);
            }
        });
        if !fired.contains(&true) {
            return;
        }
        // A text field that has the focus owns the keys that edit text.
        let typing = ctx.egui_wants_keyboard_input();
        let text_focused = ctx.text_edit_focused();
        let on_card = self.tour.card_has_focus(ctx);
        for (s, _) in help::shortcuts::ALL
            .iter()
            .zip(fired)
            .filter(|(_, fired)| *fired)
        {
            if self.shortcut_scope_active(s.scope)
                && !(typing && s.blocked_while_typing)
                && !(s.scope == help::shortcuts::ShortcutScope::TourActive
                    && tour_key_is_not_ours(s.key, text_focused, on_card))
            {
                if s.scope == help::shortcuts::ShortcutScope::TourActive
                    && s.key == egui::Key::Enter
                {
                    // Enter moves the tour on: the widget behind the card must not click too.
                    ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
                }
                self.run_shortcut(ctx, s.action);
            }
        }
    }

    fn shortcut_scope_active(&self, scope: help::shortcuts::ShortcutScope) -> bool {
        use help::shortcuts::ShortcutScope;
        let advanced = self.ui_mode() == UiMode::Advanced;
        match scope {
            ShortcutScope::Always => true,
            ShortcutScope::Advanced => advanced,
            ShortcutScope::Processes => advanced && self.tab == Tab::Processes,
            ShortcutScope::HelpOpen => self.help.open,
            ShortcutScope::TourActive => self.tour.is_active(),
        }
    }

    fn run_shortcut(&mut self, ctx: &egui::Context, action: help::shortcuts::ShortcutAction) {
        use help::shortcuts::ShortcutAction;
        match action {
            // Never a second window over a tour card.
            ShortcutAction::OpenHelp => self.help.open = !self.tour.is_active(),
            ShortcutAction::CloseHelp => self.help.open = false,
            ShortcutAction::FocusSearch => {
                self.tab = Tab::Processes;
                self.focus_filter = true;
            }
            ShortcutAction::ToggleTree => self.tree = !self.tree,
            ShortcutAction::ReverseSort => self.sort_desc = !self.sort_desc,
            ShortcutAction::Terminate => self.request_action(Action::Terminate),
            ShortcutAction::Kill => self.request_action(Action::Kill),
            ShortcutAction::TourNext => self.tour.next(),
            ShortcutAction::TourPrevious => self.tour.back(),
            ShortcutAction::TourSkip => self.end_tour(ctx, false),
        }
    }

    /// Asks for the confirmation of `action` on the selected process.
    fn request_action(&mut self, action: Action) {
        if self.pending.is_some() || self.tour.is_active() {
            return;
        }
        let Some(pid) = self.selected else {
            return;
        };
        let process = self
            .collector
            .shared
            .lock()
            .ok()
            .and_then(|g| g.snapshot.processes.iter().find(|p| p.pid == pid).cloned());
        if let Some(p) = process {
            self.pending = Some(PendingAction::from_proc(&p, action, Scope::Single));
        }
    }

    /// The tabs of `mode`, on the current row. Returns the width they take.
    fn tabs(&mut self, ui: &mut egui::Ui, mode: UiMode, problems: usize, critical: bool) -> f32 {
        let t = theme::current(ui.ctx());
        ui.spacing_mut().item_spacing.x = BAR_SPACING;
        let start = ui.cursor().min.x;
        if mode == UiMode::Simple {
            // Home holds the applications, the timeline and the alerts.
            let active = if matches!(self.tab, Tab::Ai | Tab::Settings) {
                self.tab
            } else {
                Tab::Processes
            };
            for (tab, label) in [
                (Tab::Processes, tr!("simple.tab.home")),
                (Tab::Ai, tr!("common.tab.ai")),
                (Tab::Settings, tr!("common.tab.settings")),
            ] {
                if ui.selectable_label(active == tab, label).clicked() {
                    self.tab = tab;
                }
            }
        } else {
            ui.selectable_value(&mut self.tab, Tab::Processes, tr!("common.tab.processes"));
            let label = if problems > 0 {
                let (level, strong) = if critical {
                    (theme::Level::Crit, true)
                } else {
                    (theme::Level::Warn, false)
                };
                let txt = format!(
                    "{} {}",
                    level.icon(),
                    tr!("common.tab.problems_count", n = problems)
                );
                let rt = RichText::new(txt).color(level.color(&t));
                if strong { rt.strong() } else { rt }
            } else {
                RichText::new(tr!("common.tab.problems"))
            };
            ui.selectable_value(&mut self.tab, Tab::Problems, label);
            ui.selectable_value(&mut self.tab, Tab::History, tr!("common.tab.history"));
            ui.selectable_value(
                &mut self.tab,
                Tab::Diagnostic,
                format!("{} {}", icons::HEARTBEAT, tr!("common.tab.diagnostic")),
            );
            ui.selectable_value(&mut self.tab, Tab::Ai, tr!("common.tab.ai"));
            ui.selectable_value(&mut self.tab, Tab::Settings, tr!("common.tab.settings"));
        }
        ui.min_rect().max.x - start
    }

    fn top_bar(&mut self, ui: &mut egui::Ui, mode: UiMode) {
        let (problems, critical) = self
            .collector
            .shared
            .lock()
            .map(|g| problems_view::counted_problems(&g.analyzer.active))
            .unwrap_or((0, false));
        let t = theme::current(ui.ctx());
        egui::Panel::top("tabs").show(ui, |ui| {
            let available = ui.available_width();
            let stacked = self.top_bar.stacks(available);
            // One gap before the tabs, one after.
            let mut need = 2.0 * BAR_SPACING;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.label(RichText::new("Kernel").size(22.0));
                ui.label(theme::semibold("Pulse").size(22.0).color(t.accent));
                ui.spacing_mut().item_spacing.x = BAR_SPACING;
                ui.separator();
                need += ui.min_rect().width();
                if !stacked {
                    need += self.tabs(ui, mode, problems, critical);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let paused = self.collector.paused.load(Ordering::Relaxed);
                    let txt = if paused {
                        format!("{} {}", icons::PLAY, tr!("common.resume"))
                    } else {
                        format!("{} {}", icons::PAUSE, tr!("common.pause"))
                    };
                    if ui
                        .button(txt)
                        .on_hover_text(tr!("common.pause_tooltip"))
                        .clicked()
                    {
                        self.collector.paused.store(!paused, Ordering::Relaxed);
                    }
                    let right_of_selectors = ui.min_rect().min.x;
                    // Right to left: "EN" is drawn first, so the selector reads "FR | EN".
                    let current = self.current_lang();
                    let mut pick = None;
                    for (lang, label) in [
                        (Lang::En, tr!("common.lang.en")),
                        (Lang::Fr, tr!("common.lang.fr")),
                    ] {
                        if ui
                            .selectable_label(current == lang, label)
                            .on_hover_text(tr!("common.lang.tooltip"))
                            .clicked()
                        {
                            pick = Some(lang);
                        }
                        if lang == Lang::En {
                            ui.label("|");
                        }
                    }
                    if let Some(lang) = pick {
                        self.set_language(Some(lang));
                    }
                    ui.separator();
                    // Right to left again: "Advanced" is drawn first, so it reads "Simple | Advanced".
                    let mut pick_mode = None;
                    for (m, label) in [
                        (UiMode::Advanced, tr!("simple.mode.advanced")),
                        (UiMode::Simple, tr!("simple.mode.simple")),
                    ] {
                        if ui
                            .selectable_label(mode == m, label)
                            .on_hover_text(tr!("simple.mode.tooltip"))
                            .clicked()
                        {
                            pick_mode = Some(m);
                        }
                        if m == UiMode::Advanced {
                            ui.label("|");
                        }
                    }
                    if let Some(m) = pick_mode {
                        self.set_ui_mode(m);
                    }
                    // The language and mode selectors, for the welcome step of the tour.
                    let selectors = ui.min_rect();
                    tour::tour_anchor_rect(
                        ui,
                        tour::steps::ANCHOR_WELCOME,
                        egui::Rect::from_x_y_ranges(
                            selectors.min.x..=right_of_selectors,
                            selectors.y_range(),
                        ),
                    );
                    if theme::icon_button(ui, icons::INFO, tr!("simple.about.button")).clicked() {
                        self.about_open = !self.about_open;
                    }
                    let left_of_info = ui.min_rect().min.x;
                    help::menu(self, ui);
                    let menu_rect = ui.min_rect();
                    tour::tour_anchor_rect(
                        ui,
                        tour::steps::ANCHOR_HELP,
                        egui::Rect::from_x_y_ranges(
                            menu_rect.min.x..=left_of_info,
                            menu_rect.y_range(),
                        ),
                    );
                    need += menu_rect.width();
                });
            });
            if stacked {
                ui.horizontal(|ui| need += self.tabs(ui, mode, problems, critical));
            }
            self.top_bar = TopBar { need, stacked };
            if self.top_bar.stacks(available) != stacked {
                ui.ctx().request_repaint();
            }
        });
    }

    /// Footer of the simple mode: the permanent "not an antivirus" line, then the messages.
    fn simple_footer(&mut self, ui: &mut egui::Ui) {
        let t = theme::current(ui.ctx());
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("safety.footer")).weak());
                ui.separator();
                self.status_messages(ui, &t);
            });
        });
    }

    /// The error of the history and the result of the last action, in the status line.
    fn status_messages(&mut self, ui: &mut egui::Ui, t: &theme::Tokens) {
        if let Ok(g) = self.collector.shared.lock()
            && let Some(e) = &g.store_error
        {
            ui.label(
                RichText::new(format!(
                    "{} {}",
                    theme::Level::Crit.icon(),
                    tr!("common.history_unavailable", error = e)
                ))
                .color(t.crit),
            );
        }
        if let Some((msg, err, at)) = &self.status
            && at.elapsed().as_secs() < 8
        {
            let level = if *err {
                theme::Level::Crit
            } else {
                theme::Level::Ok
            };
            ui.label(RichText::new(format!("{} {msg}", level.icon())).color(level.color(t)));
        }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let t = theme::current(ui.ctx());
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                for shortcut in help::shortcuts::ALL.iter().filter(|s| s.in_status_bar) {
                    ui.label(
                        RichText::new(shortcut.key_text())
                            .monospace()
                            .strong()
                            .background_color(t.surface_alt),
                    );
                    ui.label(tr!(shortcut.label));
                }
                ui.separator();
                self.status_messages(ui, &t);
            });
        });
    }
}

impl eframe::App for App {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.save_state(storage);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Tell the live source whether anybody can see the window.
        self.collector
            .visible
            .set(ctx.input(|i| should_subscribe(i.viewport())));
        i18n::set_lang(self.current_lang());
        self.period
            .note_button(ctx.input(|i| i.pointer.primary_down()));
        self.sync_theme(&ctx);
        self.shortcuts(&ctx);
        // "Replay the guided tour" of the Help menu, and a mode switch during the real tour.
        if std::mem::take(&mut self.help.replay_tour_requested) {
            self.start_guided_tour();
        }
        let mode = self.ui_mode();
        if self.tour_follows_mode && self.tour.is_active() && mode != self.tour_mode {
            // The interface mode changed during the real tour: its steps are those of the new
            // mode, from the welcome step (a position in the old list means nothing in the new).
            self.start_guided_tour();
        }
        // Tell the views whether a tour runs (they record their anchors), and show the screen of
        // a step that just came up.
        if let Some(screen) = self.tour.begin_frame(&ctx) {
            self.tab = Self::tab_of(screen);
        }
        self.sync_maintenance();
        retention_view::poll(self);
        self.top_bar(ui, mode);
        self.source_banner(ui);
        match mode {
            UiMode::Simple => self.simple_footer(ui),
            UiMode::Advanced => self.status_bar(ui),
        }
        if self.tour.is_active() {
            // One window at a time: the card owns the screen.
            self.help.open = false;
            self.about_open = false;
            self.pending = None;
            self.retention_ui.dismiss_confirmation();
        }
        confirm::show(self, &ctx);
        about::show_notice(self, &ctx);
        self.show_tour_offer(&ctx);
        about::show_about(self, &ctx);
        help::show(self, &ctx);
        // The Events window is part of the list: it does not outlive a frame without the list.
        if mode != UiMode::Simple || matches!(self.tab, Tab::Ai | Tab::Settings) {
            self.simple.close_events();
        }
        match (mode, self.tab) {
            (_, Tab::Ai) => ai_view::show(self, ui),
            (_, Tab::Settings) => settings_view::show(self, ui),
            (UiMode::Simple, _) => simple::show(self, ui),
            (UiMode::Advanced, Tab::Processes) => process_view::show(self, ui),
            (UiMode::Advanced, Tab::Problems) => problems_view::show_problems(self, ui),
            (UiMode::Advanced, Tab::History) => history_view::show(self, ui),
            (UiMode::Advanced, Tab::Diagnostic) => diagnostic_source::show(self, ui),
        }
        settings_view::settle(self, &ctx);
        if self.tour.is_active() {
            // The views of this frame recorded their anchors; the card goes next to the one of
            // the current step.
            self.pending = None;
            let other_modal = self.notice_open;
            if let Some(command) = self.tour.show(&ctx, other_modal) {
                self.run_tour_command(&ctx, command);
            }
        }
        // Drawn last, over everything, so that it is never hidden by a panel.
        theme::paint_focus_ring(&ctx);
        ai_schedule::tick(self, &ctx);
        // The AI analysis thread does not know the egui context: keep refreshing while it runs.
        if self.ai.is_waiting() {
            self.collector
                .visible
                .request_repaint_after(&ctx, std::time::Duration::from_millis(250));
        }
    }
}
