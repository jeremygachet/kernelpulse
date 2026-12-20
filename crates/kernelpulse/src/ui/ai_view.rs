//! "AI analysis" tab: one click analyses the subject (a process, a program, an alert or the
//! machine over a period), then a conversation follows.
//!
//! Opening the page prepares the dossier on this computer and sends nothing. Every request leaves
//! on a click on a send button, and carries only what "See what will be sent" shows: the fixed
//! instructions, the dossier (frozen for the whole conversation) and the turns. The conversation
//! is kept in memory only, and is lost when the target changes.
//!
//! Also holds the state of the AI section of the settings tab (key field, provider status,
//! connection test), because both screens share the same provider backend.
//!
//! An AI answer is untrusted text: it is shown as plain text (no link, no image), always with the
//! fixed `safety.ai_warning` notice under it, and no action button (terminate, ignore, disable...)
//! is ever built from it. The questions it suggests only fill the question field.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, RichText, text::LayoutJob};

use super::help::SettingsTopic;
use super::help::next_step::{ErrorKind, with_next_step};
use super::live::Shared;
use super::theme::{self, Level};
use super::tour::{steps, tour_anchor};
use super::widgets::{fmt_num, markdown};
use super::{App, ai_schedule, icons, local_time};
use crate::i18n::{self, tr_dynamic};
use crate::tr;
use kernelpulse_ai::context::{
    self, ContextInput, Segment, build, private_words, segments, system_measured, system_zone,
    transcript,
};
use kernelpulse_ai::context_alert::{self, AlertInput, Presence};
use kernelpulse_ai::context_machine::{self, MachineInput};
use kernelpulse_ai::context_program::{self, ProgramInput};
use kernelpulse_ai::keys::{KeyError, MemoryStore, SecretStore, get_key_or_env};
use kernelpulse_ai::sheet::{Sheet, clean_answer};
use kernelpulse_ai::subject::{AiSubject, AlertRef, AnalysisKind};
use kernelpulse_ai::{
    AiError, AiProvider, AiReport, Role, Turn, claude_cli, factory, provider::Analysis,
    system_prompt,
};
use kernelpulse_core::config::{DEFAULT_CLAUDE_MODEL, ProviderKind, Settings};
use kernelpulse_core::history::store::{IncidentData, Store};
use kernelpulse_core::history::summary::PeriodFacts;
use kernelpulse_core::identity::{AppIdentity, Identifier};
use kernelpulse_core::insights::incidents::DEFAULT_GAP_SECS;
use kernelpulse_core::insights::{BaselineSet, Trend, compute_trend};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{Pid, ProcInfo, SystemStats, now_ts};

/// Builds the provider for the given settings (tests inject fakes).
pub type ProviderBuilder =
    Arc<dyn Fn(&Settings, Lang) -> anyhow::Result<Box<dyn AiProvider>> + Send + Sync>;
/// Reads an environment variable (injected so that tests never read the real environment).
pub type EnvReader = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;
/// Finds the Claude Code executable.
pub type CliDetector = Arc<dyn Fn() -> Option<PathBuf> + Send + Sync>;

/// Most questions after the first analysis: each one sends the whole conversation again.
pub const MAX_QUESTIONS: usize = 10;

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

/// The dossier of a subject, as it will be sent.
struct Dossier {
    /// Name of the program, or what the button says for a subject that has none.
    name: String,
    text: String,
}

/// An answer of the model, with the question it answers (none for the first analysis).
struct Answer {
    question: Option<String>,
    report: AiReport,
}

/// The request in flight.
struct Running {
    answer: Receiver<anyhow::Result<AiReport>>,
    started: Instant,
    question: Option<String>,
    /// Tells the provider that nobody waits for the answer any more.
    cancel: Arc<AtomicBool>,
    /// Longest time the request may run, when it cannot be interrupted.
    limit: Option<Duration>,
}

/// A request that nobody waits for any more, until its thread ends.
struct Abandoned {
    answer: Receiver<anyhow::Result<AiReport>>,
    started: Instant,
    limit: Option<Duration>,
}

pub struct AiUi {
    pub target: Option<AiSubject>,
    /// The subject the fields below, up to `error`, belong to.
    prepared_for: Option<AiSubject>,
    /// Pass of the interface that last drew the page, to notice that it was reopened.
    last_pass: u64,
    preparing: Option<Receiver<Option<Dossier>>>,
    /// Raised when the dossier being made is not wanted any more, so that a long read of the
    /// history stops instead of running to its end.
    prepare_cancel: Arc<AtomicBool>,
    /// The process was gone before its dossier could be made.
    gone: bool,
    dossier: Option<Dossier>,
    /// Label of the process, such as `firefox (PID 801)`.
    who: String,
    /// The first analysis, then the answers to the questions.
    answers: Vec<Answer>,
    /// The first answer, split for display.
    sheet: Sheet,
    running: Option<Running>,
    /// A request that was abandoned and whose thread has not ended: nothing is sent meanwhile, so
    /// that there is never more than one request at a time.
    abandoned: Option<Abandoned>,
    error: Option<anyhow::Error>,
    /// The question being typed.
    question: String,
    /// Show the exact text instead of the readable dossier.
    exact: bool,
    /// Bring the last question to the top of the page on the next frame.
    scroll_to_last: bool,
    /// Make the dossier on the interface thread (tests: no frame depends on a worker).
    prepare_inline: bool,
    backend: Backend,
    /// The API key being typed. Emptied once the keyring accepted it, and whenever the provider
    /// changes (a key typed for one provider must never be saved under another).
    pub(super) key_input: String,
    pub(super) status: Option<Status>,
    job: Option<Receiver<JobDone>>,
    pub(super) notice: Option<Notice>,
    /// The running job is a connection test.
    pub(super) testing: bool,
    /// The analyses put off with "Send later".
    pub(super) schedule: ai_schedule::Schedule,
}

