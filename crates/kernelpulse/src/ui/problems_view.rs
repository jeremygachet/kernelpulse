//! "Problems" tab: the anomalies currently active.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};
use egui_extras::{Column, TableBuilder};

use super::ai_view::explain_alert_button;
use super::confirm::destructive_button;
use super::help::{GeneralTopic, HelpTopic, TableTopic, help_icon};
use super::incidents_view;
use super::period::{self, Env, Period, PeriodUi};
use super::simple::IdentityProvider;
use super::theme::{self, Level};
use super::tour::{steps, tour_anchor};
use super::widgets::fmt_duration;
use super::{App, PendingAction, Tab};
use crate::tr;
use kernelpulse_ai::subject::{AiSubject, AlertRef};
use kernelpulse_core::actions::{Action, Scope};
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::config::{IgnoreBinding, IgnoreRule};
use kernelpulse_core::history::curve::Sample;
use kernelpulse_core::identity::{self, AppIdentity, Signature};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::Pid;

/// Number of hexadecimal digits of a hash shown in the list of ignored programs.
const SHORT_HASH_LEN: usize = 12;

/// A signature verdict is asked again after this long (a check that failed is retried).
const SIGNATURE_TTL: Duration = Duration::from_secs(60);

type CheckKey = (PathBuf, Lang);

/// Whether the programs of the anomalies carry a verified signature. The check can run `dpkg`,
/// read files or call the system's signature API: it runs on a worker thread, never in a frame
/// and never while the collector lock is held. Until an answer comes, a program counts as
/// unverified (the cautious side: the hint to scan it with an antivirus stays).
pub struct SignatureChecks {
    known: HashMap<CheckKey, (Instant, bool)>,
    pending: HashSet<CheckKey>,
    tx: Sender<(CheckKey, bool)>,
    rx: Receiver<(CheckKey, bool)>,
}

impl Default for SignatureChecks {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            known: HashMap::new(),
            pending: HashSet::new(),
            tx,
            rx,
        }
    }
}

impl SignatureChecks {
    /// Takes in the answers of the finished checks.
    fn collect(&mut self) {
        while let Ok((key, verified)) = self.rx.try_recv() {
            self.pending.remove(&key);
            self.known.insert(key, (Instant::now(), verified));
        }
    }

    /// Whether the signature of `exe` is verified, as far as it is known. Starts a check when
    /// there is none or the last one is old; the interface is repainted when it ends.
    fn is_verified(
        &mut self,
        ctx: &egui::Context,
        provider: &Arc<dyn IdentityProvider>,
        exe: &Path,
        lang: Lang,
    ) -> bool {
        let key = (exe.to_path_buf(), lang);
        let known = self.known.get(&key).copied();
        let fresh = known.is_some_and(|(at, _)| at.elapsed() < SIGNATURE_TTL);
        if !fresh && self.pending.insert(key.clone()) {
            let (provider, ctx, tx) = (provider.clone(), ctx.clone(), self.tx.clone());
            std::thread::spawn(move || {
                let identity = provider.identify(&key.0, lang);
                let verified = matches!(identity.signature, Signature::Verified { .. });
                let _ = tx.send((key, verified));
                ctx.request_repaint();
            });
        }
        known.is_some_and(|(_, verified)| verified)
    }
}

/// Start times are whole seconds, the first sighting of an anomaly is not: a process counts as
/// started before the anomaly when it started at most this long after it.
const START_TOLERANCE_SECS: f64 = 2.0;

/// Whether the live process `name` / `start_time` is the one `anomaly` was raised for. A pid can
/// be reused once its process exited: a process with another name, or one that started after the
/// anomaly was first seen, is not the flagged one and must not be offered as a target.
fn is_flagged_process(anomaly: &Anomaly, name: &str, start_time: u64) -> bool {
    name == anomaly.name && start_time as f64 <= anomaly.since + START_TOLERANCE_SECS
}

