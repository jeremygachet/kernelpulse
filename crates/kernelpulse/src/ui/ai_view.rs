//! "AI analysis" tab: context preparation, explicit sending, report display.
//!
//! Also holds the state of the AI section of the settings tab (key field, provider status,
//! connection test), because both screens share the same provider backend.
//!
//! An AI report is untrusted text: it is shown as plain text (no link, no image, nothing
//! clickable), always with the fixed `safety.ai_warning` notice under it, and no action button
//! (terminate, ignore, disable...) is ever built from it.

use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Instant;

use eframe::egui::{self, RichText};

use super::help::SettingsTopic;
use super::help::next_step::{ErrorKind, with_next_step};
use super::theme::{self, Level};
use super::tour::{steps, tour_anchor};
use super::widgets::markdown;
use super::{App, icons};
use crate::tr;
use kernelpulse_ai::context::{ContextInput, build};
use kernelpulse_ai::keys::{KeyError, MemoryStore, SecretStore, get_key_or_env};
use kernelpulse_ai::{AiError, AiProvider, AiReport, claude_cli, factory, system_prompt};
use kernelpulse_core::config::{DEFAULT_CLAUDE_MODEL, ProviderKind, Settings};
use kernelpulse_core::history::store::Store;
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{Pid, now_ts};

/// Builds the provider for the given settings (tests inject fakes).
pub type ProviderBuilder =
    Arc<dyn Fn(&Settings, Lang) -> anyhow::Result<Box<dyn AiProvider>> + Send + Sync>;
/// Reads an environment variable (injected so that tests never read the real environment).
pub type EnvReader = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;
/// Finds the Claude Code executable.
pub type CliDetector = Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>;

/// The analysis thread ended without an answer.
#[derive(Debug)]
struct ThreadStopped;

impl fmt::Display for ThreadStopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the analysis thread stopped")
    }
}

impl std::error::Error for ThreadStopped {}

/// Where the API key of a provider comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KeyState {
    /// In the OS keyring.
    Stored,
    /// Not stored, but the environment variable is set.
    FromEnv,
    Missing,
    /// The keyring cannot be read and the environment has no key.
    Unavailable,
}

/// What the interface knows about the providers, refreshed in the background.
#[derive(Debug, Clone, Default)]
pub(super) struct Status {
    keys: HashMap<ProviderKind, KeyState>,
    cli: Option<PathBuf>,
}

impl Status {
    pub(super) fn key(&self, kind: ProviderKind) -> KeyState {
        self.keys.get(&kind).copied().unwrap_or(KeyState::Missing)
    }

    pub(super) fn cli(&self) -> Option<&PathBuf> {
        self.cli.as_ref()
    }

    /// Whether an analysis with this provider can start.
    pub(super) fn ready(&self, kind: ProviderKind) -> bool {
        match kind {
            ProviderKind::ClaudeCodeCli => self.cli.is_some(),
            _ => matches!(self.key(kind), KeyState::Stored | KeyState::FromEnv),
        }
    }
}

/// A store that holds nothing: used to ask whether the environment alone has a key.
struct NoKeys;

impl SecretStore for NoKeys {
    fn get(&self, _: ProviderKind) -> anyhow::Result<Option<String>> {
        Ok(None)
    }
    fn set(&self, _: ProviderKind, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn delete(&self, _: ProviderKind) -> anyhow::Result<()> {
        Ok(())
    }
}

/// Everything the AI code reads from the machine, injectable so that tests are hermetic.
#[derive(Clone)]
struct Backend {
    store: Arc<dyn SecretStore>,
    env: EnvReader,
    detect_cli: CliDetector,
    /// Replaces `factory::build` when set (tests).
    builder: Option<ProviderBuilder>,
}

impl Backend {
    fn production() -> Self {
        Self {
            store: Arc::new(kernelpulse_ai::keys::KeyringStore),
            env: Arc::new(|name| std::env::var(name).ok()),
            detect_cli: Arc::new(claude_cli::ClaudeCliProvider::detect),
            builder: None,
        }
    }

    fn build_provider(
        &self,
        settings: &Settings,
        lang: Lang,
    ) -> anyhow::Result<Box<dyn AiProvider>> {
        match &self.builder {
            Some(build) => build(settings, lang),
            None => factory::build(settings, &*self.store, &*self.env, lang),
        }
    }