impl Default for AiUi {
    fn default() -> Self {
        Self {
            target: None,
            prepared_for: None,
            last_pass: 0,
            preparing: None,
            prepare_cancel: Arc::new(AtomicBool::new(false)),
            gone: false,
            dossier: None,
            who: String::new(),
            answers: Vec::new(),
            sheet: Sheet::default(),
            running: None,
            abandoned: None,
            error: None,
            question: String::new(),
            exact: false,
            scroll_to_last: false,
            prepare_inline: false,
            backend: Backend::production(),
            key_input: String::new(),
            status: None,
            job: None,
            notice: None,
            testing: false,
            schedule: ai_schedule::Schedule::default(),
        }
    }
}

impl AiUi {
    /// Points the page at `subject`, with a clean conversation: the dossier of the previous
    /// subject is forgotten and a new one is made when the page is drawn.
    pub fn open(&mut self, subject: AiSubject) {
        self.target = Some(subject);
        self.reset_for_target();
    }

    /// Forgets the dossier and the conversation. A request in flight is abandoned: the provider is
    /// told to stop it, when it can, and its answer is dropped. The page prepares a new dossier
    /// when it is drawn.
    pub fn reset_for_target(&mut self) {
        self.prepared_for.clone_from(&self.target);
        self.preparing = None;
        self.prepare_cancel.store(true, Ordering::SeqCst);
        self.prepare_cancel = Arc::new(AtomicBool::new(false));
        self.gone = false;
        self.dossier = None;
        self.who.clear();
        self.answers.clear();
        self.sheet = Sheet::default();
        if let Some(running) = self.running.take() {
            running.cancel.store(true, Ordering::SeqCst);
            self.abandoned = Some(Abandoned {
                answer: running.answer,
                started: running.started,
                limit: running.limit,
            });
        }
        self.error = None;
        self.question.clear();
    }

    /// Whether something was sent since the dossier was prepared: it is then frozen.
    fn started(&self) -> bool {
        !self.answers.is_empty() || self.running.is_some() || self.error.is_some()
    }