/// One anomaly of the table, with what the row needs from the live data. Copied out of the
/// shared state so that the lock is not held while the table is drawn.
struct Row {
    anomaly: Anomaly,
    exe: Option<PathBuf>,
    /// Name and start time of the process that has the pid of the anomaly now, when it is the
    /// one that was flagged (see [`is_flagged_process`]).
    current: Option<(String, u64)>,
}

/// Identity of a line of the list: one per program and kind of anomaly. The program is its
/// executable when known (two binaries sharing a name are two lines), else its name.
pub(super) type GroupKey<'a> = (&'a str, Option<&'a Path>, AnomalyKind);

/// What a grouped line shows about the episodes behind it.
pub(super) struct Span {
    /// Number of active episodes of the group.
    pub count: usize,
    /// First detection of the oldest episode (Unix seconds).
    pub first: f64,
    /// First detection of the most recent episode (Unix seconds).
    pub last: f64,
}

/// Groups `items` by [`GroupKey`], keeping the order of first appearance. The line acts on the
/// worst episode of the group (the most recent one among equals).
pub(super) fn group_by_program_and_kind<'a, T>(
    items: impl IntoIterator<Item = &'a T>,
    key: impl Fn(&'a T) -> GroupKey<'a>,
    anomaly: impl Fn(&'a T) -> &'a Anomaly,
) -> Vec<(&'a T, Span)> {
    let mut order: Vec<GroupKey<'a>> = Vec::new();
    let mut groups: HashMap<GroupKey<'a>, (&'a T, Span)> = HashMap::new();
    for item in items {
        let k = key(item);
        let a = anomaly(item);
        match groups.get_mut(&k) {
            None => {
                order.push(k);
                let span = Span {
                    count: 1,
                    first: a.since,
                    last: a.since,
                };
                groups.insert(k, (item, span));
            }
            Some((rep, span)) => {
                span.count += 1;
                span.first = span.first.min(a.since);
                span.last = span.last.max(a.since);
                let r = anomaly(rep);
                if a.severity > r.severity || (a.severity == r.severity && a.since > r.since) {
                    *rep = item;
                }
            }
        }
    }
    order
        .into_iter()
        .filter_map(|k| groups.remove(&k))
        .collect()
}

/// "N episodes", in the language of the interface.
pub(super) fn episodes_text(n: usize) -> String {
    if n == 1 {
        tr!("problems.episodes.one").to_string()
    } else {
        tr!("problems.episodes.many", n = n)
    }
}

/// "First detected …, last …" of a group of several episodes.
pub(super) fn span_text(span: &Span) -> String {
    let when = |ts: f64| super::local_time::format_local(ts, "%Y-%m-%d %H:%M");
    tr!(
        "problems.group.span",
        first = when(span.first),
        last = when(span.last)
    )
}

/// The chip that hides or shows the information alerts (hidden by default), drawn when there
/// are `count` of them. Returns whether they are shown. The choice lives in the interface
/// memory under `id`: it is not a setting.
pub(super) fn info_chip(ui: &mut egui::Ui, id: &'static str, count: usize) -> bool {
    let key = egui::Id::unique(id);
    let mut shown = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    if count > 0 {
        let label = if shown {
            tr!("problems.info.hide", n = count)
        } else {
            tr!("problems.info.show", n = count)
        };
        if ui.small_button(label).clicked() {
            shown = !shown;
            ui.data_mut(|d| d.insert_temp(key, shown));
        }
    }
    shown
}

/// The line that counts the alerts the triage lowered to information, and says why they are
/// information. Drawn when there is one.
pub(super) fn lowered_note(ui: &mut egui::Ui, count: usize) {
    if count == 0 {
        return;
    }
    let text = if count == 1 {
        tr!("insights.triage.header.one").to_string()
    } else {
        tr!("insights.triage.header.many", n = count)
    };
    ui.label(RichText::new(text).weak());
}

/// What the tab counter counts: the active warning and critical episodes (information alerts
/// are hidden by default and never counted), and whether one of them is critical.
pub fn counted_problems(active: &[Anomaly]) -> (usize, bool) {
    let counted = active.iter().filter(|a| a.severity >= Severity::Warning);
    (
        counted.clone().count(),
        counted
            .into_iter()
            .any(|a| a.severity == Severity::Critical),
    )
}