    /// Reads the keyring, the environment and the PATH: may block, so never on the UI thread.
    fn status(&self) -> Status {
        let mut keys = HashMap::new();
        for &kind in ProviderKind::ALL {
            if kind == ProviderKind::ClaudeCodeCli {
                continue;
            }
            let stored = self.store.get(kind);
            let state = match &stored {
                Ok(Some(k)) if !k.trim().is_empty() => KeyState::Stored,
                _ if get_key_or_env(&NoKeys, kind, &*self.env)
                    .ok()
                    .flatten()
                    .is_some() =>
                {
                    KeyState::FromEnv
                }
                Err(_) => KeyState::Unavailable,
                Ok(_) => KeyState::Missing,
            };
            keys.insert(kind, state);
        }
        Status {
            keys,
            cli: (self.detect_cli)(),
        }
    }
}

/// Result of a background job of the settings section.
enum Outcome {
    Refreshed,
    Saved(anyhow::Result<()>),
    Deleted(anyhow::Result<()>),
    Tested(anyhow::Result<String>),
}

struct JobDone {
    outcome: Outcome,
    /// New provider status, when the job changed what it depends on.
    status: Option<Status>,
}

/// One-line message under the AI settings, translated when it is drawn.
pub(super) enum Notice {
    KeySaved,
    KeyDeleted,
    KeySaveFailed(anyhow::Error),
    KeyDeleteFailed(anyhow::Error),
    TestOk(String),
    TestFailed(anyhow::Error),
}

pub struct AiUi {
    pub target: Option<Pid>,
    question: String,
    context: Option<String>,
    show_context: bool,
    /// The analysis in flight: its answer, when it started, and the label of the process it was
    /// asked for (the target may change while it runs).
    running: Option<(Receiver<anyhow::Result<AiReport>>, Instant, String)>,
    result: Option<(String, anyhow::Result<AiReport>)>,
    backend: Backend,
    /// The API key being typed. Emptied once the keyring accepted it, and whenever the provider
    /// changes (a key typed for one provider must never be saved under another).
    pub(super) key_input: String,
    pub(super) status: Option<Status>,
    job: Option<Receiver<JobDone>>,
    pub(super) notice: Option<Notice>,
    /// The running job is a connection test.
    pub(super) testing: bool,
}

impl Default for AiUi {
    fn default() -> Self {
        Self {
            target: None,
            question: String::new(),
            context: None,
            show_context: false,
            running: None,
            result: None,
            backend: Backend::production(),
            key_input: String::new(),
            status: None,
            job: None,
            notice: None,
            testing: false,
        }
    }
}

impl AiUi {
    pub fn reset_for_target(&mut self) {
        self.context = None;
        self.result = None;
        self.show_context = false;
    }

    /// Freezes what the AI code reads from the machine: an empty in-memory key store (holding a
    /// key for each API provider when `present`), no environment, no Claude Code. Tests call it
    /// so that they never touch the real keyring, environment or PATH.
    pub fn force_key_present(&mut self, present: bool) {
        let store = MemoryStore::default();
        if present {
            for kind in [ProviderKind::ClaudeApi, ProviderKind::GeminiApi] {
                let _ = store.set(kind, "test-key");
            }
        }
        self.backend = Backend {
            store: Arc::new(store),
            env: Arc::new(|_| None),
            detect_cli: Arc::new(|| None),
            builder: None,
        };
        self.status = None;
    }

    /// Replaces the key store (tests).
    pub fn set_store(&mut self, store: Arc<dyn SecretStore>) {
        self.backend.store = store;
        self.status = None;
    }

    /// Replaces the environment reader (tests).
    pub fn set_env(&mut self, env: EnvReader) {
        self.backend.env = env;
        self.status = None;
    }

    /// Replaces the Claude Code detection (tests).
    pub fn set_cli_detector(&mut self, detect: CliDetector) {
        self.backend.detect_cli = detect;
        self.status = None;
    }

    /// Replaces the provider factory (tests inject fake providers).
    pub fn set_provider_builder(&mut self, builder: ProviderBuilder) {
        self.backend.builder = Some(builder);
    }

    /// Shows `result` as the report of `who` (a label such as `firefox (PID 801)`).
    pub fn set_result(&mut self, who: String, result: anyhow::Result<AiReport>) {
        self.result = Some((who, result));
        self.running = None;
    }