    /// Freezes what the AI code reads from the machine: an empty in-memory key store (holding a
    /// key for each API provider when `present`), no environment, no Claude Code, and the dossier
    /// made on the calling thread. Tests call it so that they never touch the real keyring,
    /// environment or PATH.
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
        self.prepare_inline = true;
        // Nothing scheduled in a test is read from, or written to, the real data folder.
        self.schedule = ai_schedule::Schedule::isolated();
    }

    /// Whether the dossier is made on the interface thread (tests) or on a worker.
    pub fn set_prepare_inline(&mut self, inline: bool) {
        self.prepare_inline = inline;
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

    /// Shows `result` as the first analysis of `who` (a label such as `firefox (PID 801)`).
    pub fn set_result(&mut self, who: String, result: anyhow::Result<AiReport>) {
        self.reset_for_target();
        self.who = who;
        self.receive(None, result);
    }

    /// The dossier that will be sent, once it is prepared.
    pub fn dossier(&self) -> Option<&str> {
        self.dossier.as_ref().map(|d| d.text.as_str())
    }

    /// The question being typed.
    pub fn question(&self) -> &str {
        &self.question
    }

    /// Number of characters in the API key field (the key itself is never exposed).
    pub fn key_input_len(&self) -> usize {
        self.key_input.chars().count()
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// Whether a request is out, or an abandoned one still counts its seconds on the page: the
    /// page is repainted a few times a second meanwhile.
    pub(super) fn is_waiting(&self) -> bool {
        self.running.is_some() || self.abandoned.is_some()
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

    /// Collects the dossier and the answer of the workers, when they are done.
    pub(super) fn poll(&mut self) {
        if let Some(rx) = &self.preparing {
            match rx.try_recv() {
                Ok(dossier) => self.set_dossier(dossier),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => self.set_dossier(None),
            }
        }
        if let Some(old) = &self.abandoned
            && !matches!(old.answer.try_recv(), Err(TryRecvError::Empty))
        {
            self.abandoned = None;
        }
        let Some(running) = &self.running else {
            return;
        };
        let result = match running.answer.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(ThreadStopped.into()),
        };
        let question = self.running.take().and_then(|r| r.question);
        self.receive(question, result);
    }

    fn set_dossier(&mut self, mut dossier: Option<Dossier>) {
        self.preparing = None;
        self.gone = dossier.is_none();
        if let (Some(d), Some(subject)) = (&mut dossier, &self.prepared_for) {
            self.who = subject_label(subject, &d.name);
            // An alert or a machine has no program name for the button: it says the label.
            if matches!(subject, AiSubject::Alert(_) | AiSubject::Machine { .. }) {
                d.name.clone_from(&self.who);
            }
        }
        self.dossier = dossier;
    }

    /// How the page calls its subject inside a sentence ("Report for ..."). The label of a machine
    /// report is a period, which only reads well alone (the button), so a sentence says the machine.
    fn caption(&self) -> String {
        match self.prepared_for {
            Some(AiSubject::Machine { .. }) => tr!("ai.subject_caption.machine").to_string(),
            _ => self.who.clone(),
        }
    }

    /// The kind of analysis of the subject the dossier was made for.
    fn analysis_kind(&self) -> AnalysisKind {
        self.prepared_for
            .as_ref()
            .map_or(AnalysisKind::Sheet, AiSubject::kind)
    }

    /// Adds an answer to the conversation. A question that failed goes back to the field: it is
    /// not part of the conversation, and can be sent again.
    fn receive(&mut self, question: Option<String>, result: anyhow::Result<AiReport>) {
        match result {
            Ok(report) => {
                if question.is_none() {
                    self.sheet = Sheet::parse(&report.text);
                }
                self.scroll_to_last = question.is_some();
                self.answers.push(Answer { question, report });
            }
            Err(e) => {
                self.question = question.unwrap_or_default();
                self.error = Some(e);
            }
        }
    }

    /// Starts making the dossier of the target. Nothing is sent.
    /// `usual` is the set of usual ranges the local analysis built, `None` while it is switched
    /// off.
    fn prepare(
        &mut self,
        ctx: &egui::Context,
        shared: &Arc<Mutex<Shared>>,
        db_path: &Path,
        usual: Option<Arc<BaselineSet>>,
    ) {
        let Some(subject) = self.target.clone() else {
            return;
        };
        if self.prepare_inline {
            let dossier = prepare_dossier(
                shared,
                db_path,
                &subject,
                &self.prepare_cancel,
                usual.as_deref(),
            );
            self.set_dossier(dossier);
            return;
        }
        let (shared, db_path, ctx) = (shared.clone(), db_path.to_path_buf(), ctx.clone());
        let cancel = self.prepare_cancel.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let dossier = prepare_dossier(&shared, &db_path, &subject, &cancel, usual.as_deref());
            let _ = tx.send(dossier);
            ctx.request_repaint();
        });
        self.preparing = Some(rx);
    }

    /// Questions already answered.
    fn questions_asked(&self) -> usize {
        self.answers.len().saturating_sub(1)
    }

    /// The question of the field as it would be sent; `None` before the first analysis and when
    /// the field is empty.
    fn next_question(&self) -> Option<String> {
        let question = context::question(&self.question);
        (!self.answers.is_empty() && !question.is_empty()).then_some(question)
    }

    /// The conversation so far, ending with `question`.
    fn turns(&self, question: Option<&str>) -> Vec<Turn> {
        let mut turns = Vec::new();
        for answer in &self.answers {
            turns.extend(answer.question.as_deref().map(Turn::user));
            turns.push(Turn::assistant(answer.report.text.as_str()));
        }
        turns.extend(question.map(Turn::user));
        turns
    }

    /// Everything the next request carries, as titled texts in the order they are sent. This is
    /// what the page shows as the exact text.
    fn outgoing(&self, kind: ProviderKind, lang: Lang) -> Vec<(&'static str, String)> {
        let Some(dossier) = &self.dossier else {
            return Vec::new();
        };
        let turns = self.turns(self.next_question().as_deref());
        let mut parts = vec![(
            tr!("ai.sent.instructions"),
            system_prompt(lang, self.analysis_kind()),
        )];
        if kind == ProviderKind::ClaudeCodeCli {
            // The command takes the dossier and the conversation as one text.
            parts.push((tr!("ai.sent.dossier"), transcript(&dossier.text, &turns)));
            return parts;
        }
        parts.push((tr!("ai.sent.dossier"), dossier.text.clone()));
        parts.extend(turns.into_iter().map(|turn| {
            let title = match turn.role {
                Role::User => tr!("ai.sent.question"),
                Role::Assistant => tr!("ai.sent.answer"),
            };
            (title, turn.text)
        }));
        parts
    }

    /// Sends the dossier and the conversation; called by the two send buttons only. The first
    /// request has no question, the next ones need one.
    fn send(&mut self, ctx: &egui::Context, settings: &Settings, lang: Lang) {
        let question = self.next_question();
        let is_first = self.answers.is_empty();
        if self.running.is_some()
            || self.abandoned.is_some()
            || (!is_first && question.is_none())
            || self.questions_asked() >= MAX_QUESTIONS
        {
            return;
        }
        let Some(dossier) = self.dossier.as_ref().map(|d| d.text.clone()) else {
            return;
        };
        let turns = self.turns(question.as_deref());
        let kind = self.analysis_kind();
        let (tx, rx) = channel();
        let (backend, settings, ctx) = (self.backend.clone(), settings.clone(), ctx.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        let abandoned = cancel.clone();
        let limit = factory::request_limit(settings.ai_provider);
        let settings = factory::for_kind(&settings, kind);
        std::thread::spawn(move || {
            let r = backend.build_provider(&settings, lang).and_then(|mut p| {
                p.set_cancel(abandoned.clone());
                p.set_analysis(Analysis {
                    kind,
                    first: is_first,
                });
                // Reading the keyring may take a while: nothing leaves if it was too long.
                anyhow::ensure!(!abandoned.load(Ordering::SeqCst), "abandoned");
                p.converse(&system_prompt(lang, kind), &dossier, &turns)
            });
            let _ = tx.send(r);
            ctx.request_repaint();
        });
        self.running = Some(Running {
            answer: rx,
            started: Instant::now(),
            question,
            cancel,
            limit,
        });
        self.question.clear();
        self.error = None;
        self.scroll_to_last = !is_first;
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

/// The model and effort a request of `kind` will use, as one sentence.
fn plan_line(settings: &Settings, kind: AnalysisKind) -> String {
    let plan = factory::call_plan(settings, kind);
    match (plan.model, plan.effort) {
        (Some(model), Some(effort)) => tr!("ai.plan", model = model, effort = effort),
        (Some(model), None) => tr!("ai.plan_no_effort", model = model),
        (None, _) => tr!("ai.plan_cli").to_string(),
    }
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

/// How `subject` is called on the page; `name` is the program name the dossier was made with.
/// Called on the interface thread, whose language `tr!` follows.
fn subject_label(subject: &AiSubject, name: &str) -> String {
    match subject {
        AiSubject::Process(pid) => format!("{name} (PID {pid})"),
        AiSubject::Program(_) => tr!("ai_program.label", name = name),
        AiSubject::Alert(alert) => tr!(
            "ai_alert.label",
            kind = tr_dynamic(&alert.kind).unwrap_or(&alert.kind),
            name = name
        ),
        AiSubject::Machine { from, to } => {
            local_time::period_label(*from, *to, &jiff::tz::TimeZone::system(), i18n::lang())
        }
    }
}

/// The "Explain this alert" button, the same on every list of alerts. It is there for every
/// alert, also one without a process or whose process is gone: the dossier comes from the history.
/// Its accessible name says which alert it is about (program, kind, time), as the buttons of the
/// background tasks do, so that a screen reader can tell the buttons of a list apart.
pub(super) fn explain_alert_button(ui: &mut egui::Ui, alert: &AlertRef) -> bool {
    let label = tr!("ai_alert.explain");
    let response = ui
        .small_button(label)
        .on_hover_text(tr!("ai_alert.explain_hint"));
    let name = format!(
        "{label}: {}, {}, {}",
        alert.name,
        tr_dynamic(&alert.kind).unwrap_or(&alert.kind),
        super::local_time::format_local(alert.ts, "%d/%m %H:%M:%S")
    );
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_label(name);
    });
    response.clicked()
}

/// Makes the dossier of `subject`, or `None` when it is a process that is gone. Only a process
/// and the machine need the history; `cancel` stops the reading of the machine's one. `usual` is
/// what the local analysis knows (`None` while it is switched off: the dossiers then say so, and
/// nothing of it is computed); it runs on the thread that makes the dossier, never on the
/// interface's and never under the collector lock.
fn prepare_dossier(
    shared: &Mutex<Shared>,
    db_path: &Path,
    subject: &AiSubject,
    cancel: &AtomicBool,
    usual: Option<&BaselineSet>,
) -> Option<Dossier> {
    let system_dossier = |name: String, build: &dyn Fn(&SystemStats) -> String| {
        // The lock is held only to copy the system figures: the builders of the later tasks read
        // the history, and a slow build must never stall the frame that shares this lock.
        let system = {
            let g = shared.lock().unwrap_or_else(|e| e.into_inner());
            g.snapshot.system.clone()
        };
        Some(Dossier {
            name,
            text: build(&system),
        })
    };
    match subject {
        AiSubject::Process(pid) => process_dossier(shared, db_path, *pid),
        AiSubject::Program(name) => program_dossier(shared, db_path, name, usual),
        AiSubject::Alert(alert) => alert_dossier(shared, db_path, alert, usual),
        AiSubject::Machine { from, to } => {
            let facts = machine_facts(db_path, (*from, *to), cancel);
            // The local analysis of the period: the incidents and the alerts the triage
            // lowered from the history, the programs above their usual range from the live
            // figures (copied under the lock, compared after it is released).
            let found = usual.and_then(|_| machine_alerts(db_path, (*from, *to), cancel));
            let deviations = usual.map(|set| {
                let live = {
                    let g = shared.lock().unwrap_or_else(|e| e.into_inner());
                    context_machine::live_use(&g.snapshot.processes)
                };
                context_machine::deviations(set, &live)
            });
            system_dossier(String::new(), &|system| {
                let mut input = MachineInput::new(*from, *to, system);
                input.zone = jiff::tz::TimeZone::system();
                input.facts = facts.as_ref();
                input.analysis_off = usual.is_none();
                input.private_words = private_words(system, &|key| std::env::var(key).ok());
                input.incidents = found.as_ref().map(|d| d.incidents(DEFAULT_GAP_SECS));
                input.lowered_alerts = found.as_ref().map(IncidentData::lowered_count);
                input.deviations = deviations.clone().unwrap_or_default();
                context_machine::build(&input)
            })
        }
    }
}

/// Alerts of the period the machine dossier groups into incidents, the newest first: the same
/// bound as the Problems page.
const MACHINE_ALERT_LIMIT: usize = 5_000;
/// How far back the memory trend of a program looks: its two weeks, and a day of margin.
const TREND_LOOKBACK_SECS: f64 = 15.0 * 86_400.0;

/// Makes the dossier of the program `name`: every instance that runs now, what the history knows
/// of it, and who publishes it. The history is read without the collector lock and the identity
/// (a signature check, which can be slow) is looked up after the lock is released: the lock is
/// taken once, to copy the live data.
fn program_dossier(
    shared: &Mutex<Shared>,
    db_path: &Path,
    name: &str,
    usual: Option<&BaselineSet>,
) -> Option<Dossier> {
    let (past, starts, trend) = if db_path.exists() {
        match Store::open_read_only(db_path) {
            Ok(s) => (
                s.anomalies_for(name, 10).unwrap_or_default(),
                s.start_count(name, now_ts() - 86_400.0).ok(),
                usual.and_then(|_| memory_trend(&s, name)),
            ),
            Err(_) => (Vec::new(), None, None),
        }
    } else {
        (Vec::new(), None, None)
    };
    let (system, extras, instances, parents) = {
        let g = shared.lock().ok()?;
        let all = &g.snapshot.processes;
        let instances: Vec<ProcInfo> = all.iter().filter(|p| p.name == name).cloned().collect();
        let refs: Vec<&ProcInfo> = instances.iter().collect();
        let parents = context_program::parent_roles(&refs, all);
        (
            g.snapshot.system.clone(),
            g.snapshot.extras.clone(),
            instances,
            parents,
        )
    };
    // One identity per distinct file, at most `IDENTIFIED_FILES` of it: a look-alike that runs next to
    // the genuine program must not borrow its signature.
    let refs: Vec<&ProcInfo> = instances.iter().collect();
    let identities: Vec<AppIdentity> = context_program::distinct_exes(&refs)
        .into_iter()
        .take(context_program::IDENTIFIED_FILES)
        .map(|exe| Identifier::system().identify(Path::new(exe), Lang::En))
        .collect();
    let text = context_program::build(&ProgramInput {
        name,
        system: &system,
        instances: instances.iter().collect(),
        extras: &extras,
        identities: identities.iter().collect(),
        parents,
        starts_24h: starts,
        past_anomalies: past,
        usual: usual.and_then(|set| set.get(name)).copied(),
        trend,
        analysis_off: usual.is_none(),
        tz: &system_zone(),
        private_words: private_words(&system, &|key| std::env::var(key).ok()),
    });
    Some(Dossier {
        name: name.to_string(),
        text,
    })
}

/// Makes the dossier of an alert from the history, which is read read-only and without the
/// collector lock; the lock is taken once to copy the system figures and count the live
/// instances of the program.
fn alert_dossier(
    shared: &Mutex<Shared>,
    db_path: &Path,
    alert: &AlertRef,
    usual: Option<&BaselineSet>,
) -> Option<Dossier> {
    let (system, instances, no_snapshot) = {
        let g = shared.lock().unwrap_or_else(|e| e.into_inner());
        let live = g.snapshot.processes.iter().filter(|p| p.name == alert.name);
        let empty = g.snapshot.processes.is_empty() && !system_measured(&g.snapshot.system);
        (g.snapshot.system.clone(), live.count(), empty)
    };
    let mut input = AlertInput::new(alert, &system);
    input.private_words = private_words(&system, &|key| std::env::var(key).ok());
    input.usual = usual.and_then(|set| set.get(&alert.name)).copied();
    input.analysis_off = usual.is_none();
    let store = if db_path.exists() && !alert.name.is_empty() {
        Store::open_read_only(db_path).ok()
    } else {
        None
    };
    if let Some(store) = &store {
        input.events = store
            .events_with_cmd(
                &alert.name,
                context_alert::event_window(alert.ts),
                context_alert::EVENT_LIMIT,
            )
            .unwrap_or_default();
        input.neighbours = store
            .anomalies_between(
                &alert.name,
                context_alert::neighbour_window(alert.ts),
                context_alert::NEIGHBOUR_LIMIT,
            )
            .unwrap_or_default();
    }
    input.presence = if instances > 0 {
        Presence::Running { instances }
    } else if no_snapshot {
        // Before the first live sample nothing is running because nothing was looked at.
        Presence::Unknown
    } else {
        // The newest event of the program tells when it went, when it was an exit.
        let last = store.as_ref().and_then(|s| {
            let from = context_alert::event_window(alert.ts).0;
            s.events_with_cmd(&alert.name, (from, now_ts()), 1).ok()
        });
        Presence::Gone {
            last_exit: last
                .and_then(|rows| rows.into_iter().next())
                .filter(|row| row.event.kind == "exit")
                .map(|row| row.event.ts),
        }
    };
    Some(Dossier {
        name: alert.name.clone(),
        text: context_alert::build(&input),
    })
}

/// The memory trend of the program over the last two weeks, from the daily maxima of the
/// roll-ups (a read bounded by the retention, a few hundred rows at most).
fn memory_trend(store: &Store, name: &str) -> Option<Trend> {
    let daily = store
        .daily_memory_maxima(name, now_ts() - TREND_LOOKBACK_SECS)
        .ok()?;
    compute_trend(&daily)
}

/// The newest alerts of `range` with the parent of their program, in one bounded query, read
/// without the collector lock and without writing; `None` when there is no history, it cannot be
/// read, or `cancel` was raised.
fn machine_alerts(db_path: &Path, range: (f64, f64), cancel: &AtomicBool) -> Option<IncidentData> {
    if !db_path.exists() || cancel.load(Ordering::SeqCst) {
        return None;
    }
    let store = Store::open_read_only(db_path)
        .inspect_err(|e| log::warn!("cannot open the history for the incidents: {e}"))
        .ok()?;
    store
        .incident_data(range, MACHINE_ALERT_LIMIT)
        .inspect_err(|e| log::warn!("cannot read the alerts for the incidents: {e}"))
        .ok()
}

/// What the history says of `range`, read without the collector lock and without writing; `None`
/// when there is no history, it cannot be read, or `cancel` was raised.
fn machine_facts(db_path: &Path, range: (f64, f64), cancel: &AtomicBool) -> Option<PeriodFacts> {
    if !db_path.exists() {
        return None;
    }
    let store = Store::open_read_only(db_path)
        .inspect_err(|e| log::warn!("cannot open the history for the report: {e}"))
        .ok()?;
    store
        .period_facts(range, cancel)
        .inspect_err(|e| log::warn!("cannot read the history for the report: {e}"))
        .ok()
        .flatten()
}

/// Makes the dossier of `pid`, or `None` when the process is gone. The history is read read-only
/// (the collector is the only writer) and without the collector lock: the lock is taken once to
/// read the name of the program, then again, after the database was read, to read the live data.
fn process_dossier(shared: &Mutex<Shared>, db_path: &Path, pid: Pid) -> Option<Dossier> {
    let name = {
        let g = shared.lock().ok()?;
        g.snapshot
            .processes
            .iter()
            .find(|p| p.pid == pid)?
            .name
            .clone()
    };
    let (past, starts) = if db_path.exists() {
        match Store::open_read_only(db_path) {
            Ok(s) => (
                s.anomalies_for(&name, 10).unwrap_or_default(),
                s.start_count(&name, now_ts() - 86_400.0).ok(),
            ),
            Err(_) => (Vec::new(), None),
        }
    } else {
        (Vec::new(), None)
    };
    let g = shared.lock().ok()?;
    let procs = &g.snapshot.processes;
    let p = procs.iter().find(|p| p.pid == pid)?;
    let text = build(&ContextInput {
        tz: &system_zone(),
        proc_: p,
        parent: p.ppid.and_then(|pp| procs.iter().find(|x| x.pid == pp)),
        children: procs.iter().filter(|c| c.ppid == Some(pid)).collect(),
        system: &g.snapshot.system,
        series: g.history.series(pid),
        active_anomalies: g.analyzer.for_pid(pid).collect(),
        past_anomalies: past,
        starts_24h: starts,
        private_words: private_words(&g.snapshot.system, &|key| std::env::var(key).ok()),
    });
    Some(Dossier { name, text })
}

/// Rough token count of what a request carries: about four characters each.
fn estimate_tokens(parts: &[(&str, String)]) -> usize {
    parts.iter().map(|(_, t)| t.chars().count()).sum::<usize>() / 4
}

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let settings: Settings = app
        .settings
        .read()
        .map(|s| s.clone())
        .unwrap_or_else(|_| Settings::default());
    let lang = app.current_lang();
    let ctx = ui.ctx().clone();
    let ai = &mut app.ai;
    ai.poll();
    ai.poll_job();
    ai.ensure_status(&ctx);

    // A dossier nobody used yet is made again when the page is opened again, so that old figures
    // are not sent. Never while the page stays open: what was read is what is sent.
    let pass = ctx.cumulative_pass_nr();
    let reopened = ai.last_pass + 1 < pass;
    ai.last_pass = pass;
    if ai.prepared_for != ai.target || (reopened && !ai.started()) {
        ai.reset_for_target();
    }
    if ai.dossier.is_none() && ai.preparing.is_none() && !ai.gone {
        // Nothing of the local analysis is used while it is switched off, even a set built before.
        let usual = settings
            .insights
            .enabled
            .then(|| app.collector.baseline.get());
        ai.prepare(&ctx, &app.collector.shared, &app.db_path, usual);
    }
    // Only a process can end; the other subjects are described from the history.
    let alive = match &ai.target {
        Some(AiSubject::Process(pid)) => app
            .collector
            .shared
            .lock()
            .is_ok_and(|g| g.snapshot.processes.iter().any(|p| p.pid == *pid)),
        _ => true,
    };

    let kind = settings.ai_provider;
    // `None` while the first status refresh is running: nothing is claimed yet.
    let ready = ai.status.as_ref().map(|s| s.ready(kind));
    let can_send = ready == Some(true)
        && ai.dossier.is_some()
        && ai.running.is_none()
        && ai.abandoned.is_none();
    let tokens = fmt_num(estimate_tokens(&ai.outgoing(kind, lang)) as f64, 0);
    let plan = plan_line(&settings, ai.analysis_kind());
    let t = theme::current(&ctx);
    let mut send = false;

    // The question field and the fixed warning are pinned under the conversation, outside the
    // scrolled area, so that they stay visible however long the answers are. The warning is text
    // of the program, never of the model.
    if !ai.answers.is_empty() {
        egui::Panel::bottom("ai_warning").show(ui, |ui| {
            ui.add_space(4.0);
            send |= question_zone(ui, ai, can_send, &tokens, &plan);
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

        let Some(subject) = ai.target.clone() else {
            ui.label(tr!("ai.pick"));
            return;
        };
        if ai.gone && !ai.started() {
            if let Some(pid) = subject.pid() {
                ui.label(tr!("ai.gone", pid = pid));
            }
            return;
        }
        if !ai.who.is_empty() {
            ui.label(
                RichText::new(tr!("ai.target", label = &ai.who))
                    .strong()
                    .size(16.0),
            );
        }
        if !alive && ai.dossier.is_some() {
            ui.label(RichText::new(tr!("ai.ended")).weak());
        }
        // Why nothing can be sent while an abandoned request runs.
        let wait = ai.abandoned.as_ref().map(|old| match old.limit {
            Some(limit) => tr!(
                "ai.waiting_previous",
                minutes = limit.as_secs() / 60,
                seconds = old.started.elapsed().as_secs()
            ),
            None => tr!("ai.stopping_previous").to_string(),
        });
        ui.label(RichText::new(&plan).weak());
        ui.horizontal(|ui| {
            if ai.answers.is_empty() {
                let name = ai.dossier.as_ref().map_or("", |d| d.name.as_str());
                // A report has no program name: its label says the period, after a colon.
                let verb = match ai.prepared_for {
                    Some(AiSubject::Machine { .. }) => tr!("ai_report.analyze", label = name),
                    _ => tr!("ai.analyze", name = name),
                };
                let label = format!("{} {verb}", icons::SPARKLE);
                let button = egui::Button::new(RichText::new(label).strong().color(t.on_accent))
                    .fill(t.accent);
                send |= ui
                    .add_enabled(can_send, button)
                    .on_disabled_hover_text(
                        wait.clone()
                            .unwrap_or_else(|| tr!("ai.send_disabled").to_string()),
                    )
                    .clicked();
            }
            let again = if ai.started() {
                tr!("ai.new_analysis")
            } else {
                tr!("ai.refresh")
            };
            let button = egui::Button::new(format!("{} {again}", icons::ARROWS_CLOCKWISE));
            if ui
                .add(button)
                .on_hover_text(tr!("ai.new_analysis_hint"))
                .clicked()
            {
                // The next frame prepares a new dossier. A click on "Analyze" in this same frame
                // must not send the old one.
                ai.reset_for_target();
                send = false;
                ui.ctx().request_repaint();
            }
            // A still icon, not a spinner: a spinner asks for a frame every time it is drawn, and
            // the application already repaints a few times a second while a request is out.
            if let Some(wait) = &wait {
                ui.label(format!("{} {wait}", icons::CIRCLE_NOTCH));
            }
            if ai.preparing.is_some() {
                ui.label(format!("{} {}", icons::CIRCLE_NOTCH, tr!("ai.preparing")));
            }
        });
        ai_schedule::show(ui, ai, &settings);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if ai.dossier.is_some() {
                    egui::CollapsingHeader::new(tr!("ai.dossier", n = &tokens))
                        .id_salt("ai_dossier")
                        .show(ui, |ui| dossier_view(ui, ai, kind, lang));
                }
                conversation(ui, ai);
            });
    });
    if send {
        app.ai.send(&ctx, &settings, lang);
    }
}