/// An "Ignore…" choice made in a row of the table.
struct IgnoreRequest {
    exe: PathBuf,
    kind: Option<AnomalyKind>,
}

impl App {
    /// Stops reporting the program at `exe`: bound to its verified publisher when it is signed,
    /// otherwise to the hash of the file. `kind` limits the rule to one kind of anomaly.
    pub fn ignore_program(
        &mut self,
        exe: &Path,
        identity: &AppIdentity,
        kind: Option<AnomalyKind>,
    ) -> anyhow::Result<()> {
        let mut rule = IgnoreRule::for_executable(exe, identity, || identity::sha256(exe))?;
        rule.kind = kind;
        let covered = rule.clone();
        self.update_ignore_rules(|rules| {
            if !rules.contains(&rule) {
                rules.push(rule.clone());
            }
        });
        // The anomalies the rule covers disappear right away (a grouped alert loses only the
        // covered programs); the analyzer drops them for good next cycle.
        if let Ok(mut g) = self.collector.shared.lock() {
            g.hide_program(&covered, std::time::Instant::now());
        }
        Ok(())
    }

    /// Removes the ignore rule at `index`: its program is reported again.
    pub fn remove_ignore_rule(&mut self, index: usize) {
        let removed = self
            .settings
            .read()
            .ok()
            .and_then(|s| s.ignore.get(index).cloned());
        if let Some(rule) = removed
            && let Ok(mut g) = self.collector.shared.lock()
        {
            g.remove_ignore_rule(&rule);
        }
        self.update_ignore_rules(|rules| {
            if index < rules.len() {
                rules.remove(index);
            }
        });
    }

    /// Applies `change` to the ignore rules of the live settings and of the settings draft (so
    /// that saving the settings tab does not bring a removed rule back), then saves them.
    fn update_ignore_rules(&mut self, change: impl Fn(&mut Vec<IgnoreRule>)) {
        // A file that could not be read at the start and can be now comes first: the rule is
        // added to its rules, not to the defaults that would be written over it.
        super::settings_view::adopt_file_if_readable(self);
        change(&mut self.settings_draft.ignore);
        let snapshot = match self.settings.write() {
            Ok(mut s) => {
                change(&mut s.ignore);
                s.clone()
            }
            Err(_) => return,
        };
        // While the settings file cannot be read the rule lives in memory only (the hiding and
        // the analyzer use it): the defaults are not written over the file by a rule.
        if self.settings_fault().is_some() {
            self.notify(tr!("settings.rule_not_saved"), true);
            return;
        }
        self.settings_saver
            .save(snapshot, Some(self.maintenance.clone()), false);
    }
}

/// The "Ignore…" button of a row: a menu, or a disabled button saying why when the path of the
/// executable is unknown.
fn ignore_button(
    ui: &mut egui::Ui,
    exe: Option<&PathBuf>,
    anomaly_kind: AnomalyKind,
    request: &mut Option<IgnoreRequest>,
) {
    let Some(exe) = exe else {
        ui.add_enabled(false, egui::Button::new(tr!("problems.ignore")).small())
            .on_disabled_hover_text(tr!("problems.ignore.no_path"));
        return;
    };
    ui.menu_button(tr!("problems.ignore"), |ui| {
        if ui.button(tr!("problems.ignore.this_kind")).clicked() {
            *request = Some(IgnoreRequest {
                exe: exe.clone(),
                kind: Some(anomaly_kind),
            });
            ui.close();
        }
        if ui.button(tr!("problems.ignore.all_kinds")).clicked() {
            *request = Some(IgnoreRequest {
                exe: exe.clone(),
                kind: None,
            });
            ui.close();
        }
    });
}