    /// Number of characters in the API key field (the key itself is never exposed).
    pub fn key_input_len(&self) -> usize {
        self.key_input.chars().count()
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// Whether a keyring, network or PATH job is in flight.
    pub(super) fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Starts the first provider status refresh, when none is known yet.
    pub(super) fn ensure_status(&mut self, ctx: &egui::Context) {
        if self.status.is_none() && self.job.is_none() {
            self.spawn_job(ctx, |_| Outcome::Refreshed, true);
        }
    }

    /// Runs `work` on a worker thread; the interface is repainted when it ends. `refresh`
    /// recomputes the provider status afterwards.
    fn spawn_job(
        &mut self,
        ctx: &egui::Context,
        work: impl FnOnce(&Backend) -> Outcome + Send + 'static,
        refresh: bool,
    ) {
        let backend = self.backend.clone();
        let ctx = ctx.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let outcome = work(&backend);
            let status = refresh.then(|| backend.status());
            let _ = tx.send(JobDone { outcome, status });
            ctx.request_repaint();
        });
        self.job = Some(rx);
    }

    /// Drops the typed key (the provider it was typed for is no longer the selected one).
    pub(super) fn clear_key_input(&mut self) {
        self.key_input.clear();
    }

    /// Hands the typed key to the keyring. The field is emptied only once the keyring accepted
    /// the key (see `poll_job`), so a failed write does not lose what was typed.
    pub(super) fn save_key(&mut self, ctx: &egui::Context, kind: ProviderKind) {
        let key = self.key_input.trim().to_string();
        if key.is_empty() {
            return;
        }
        self.notice = None;
        self.spawn_job(ctx, move |b| Outcome::Saved(b.store.set(kind, &key)), true);
    }

    pub(super) fn delete_key(&mut self, ctx: &egui::Context, kind: ProviderKind) {
        self.notice = None;
        self.spawn_job(ctx, move |b| Outcome::Deleted(b.store.delete(kind)), true);
    }

    /// Tests the provider of `settings` (the unsaved choices of the settings screen).
    pub(super) fn test_connection(
        &mut self,
        ctx: &egui::Context,
        mut settings: Settings,
        lang: Lang,
    ) {
        super::settings_view::normalize_ai_models(&mut settings);
        self.notice = None;
        self.testing = true;
        self.spawn_job(
            ctx,
            move |b| {
                Outcome::Tested(
                    b.build_provider(&settings, lang)
                        .and_then(|p| p.test_connection()),
                )
            },
            false,
        );
    }

    /// Collects the result of the background job, if it is done.
    pub(super) fn poll_job(&mut self) {
        let Some(rx) = &self.job else { return };
        let done = match rx.try_recv() {
            Ok(done) => done,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                self.job = None;
                self.testing = false;
                return;
            }
        };
        self.job = None;
        self.testing = false;
        if let Some(status) = done.status {
            self.status = Some(status);
        }
        self.notice = match done.outcome {
            Outcome::Refreshed => None,
            Outcome::Saved(Ok(())) => {
                self.key_input.clear();
                Some(Notice::KeySaved)
            }
            Outcome::Saved(Err(e)) => Some(Notice::KeySaveFailed(e)),
            Outcome::Deleted(Ok(())) => Some(Notice::KeyDeleted),
            Outcome::Deleted(Err(e)) => Some(Notice::KeyDeleteFailed(e)),
            Outcome::Tested(Ok(detail)) => Some(Notice::TestOk(detail)),
            Outcome::Tested(Err(e)) => Some(Notice::TestFailed(e)),
        };
    }

    fn poll(&mut self) {
        let Some((rx, _, who)) = &self.running else {
            return;
        };
        match rx.try_recv() {
            Ok(r) => {
                self.result = Some((who.clone(), r));
                self.running = None;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.result = Some((who.clone(), Err(ThreadStopped.into())));
                self.running = None;
            }
        }
    }
}

/// Text of an error of the AI code in the current language, followed by the sentence that says
/// what to do. Known errors are recognized with `downcast_ref`; anything else is shown as its
/// own text.
pub(super) fn error_text(e: &anyhow::Error) -> String {
    if let Some(ai) = e.downcast_ref::<AiError>() {
        let message = match ai {
            AiError::InvalidKey => tr!("ai.error.invalid_key").to_string(),
            AiError::RateLimited => tr!("ai.error.rate_limited").to_string(),
            AiError::Timeout => tr!("ai.error.timeout").to_string(),
            AiError::Network(d) => tr!("ai.error.network", detail = d),
            AiError::Refused(d) => tr!("ai.error.refused", detail = d),
            AiError::Malformed(d) => tr!("ai.error.malformed", detail = d),
            AiError::NotInstalled => tr!("ai.error.not_installed").to_string(),
            AiError::CliFailed(d) => tr!("ai.error.cli_failed", detail = d),
        };
        return with_next_step(&message, ErrorKind::from_ai(ai));
    }
    if e.downcast_ref::<KeyError>().is_some() {
        return with_next_step(tr!("ai.error.no_key"), ErrorKind::AiNoKey);
    }
    if e.downcast_ref::<ThreadStopped>().is_some() {
        return with_next_step(tr!("ai.thread_stopped"), ErrorKind::AiThreadStopped);
    }
    format!("{e:#}")
}