/// What will be sent: the dossier laid out for reading, or the exact text of everything.
fn dossier_view(ui: &mut egui::Ui, ai: &mut AiUi, kind: ProviderKind, lang: Lang) {
    ui.label(RichText::new(tr!("ai.dossier_note")).weak());
    ui.horizontal(|ui| {
        ui.selectable_value(&mut ai.exact, false, tr!("ai.view.readable"));
        ui.selectable_value(&mut ai.exact, true, tr!("ai.view.exact"));
    });
    if ai.exact {
        for (title, text) in ai.outgoing(kind, lang) {
            ui.add_space(4.0);
            ui.label(theme::semibold(title));
            ui.add(egui::Label::new(RichText::new(text).monospace().small()).wrap());
        }
        return;
    }
    let Some(dossier) = &ai.dossier else { return };
    for line in dossier.text.lines() {
        if let Some(title) = line.strip_prefix('#') {
            ui.label(theme::semibold(title.trim_start_matches('#').trim()));
        } else if line.is_empty() {
            ui.add_space(4.0);
        } else {
            ui.add(egui::Label::new(readable_line(ui, line)).wrap());
        }
    }
}

/// A dossier line where the values copied from the computer are highlighted instead of being
/// fenced by markers. They are drawn as they are, never as markup.
fn readable_line(ui: &egui::Ui, line: &str) -> LayoutJob {
    let mut job = LayoutJob::default();
    for segment in segments(line) {
        let text = match segment {
            Segment::Template(text) => RichText::new(text),
            Segment::Data(value) => RichText::new(value)
                .monospace()
                .background_color(ui.visuals().extreme_bg_color),
        };
        text.append_to(
            &mut job,
            ui.style(),
            egui::FontSelection::Default,
            Align::Center,
        );
    }
    job
}