/// Plain-language description of what an ignore rule is bound to.
fn describe_rule(rule: &IgnoreRule) -> String {
    let binding = match &rule.binding {
        IgnoreBinding::Publisher(p) => tr!("problems.ignored.bound_publisher", publisher = p),
        IgnoreBinding::Sha256(h) => tr!(
            "problems.ignored.bound_sha256",
            hash = h.chars().take(SHORT_HASH_LEN).collect::<String>()
        ),
    };
    let kinds = match rule.kind {
        Some(k) => tr!(k.label_key()).to_string(),
        None => tr!("problems.ignored.all_kinds").to_string(),
    };
    format!(
        "{} - {} - {binding} - {kinds}",
        rule.display_name, rule.exe_path
    )
}

/// What the user did on the line of the period.
#[derive(Default)]
struct StockBar {
    /// The period to take stock of, when the button was clicked.
    report: Option<(f64, f64)>,
    /// The retention settings were asked for.
    open_retention: bool,
}

/// What the period selector needs, as the other tabs get it (the default period is a day).
fn stock_inputs(app: &App) -> (Env, Vec<Sample>) {
    let (now, mem_total, live) = app
        .collector
        .shared
        .lock()
        .map(|g| {
            let system = &g.snapshot.system;
            (
                system.ts,
                system.mem_total,
                period::live_samples(&g.history),
            )
        })
        .unwrap_or_default();
    (Env::new(app, Period::Day, now, mem_total), live)
}

/// The period selector shared with the other tabs, and the "Take stock" button next to it.
fn stock_bar(ui: &mut egui::Ui, period: &mut PeriodUi, env: &Env, live: &[Sample]) -> StockBar {
    let mut clicked = false;
    let open_retention = period.show_with(ui, env, live, |ui| {
        clicked = ui
            .add_enabled(env.now > 0.0, egui::Button::new(tr!("ai_report.button")))
            .on_hover_text(tr!("ai_report.button.hover"))
            .on_disabled_hover_text(tr!("ai_report.button.hover"))
            .clicked();
    });
    let window = period.window(env);
    StockBar {
        report: clicked.then(|| window.range()),
        open_retention,
    }
}