/// Display name of a provider.
pub(super) fn provider_name(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::ClaudeApi => tr!("settings.ai_provider.claude_api"),
        ProviderKind::GeminiApi => tr!("settings.ai_provider.gemini_api"),
        ProviderKind::ClaudeCodeCli => tr!("settings.ai_provider.claude_code_cli"),
    }
}

/// Model configured for a provider, or the default one when none is set.
fn model_label(settings: &Settings, kind: ProviderKind) -> String {
    settings
        .ai_models
        .get(&kind)
        .filter(|m| !m.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| match kind {
            ProviderKind::ClaudeApi => DEFAULT_CLAUDE_MODEL.to_string(),
            _ => tr!("ai.model_default").to_string(),
        })
}

/// Provider, model and effort of the settings, as one line.
fn provider_summary(settings: &Settings) -> String {
    let kind = settings.ai_provider;
    let name = provider_name(kind);
    match kind {
        ProviderKind::ClaudeApi => format!(
            "{name} ({}, {})",
            model_label(settings, kind),
            settings.ai_effort
        ),
        ProviderKind::GeminiApi => format!("{name} ({})", model_label(settings, kind)),
        ProviderKind::ClaudeCodeCli => name.to_string(),
    }
}

/// Builds the dossier of `pid`. The history is read read-only (the collector is the only writer)
/// and without the collector lock: the lock is taken once to read the name of the program, then
/// again, after the database was read, to read the live data.
fn prepare_context(app: &App, pid: Pid, question: &str) -> Option<String> {
    let name = {
        let g = app.collector.shared.lock().ok()?;
        g.snapshot
            .processes
            .iter()
            .find(|p| p.pid == pid)?
            .name
            .clone()
    };
    let (past, starts) = if app.db_path.exists() {
        match Store::open_read_only(&app.db_path) {
            Ok(s) => (
                s.anomalies_for(&name, 10).unwrap_or_default(),
                s.start_count(&name, now_ts() - 86_400.0).ok(),
            ),
            Err(_) => (Vec::new(), None),
        }
    } else {
        (Vec::new(), None)
    };
    let g = app.collector.shared.lock().ok()?;
    let procs = &g.snapshot.processes;
    let p = procs.iter().find(|p| p.pid == pid)?;
    Some(build(&ContextInput {
        proc_: p,
        parent: p.ppid.and_then(|pp| procs.iter().find(|x| x.pid == pp)),
        children: procs.iter().filter(|c| c.ppid == Some(pid)).collect(),
        system: &g.snapshot.system,
        series: g.history.series(pid),
        active_anomalies: g.analyzer.for_pid(pid).collect(),
        past_anomalies: past,
        starts_24h: starts,
        user_question: question.to_string(),
    }))
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let settings: Settings = app
        .settings
        .read()
        .map(|s| s.clone())
        .unwrap_or_else(|_| Settings::default());
    let lang = app.current_lang();
    let target_label = app.ai.target.and_then(|pid| {
        let g = app.collector.shared.lock().ok()?;
        g.snapshot
            .processes
            .iter()
            .find(|p| p.pid == pid)
            .map(|p| format!("{} (PID {pid})", p.name))
    });
    app.ai.poll();
    app.ai.poll_job();
    app.ai.ensure_status(ui.ctx());
    let kind = settings.ai_provider;
    // `None` while the first status refresh is running: nothing is claimed yet.
    let ready = app.ai.status.as_ref().map(|s| s.ready(kind));
    let t = theme::current(ui.ctx());

    // The fixed warning is pinned under the report, outside the scrolled area, so that it stays
    // visible however long the report is. It is text of the program, never of the model.
    if matches!(&app.ai.result, Some((_, Ok(_)))) && app.ai.target.is_some() {
        egui::Panel::bottom("ai_warning").show(ui, |ui| {
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(format!(
                        "{} {}",
                        Level::Warn.icon(),
                        tr!("safety.ai_warning")
                    ))
                    .color(t.warn),
                )
                .wrap(),
            );
            ui.add_space(4.0);
        });
    }

    egui::CentralPanel::default().show(ui, |ui| {
        super::settings_view::heading_with_help(ui, tr!("ai.title"), SettingsTopic::Ai);
        ui.label(RichText::new(tr!("ai.intro", provider = provider_summary(&settings))).weak());
        super::settings_view::helper(ui, SettingsTopic::Ai);
        if ready == Some(false) {
            let hint = if kind == ProviderKind::ClaudeCodeCli {
                tr!("ai.no_cli")
            } else {
                tr!("ai.no_key")
            };
            ui.label(RichText::new(format!("{} {hint}", Level::Warn.icon())).color(t.warn));
        }
        tour_anchor(ui, steps::ANCHOR_AI);
        ui.separator();

        let Some(pid) = app.ai.target else {
            ui.label(tr!("ai.pick"));
            return;
        };
        let Some(label) = target_label.clone() else {
            ui.label(tr!("ai.gone", pid = pid));
            return;
        };
        ui.label(
            RichText::new(tr!("ai.target", label = &label))
                .strong()
                .size(16.0),
        );
        ui.horizontal(|ui| {
            ui.label(tr!("ai.question"));
            let edit = ui.add(
                egui::TextEdit::singleline(&mut app.ai.question)
                    .hint_text(tr!("ai.question_hint"))
                    .desired_width(520.0),
            );
            if edit.changed() {
                // The dossier embeds the question: what is shown is what is sent, so a new
                // question needs a new preparation.
                app.ai.context = None;
            }
        });
        ui.horizontal(|ui| {
            if ui
                .button(format!("{} {}", icons::CLIPBOARD_TEXT, tr!("ai.prepare")))
                .clicked()
            {
                app.ai.context = prepare_context(app, pid, &app.ai.question.clone());
                app.ai.show_context = true;
            }
            let can_send =
                ready == Some(true) && app.ai.context.is_some() && app.ai.running.is_none();
            let send = ui
                .add_enabled(
                    can_send,
                    egui::Button::new(
                        RichText::new(format!("{} {}", icons::ROCKET_LAUNCH, tr!("ai.send")))
                            .strong(),
                    ),
                )
                .on_disabled_hover_text(tr!("ai.send_disabled"));
            if send.clicked()
                && let Some(context) = app.ai.context.clone()
            {
                let (tx, rx) = channel();
                let backend = app.ai.backend.clone();
                let ctx = ui.ctx().clone();
                let settings = settings.clone();
                std::thread::spawn(move || {
                    let r = backend
                        .build_provider(&settings, lang)
                        .and_then(|p| p.analyze(&system_prompt(lang), &context));
                    let _ = tx.send(r);
                    ctx.request_repaint();
                });
                app.ai.running = Some((rx, Instant::now(), label.clone()));
                app.ai.result = None;
            }
            if let Some((_, started, _)) = &app.ai.running {
                ui.spinner();
                ui.label(tr!("ai.running", n = started.elapsed().as_secs()));
            }
        });

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let Some(c) = &app.ai.context {
                    egui::CollapsingHeader::new(tr!("ai.dossier"))
                        .open(Some(app.ai.show_context))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(c).monospace().small())
                                    .selectable(true),
                            );
                        })
                        .header_response
                        .clicked()
                        .then(|| app.ai.show_context = !app.ai.show_context);
                }
                if let Some((who, res)) = &app.ai.result {
                    ui.separator();
                    match res {
                        Ok(r) => {
                            ui.label(
                                RichText::new(tr!(
                                    "ai.report",
                                    who = who,
                                    model = &r.model,
                                    input = r.input_tokens,
                                    output = r.output_tokens
                                ))
                                .weak(),
                            );
                            if ui.small_button(tr!("ai.copy")).clicked() {
                                ui.ctx().copy_text(r.text.clone());
                            }
                            ui.add_space(4.0);
                            markdown(ui, &r.text);
                        }
                        Err(e) => {
                            ui.label(
                                RichText::new(format!(
                                    "{} {}",
                                    Level::Crit.icon(),
                                    tr!("ai.failed", error = error_text(e))
                                ))
                                .color(t.crit),
                            );
                        }
                    }
                }
            });
    });
}