/// The answers, the request in flight and the last error.
fn conversation(ui: &mut egui::Ui, ai: &mut AiUi) {
    let scroll = std::mem::take(&mut ai.scroll_to_last);
    let last = ai.answers.len().saturating_sub(1);
    for (i, answer) in ai.answers.iter().enumerate() {
        ui.separator();
        let r = &answer.report;
        if let Some(question) = &answer.question {
            question_line(ui, question, scroll && i == last && ai.running.is_none());
            ui.label(
                RichText::new(tr!(
                    "ai.answer",
                    model = &r.model,
                    input = r.input_tokens,
                    output = r.output_tokens
                ))
                .weak(),
            );
        } else {
            ui.label(
                RichText::new(tr!(
                    "ai.report",
                    who = ai.caption(),
                    model = &r.model,
                    input = r.input_tokens,
                    output = r.output_tokens
                ))
                .weak(),
            );
        }
        if ui.small_button(tr!("ai.copy")).clicked() {
            ui.ctx().copy_text(clean_answer(&r.text));
        }
        ui.add_space(4.0);
        if answer.question.is_some() {
            markdown(ui, &r.text);
        } else {
            sheet(ui, &ai.sheet);
        }
    }
    if let Some(running) = &ai.running {
        ui.separator();
        if let Some(question) = &running.question {
            question_line(ui, question, scroll);
        }
        ui.label(format!(
            "{} {}",
            icons::CIRCLE_NOTCH,
            tr!("ai.running", n = running.started.elapsed().as_secs())
        ));
    }
    if let Some(e) = &ai.error {
        ui.separator();
        ui.label(
            RichText::new(format!(
                "{} {}",
                Level::Crit.icon(),
                tr!("ai.failed", error = error_text(e))
            ))
            .color(theme::current(ui.ctx()).crit),
        );
    }
}