pub fn show_problems(app: &mut App, ui: &mut egui::Ui) {
    let shared = app.collector.shared.clone();
    let (rows, now) = {
        let Ok(g) = shared.lock() else { return };
        let rows: Vec<Row> = g
            .analyzer
            .active
            .iter()
            .map(|a| Row {
                anomaly: a.clone(),
                exe: g
                    .history
                    .procs
                    .get(&a.pid)
                    .and_then(|s| s.exe.as_deref())
                    .filter(|_| a.pid != 0)
                    .map(PathBuf::from),
                current: g
                    .snapshot
                    .processes
                    .iter()
                    .find(|p| p.pid == a.pid && is_flagged_process(a, &p.name, p.start_time))
                    .map(|p| (p.name.clone(), p.start_time)),
            })
            .collect();
        (rows, g.snapshot.system.ts)
    };
    app.problems.collect();
    let provider = app.identity_provider.clone();
    let mut goto: Option<Pid> = None;
    let mut analyze: Option<Pid> = None;
    let mut explain: Option<AlertRef> = None;
    let mut terminate: Option<PendingAction> = None;
    let mut ignore: Option<IgnoreRequest> = None;
    let mut unignore: Option<usize> = None;
    let t = theme::current(ui.ctx());
    let ui_ctx = ui.ctx().clone();
    let ui_ctx = &ui_ctx;
    let lang = app.current_lang();
    let rules = app
        .settings
        .read()
        .map(|s| s.ignore.clone())
        .unwrap_or_default();
    if !rules.is_empty() {
        egui::Panel::bottom("problems_ignored").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(tr!("problems.ignored.title"));
                help_icon(ui, HelpTopic::Table(TableTopic::Ignore));
            });
            for (i, rule) in rules.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(describe_rule(rule));
                    if ui.small_button(tr!("problems.ignored.remove")).clicked() {
                        unignore = Some(i);
                    }
                });
            }
        });
    }
    let (stock_env, stock_live) = stock_inputs(app);
    let mut stock = StockBar::default();
    let checks = &mut app.problems;
    let incidents = &mut app.incidents;
    let db_path = app.db_path.clone();
    let insights_on = app.settings.read().is_ok_and(|s| s.insights.enabled);
    egui::CentralPanel::default().show(ui, |ui| {
        ui.heading(tr!("problems.title"));
        ui.label(RichText::new(tr!("problems.rules")).weak());
        ui.label(RichText::new(tr!("safety.footer")).weak());
        tour_anchor(ui, steps::ANCHOR_PROBLEMS);
        stock = stock_bar(ui, &mut app.period, &stock_env, &stock_live);
        ui.separator();
        // Information alerts are hidden by default: a chip says how many there are.
        let info_count = rows
            .iter()
            .filter(|r| r.anomaly.severity == Severity::Info)
            .count();
        let show_info = info_chip(ui, "problems_show_info", info_count);
        lowered_note(
            ui,
            if insights_on {
                rows.iter()
                    .filter(|r| r.anomaly.is_lowered_by_triage())
                    .count()
            } else {
                0
            },
        );
        if incidents_view::grouping_toggle(ui, incidents, insights_on) {
            incidents_view::show_incidents(ui, incidents, &db_path, show_info);
            return;
        }
        let groups = group_by_program_and_kind(
            rows.iter()
                .filter(|r| show_info || r.anomaly.severity != Severity::Info),
            |r| (r.anomaly.name.as_str(), r.exe.as_deref(), r.anomaly.kind),
            |r| &r.anomaly,
        );
        if groups.is_empty() {
            // Hidden information alerts are not "no problem": the chip above is the answer.
            let none = if info_count > 0 {
                tr!("problems.none_serious")
            } else {
                tr!("problems.none")
            };
            ui.label(
                RichText::new(format!("{} {none}", Level::Ok.icon()))
                    .color(t.ok)
                    .size(16.0),
            );
            // Nothing detected is not a clean bill of health: say so, and point to the page.
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("problems.none_reminder")).weak());
                help_icon(ui, HelpTopic::General(GeneralTopic::NotAntivirus));
            });
            return;
        }
        TableBuilder::new(ui)
            .striped(true)
            .resizable(true)
            .column(Column::initial(80.0))
            .column(Column::initial(200.0))
            .column(Column::initial(70.0))
            .column(Column::initial(160.0))
            .column(Column::initial(90.0))
            .column(Column::remainder().clip(true))
            .column(Column::initial(450.0))
            .header(20.0, |mut h| {
                for t in [
                    tr!("problems.col.severity"),
                    tr!("problems.col.anomaly"),
                    tr!("problems.col.pid"),
                    tr!("problems.col.program"),
                    tr!("problems.col.since"),
                    tr!("problems.col.detail"),
                    "",
                ] {
                    h.col(|ui| {
                        ui.strong(t);
                    });
                }
            })
            .body(|mut body| {
                for (
                    Row {
                        anomaly: a,
                        exe,
                        current,
                    },
                    span,
                ) in groups
                {
                    // An unverified program is the one to have scanned by an antivirus.
                    let scan_hint = match a.kind {
                        AnomalyKind::Impersonation => true,
                        AnomalyKind::NewApplication => exe
                            .as_deref()
                            .is_none_or(|e| !checks.is_verified(ui_ctx, &provider, e, lang)),
                        _ => false,
                    };
                    let lowered = insights_on && a.is_lowered_by_triage();
                    let lines = 1
                        + usize::from(scan_hint)
                        + usize::from(span.count > 1)
                        + usize::from(lowered);
                    let height = if lines > 1 { 20.0 * lines as f32 } else { 22.0 };
                    body.row(height, |mut row| {
                        row.col(|ui| {
                            theme::badge(ui, Level::from(a.severity), tr!(a.severity.label_key()));
                        });
                        row.col(|ui| {
                            ui.label(tr!(a.kind.label_key()));
                            help_icon(ui, HelpTopic::Table(TableTopic::Anomaly(a.kind)));
                        });
                        row.col(|ui| {
                            ui.monospace(if a.pid == 0 {
                                "—".into()
                            } else {
                                a.pid.to_string()
                            });
                        });
                        row.col(|ui| {
                            ui.label(&a.name);
                        });
                        row.col(|ui| {
                            ui.monospace(fmt_duration((now - span.first).max(0.0) as u64));
                        });
                        row.col(|ui| {
                            ui.vertical(|ui| {
                                // The count is text, never only a colour or an icon.
                                ui.label(format!(
                                    "{} - {}",
                                    episodes_text(span.count),
                                    detail_text(a)
                                ));
                                if span.count > 1 {
                                    ui.label(RichText::new(span_text(&span)).weak());
                                }
                                if lowered {
                                    ui.label(RichText::new(tr!("insights.within_usual")).weak());
                                }
                                if scan_hint {
                                    ui.label(RichText::new(tr!("safety.scan_hint")).weak());
                                }
                            });
                        });
                        row.col(|ui| {
                            ui.horizontal(|ui| {
                                if a.pid != 0 {
                                    if ui.small_button(tr!("problems.view")).clicked() {
                                        goto = Some(a.pid);
                                    }
                                    if ui.small_button(tr!("problems.analyze")).clicked() {
                                        analyze = Some(a.pid);
                                    }
                                    // The process may have exited since the anomaly was raised:
                                    // without a current entry there is no start time to check.
                                    let label = tr!(Action::Terminate.verb_key());
                                    if destructive_button(ui, label, current.is_some()).clicked()
                                        && let Some((name, start_time)) = current
                                    {
                                        terminate = Some(PendingAction::new(
                                            a.pid,
                                            name.clone(),
                                            *start_time,
                                            Action::Terminate,
                                            Scope::Single,
                                        ));
                                    }
                                }
                                let alert = alert_ref(a);
                                if explain_alert_button(ui, &alert) {
                                    explain = Some(alert);
                                }
                                ignore_button(ui, exe.as_ref(), a.kind, &mut ignore);
                                help_icon(ui, HelpTopic::Table(TableTopic::Ignore));
                            });
                        });
                    });
                }
            });
    });
    if let Some(pid) = goto {
        app.selected = Some(pid);
        app.filter.clear();
        app.tab = Tab::Processes;
    }
    if let Some(pid) = analyze {
        app.ai.open(AiSubject::Process(pid));
        app.tab = Tab::Ai;
    }
    if let Some(alert) = explain {
        app.ai.open(AiSubject::Alert(alert));
        app.tab = Tab::Ai;
    }
    if stock.open_retention {
        app.tab = Tab::Settings;
    }
    if let Some((from, to)) = stock.report {
        app.ai.open(AiSubject::Machine { from, to });
        app.tab = Tab::Ai;
    }
    if terminate.is_some() && app.pending.is_none() {
        app.pending = terminate;
    }
    if let Some(i) = unignore {
        app.remove_ignore_rule(i);
    }
    if let Some(req) = ignore {
        // The user asked for it: the answer is needed now (usually already known).
        let identity = app.identity_provider.identify(&req.exe, lang);
        if let Err(e) = app.ignore_program(&req.exe, &identity, req.kind) {
            app.notify(
                tr!("problems.ignore.failed", error = format!("{e:#}")),
                true,
            );
        }
    }
}

/// The alert of a row as the history stores it: the stored time is the first detection.
pub(super) fn alert_ref(a: &Anomaly) -> AlertRef {
    AlertRef {
        ts: a.since,
        pid: a.pid,
        name: a.name.clone(),
        kind: a.kind.label_key().to_string(),
    }
}

/// Detail of an anomaly in the language of the UI. The messages of new application and
/// impersonation come from the core in English: they are rebuilt here from the catalog.
pub(super) fn detail_text(a: &Anomaly) -> String {
    match a.kind {
        AnomalyKind::NewApplication if a.severity == Severity::Warning => {
            tr!("problems.detail.new_application_unsigned").to_string()
        }
        AnomalyKind::NewApplication => tr!("problems.detail.new_application").to_string(),
        AnomalyKind::Impersonation => tr!("problems.detail.impersonation", name = a.name.as_str()),
        _ => a.message.clone(),
    }
}