/// A question of the user: their own text, drawn as it is.
fn question_line(ui: &mut egui::Ui, question: &str, scroll_here: bool) {
    let title = ui.label(theme::semibold(tr!("ai.you")));
    if scroll_here {
        title.scroll_to_me(Some(Align::TOP));
    }
    ui.add(egui::Label::new(question).wrap());
    ui.add_space(4.0);
}

/// The first answer: its summary in a card, the rest below, which can be folded.
fn sheet(ui: &mut egui::Ui, sheet: &Sheet) {
    let Some(brief) = &sheet.brief else {
        markdown(ui, &sheet.body);
        return;
    };
    let t = theme::current(ui.ctx());
    egui::Frame::new()
        .fill(t.surface_alt)
        .stroke(egui::Stroke::new(1.0, t.accent))
        .corner_radius(theme::RADIUS_CARD)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(theme::semibold(tr!("ai.brief")).size(17.0));
            markdown(ui, brief);
        });
    ui.add_space(4.0);
    if !sheet.body.is_empty() {
        egui::CollapsingHeader::new(tr!("ai.details"))
            .id_salt("ai_details")
            .default_open(true)
            .show(ui, |ui| markdown(ui, &sheet.body));
    }
}

/// Suggested questions, question field and send button. Returns whether "Send" was clicked.
fn question_zone(
    ui: &mut egui::Ui,
    ai: &mut AiUi,
    can_send: bool,
    tokens: &str,
    plan: &str,
) -> bool {
    if ai.questions_asked() >= MAX_QUESTIONS {
        ui.add(egui::Label::new(tr!("ai.limit", max = MAX_QUESTIONS)).wrap());
        return false;
    }
    let mut suggestions = ai.sheet.suggestions.clone();
    if suggestions.is_empty() {
        suggestions = [
            tr!("ai.suggest.memory"),
            tr!("ai.suggest.close"),
            tr!("ai.suggest.startup"),
        ]
        .map(String::from)
        .to_vec();
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(tr!("ai.suggestions")).weak());
        for question in suggestions {
            if ai
                .answers
                .iter()
                .any(|a| a.question.as_ref() == Some(&question))
            {
                continue;
            }
            // A click only fills the field.
            if ui
                .add_enabled(ai.running.is_none(), egui::Button::new(&question).small())
                .on_hover_text(tr!("ai.suggestion_hint"))
                .clicked()
            {
                ai.question = question;
            }
        }
    });
    let name = match ai.prepared_for {
        Some(AiSubject::Machine { .. }) => ai.caption(),
        _ => ai
            .dossier
            .as_ref()
            .map_or("", |d| d.name.as_str())
            .to_string(),
    };
    let label = ui.add(egui::Label::new(tr!("ai.ask", name = name)).wrap());
    let clicked = ui
        .horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut ai.question)
                .hint_text(tr!("ai.question_hint"))
                .desired_width((ui.available_width() - 160.0).max(120.0));
            ui.add_enabled(ai.running.is_none(), field)
                .labelled_by(label.id);
            let button = egui::Button::new(
                RichText::new(format!("{} {}", icons::ROCKET_LAUNCH, tr!("ai.send"))).strong(),
            );
            ui.add_enabled(can_send && ai.next_question().is_some(), button)
                .on_disabled_hover_text(tr!("ai.ask_disabled"))
                .clicked()
        })
        .inner;
    ui.add(
        egui::Label::new(
            RichText::new(format!(
                "{} {plan}",
                tr!(
                    "ai.cost",
                    n = ai.questions_asked() + 1,
                    max = MAX_QUESTIONS,
                    tokens = tokens
                )
            ))
            .weak(),
        )
        .wrap(),
    );
    clicked
}

/// What the scheduled analyses (`ai_schedule`) need of the page.
impl AiUi {
    /// The dossier of the page, as the user sees it, when nothing was sent yet: the subject, the
    /// name of the send button, how the page calls the subject, and the text. This is what
    /// "Send later" freezes.
    pub(super) fn frozen_dossier(&self) -> Option<(AiSubject, String, String, String)> {
        let dossier = self.dossier.as_ref()?;
        let subject = self.prepared_for.clone()?;
        (!self.started() && self.prepared_for == self.target).then(|| {
            (
                subject,
                dossier.name.clone(),
                self.who.clone(),
                dossier.text.clone(),
            )
        })
    }

    /// A request is in flight, or one that was abandoned has not ended.
    pub(super) fn is_sending(&self) -> bool {
        self.running.is_some() || self.abandoned.is_some()
    }

    /// The page holds answers: a new subject would replace them.
    pub(super) fn has_conversation(&self) -> bool {
        !self.answers.is_empty()
    }

    /// Sends the analysis that was put off, with the dossier it kept and no other: the page is
    /// pointed at its subject, and the first request leaves like one of the send button.
    pub(super) fn send_frozen(
        &mut self,
        item: &ai_schedule::ScheduledAnalysis,
        ctx: &egui::Context,
        settings: &Settings,
        lang: Lang,
    ) {
        self.target = Some(item.subject.clone());
        self.reset_for_target();
        self.who.clone_from(&item.who);
        self.dossier = Some(Dossier {
            name: item.name.clone(),
            text: item.dossier.clone(),
        });
        self.send(ctx, settings, lang);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_another_subject_stops_the_dossier_being_made() {
        let mut ai = AiUi::default();
        ai.open(AiSubject::Machine { from: 0.0, to: 1.0 });
        let flag = ai.prepare_cancel.clone();
        assert!(!flag.load(Ordering::SeqCst));
        ai.open(AiSubject::Program("a".into()));
        assert!(
            flag.load(Ordering::SeqCst),
            "the old reading is told to stop"
        );
        assert!(
            !ai.prepare_cancel.load(Ordering::SeqCst),
            "the next one starts clean"
        );
    }

    #[test]
    fn a_report_that_nobody_waits_for_reads_no_history() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("history.sqlite3");
        drop(Store::open(&db).unwrap());
        let cancel = AtomicBool::new(false);
        assert!(machine_facts(&db, (0.0, 3600.0), &cancel).is_some());
        cancel.store(true, Ordering::SeqCst);
        assert!(machine_facts(&db, (0.0, 3600.0), &cancel).is_none());
        assert!(
            machine_facts(
                &dir.path().join("none"),
                (0.0, 3600.0),
                &AtomicBool::new(false)
            )
            .is_none()
        );
    }
}
