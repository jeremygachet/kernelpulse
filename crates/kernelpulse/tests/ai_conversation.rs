//! The AI tab: the analysis in one click, then the conversation. What leaves the computer, when,
//! and what the page shows of it.

mod common;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::accesskit::Role;
use eframe::egui::{Key, OutputCommand};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use kernelpulse::i18n;
use kernelpulse::ui::{App, Tab};
use kernelpulse_ai::keys::{MemoryStore, SecretStore};
use kernelpulse_ai::subject::{AiSubject, AnalysisKind};
use kernelpulse_ai::{AiError, AiProvider, AiReport, ProviderKind, Turn, system_prompt};
use kernelpulse_core::lang::Lang;

const SHEET: &str = "\
## In short
A web browser, behaving as usual.

## What it is
Firefox, by Mozilla.

## Going further
- Why so many tabs?
- Can I limit its memory?
";

/// One request received by the fake provider.
#[derive(Debug, Clone)]
struct Request {
    system: String,
    dossier: String,
    turns: Vec<Turn>,
}

#[derive(Default)]
struct Log {
    /// Providers built: nothing can be sent without one.
    builds: AtomicUsize,
    requests: Mutex<Vec<Request>>,
    /// The next request fails.
    fail_next: Mutex<bool>,
}

impl Log {
    fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    fn last(&self) -> Request {
        self.requests.lock().unwrap().last().cloned().unwrap()
    }
}

struct Fake(Arc<Log>);

impl AiProvider for Fake {
    fn converse(&self, system: &str, dossier: &str, turns: &[Turn]) -> anyhow::Result<AiReport> {
        self.0.requests.lock().unwrap().push(Request {
            system: system.into(),
            dossier: dossier.into(),
            turns: turns.to_vec(),
        });
        if std::mem::take(&mut *self.0.fail_next.lock().unwrap()) {
            return Err(AiError::Timeout.into());
        }
        let text = match turns.len() {
            0 => SHEET.to_string(),
            n => format!("Answer number {}.", n / 2),
        };
        Ok(AiReport {
            text,
            model: "fake-model".into(),
            input_tokens: 10,
            output_tokens: 20,
        })
    }

    fn test_connection(&self) -> anyhow::Result<String> {
        unreachable!("the AI tab never tests the connection")
    }
}

fn ai_app(lang: Lang) -> (App, Arc<Log>) {
    let mut settings = common::test_settings(None);
    settings.language = Some(lang);
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path());
    app.tab = Tab::Ai;
    app.ai.open(AiSubject::Process(801));
    let store = Arc::new(MemoryStore::default());
    store.set(ProviderKind::ClaudeApi, "sk-test").unwrap();
    app.ai.set_store(store);
    let log = Arc::new(Log::default());
    let l = log.clone();
    app.ai.set_provider_builder(Arc::new(move |_, _| {
        l.builds.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(Fake(l.clone())) as Box<dyn AiProvider>)
    }));
    (app, log)
}

type H = Harness<'static, App>;

fn wait_until(h: &mut H, what: &str, cond: impl Fn(&H) -> bool) {
    // `step`, not `run`: a running request shows a spinner, which keeps repainting.
    for _ in 0..500 {
        h.step();
        if cond(h) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for: {what}");
}

fn text_of<'t>(node: &impl NodeT<'t>) -> String {
    let n = node.accesskit_node();
    n.value().or_else(|| n.label()).unwrap_or_default()
}

fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// Whether the button whose text ends with `label` exists and can be clicked.
fn enabled(h: &H, label: &str) -> bool {
    h.query_all_by_role(Role::Button)
        .any(|b| text_of(&b).ends_with(label) && !b.accesskit_node().is_disabled())
}

fn click(h: &mut H, label: &str) {
    wait_until(h, label, |h| enabled(h, label));
    h.query_all_by_role(Role::Button)
        .find(|b| text_of(b).ends_with(label))
        .expect("the button")
        .click();
    h.step();
    h.step();
}

/// Clicks "Analyze firefox" and waits for the sheet.
fn analyze(h: &mut H) {
    click(h, "Analyze firefox");
    wait_until(h, "the sheet", |h| shown(h, "Report for"));
}

/// The text put in the clipboard by the button whose text ends with `label`.
fn copied_by(h: &mut H, label: &str) -> String {
    h.query_all_by_role(Role::Button)
        .find(|b| text_of(b).ends_with(label))
        .expect("the copy button")
        .click();
    for _ in 0..5 {
        h.step();
        for command in &h.output().platform_output.commands {
            if let OutputCommand::CopyText(text) = command {
                return text.clone();
            }
        }
    }
    panic!("{label} copied nothing");
}

fn type_question(h: &mut H, text: &str) {
    h.get_by_role(Role::TextInput).focus();
    h.step();
    h.get_by_role(Role::TextInput).type_text(text);
    h.step();
    h.step();
}

fn ask(h: &mut H, log: &Log, text: &str) {
    let answered = log.count();
    type_question(h, text);
    click(h, "Send");
    wait_until(h, "the answer", |h| {
        log.count() == answered + 1 && !h.state().ai.is_running()
    });
}

#[test]
fn opening_the_page_prepares_the_dossier_and_sends_nothing() {
    let (app, log) = ai_app(Lang::En);
    let mut h = common::harness(app);
    wait_until(&mut h, "the analysis is possible", |h| {
        enabled(h, "Analyze firefox")
    });
    for _ in 0..20 {
        h.step();
    }
    assert!(h.state().ai.dossier().unwrap().contains("firefox"));
    assert_eq!(log.builds.load(Ordering::SeqCst), 0, "a provider was built");
    assert_eq!(log.count(), 0);
}

#[test]
fn one_click_sends_exactly_the_dossier_that_can_be_read() {
    let (app, log) = ai_app(Lang::En);
    let mut h = common::harness(app);
    h.run();
    h.get_by_label_contains("See what will be sent").click();
    h.run();
    h.get_by_label("Exact text").click();
    h.run();
    let dossier = h.state().ai.dossier().unwrap().to_string();
    assert!(dossier.contains("<<<UNTRUSTED_DATA"), "{dossier}");
    h.get_by_label(&dossier);
    h.get_by_label(&system_prompt(Lang::En, AnalysisKind::Sheet));

    analyze(&mut h);
    assert_eq!(log.count(), 1);
    let sent = log.last();
    assert_eq!(sent.dossier, dossier);
    assert_eq!(sent.system, system_prompt(Lang::En, AnalysisKind::Sheet));
    assert!(sent.turns.is_empty());
    // The summary and the rest of the sheet are shown.
    assert!(shown(&h, "A web browser, behaving as usual."));
    assert!(shown(&h, "Firefox, by Mozilla."));
}

#[test]
fn readable_dossier_has_no_marker_and_says_so() {
    let (app, _) = ai_app(Lang::En);
    let mut h = common::harness(app);
    h.run();
    h.get_by_label_contains("See what will be sent").click();
    h.run();
    assert!(shown(&h, "Process dossier"));
    assert!(shown(&h, "- Name: firefox"));
    assert!(!shown(&h, "UNTRUSTED_DATA"));
    assert!(shown(&h, "technical markers"));
    // The estimate is announced as one.
    assert!(shown(&h, "\u{2248}"));
}

#[test]
fn a_suggested_question_only_fills_the_field() {
    let (app, log) = ai_app(Lang::En);
    let mut h = common::harness(app);
    analyze(&mut h);
    click(&mut h, "Can I limit its memory?");
    for _ in 0..20 {
        h.step();
    }
    assert_eq!(h.state().ai.question(), "Can I limit its memory?");
    assert_eq!(log.count(), 1, "a suggestion sent a request");
    assert!(
        h.state().pending.is_none(),
        "a suggestion started an action"
    );
}

#[test]
fn fixed_suggestions_replace_missing_ones() {
    for lang in [Lang::En, Lang::Fr] {
        let (mut app, _) = ai_app(lang);
        app.ai.set_result(
            "firefox (PID 801)".into(),
            Ok(AiReport {
                text: "A browser.".into(),
                model: "m".into(),
                input_tokens: 1,
                output_tokens: 1,
            }),
        );
        let mut h = common::harness(app);
        h.run();
        for key in [
            "ai.suggest.memory",
            "ai.suggest.close",
            "ai.suggest.startup",
        ] {
            h.get_by_role_and_label(Role::Button, i18n::lookup(lang, key).expect(key));
        }
    }
}

#[test]
fn every_question_carries_the_frozen_dossier_and_all_the_turns() {
    let (app, log) = ai_app(Lang::En);
    let mut h = common::harness(app);
    analyze(&mut h);
    let dossier = log.last().dossier;
    // The process changes meanwhile: the conversation keeps the dossier that was read.
    h.state()
        .collector
        .shared
        .lock()
        .unwrap()
        .snapshot
        .processes
        .iter_mut()
        .for_each(|p| p.cpu = 99.0);
    ask(&mut h, &log, "first question");
    ask(&mut h, &log, "second question");
    assert_eq!(log.count(), 3);
    let sent = log.last();
    assert_eq!(sent.dossier, dossier);
    assert_eq!(
        sent.turns,
        [
            Turn::assistant(SHEET),
            Turn::user("first question"),
            Turn::assistant("Answer number 1."),
            Turn::user("second question"),
        ]
    );
    for text in [
        "first question",
        "Answer number 1.",
        "second question",
        "Answer number 2.",
    ] {
        assert!(shown(&h, text), "{text}");
    }
    let warning = i18n::lookup(Lang::En, "safety.ai_warning").unwrap();
    h.get_by_label_contains(warning);
}

#[test]
fn the_question_being_typed_is_part_of_the_exact_text() {
    let (app, _) = ai_app(Lang::En);
    let mut h = common::harness(app);
    analyze(&mut h);
    type_question(&mut h, "why <<<so>>> slow?");
    h.get_by_label_contains("See what will be sent").click();
    h.run();
    h.get_by_label("Exact text").click();
    h.run();
    assert!(shown(&h, "why < < <so> > > slow?"));
}

#[test]
fn the_enter_key_sends_nothing() {
    let (app, log) = ai_app(Lang::En);
    let mut h = common::harness(app);
    analyze(&mut h);
    type_question(&mut h, "a question");
    h.key_press(Key::Enter);
    for _ in 0..20 {
        h.step();
    }
    assert_eq!(log.count(), 1);
    assert_eq!(h.state().ai.question(), "a question");
}

#[test]
fn the_conversation_stops_at_ten_questions() {
    let (app, log) = ai_app(Lang::En);
    let mut h = common::harness(app);
    analyze(&mut h);
    for i in 1..=10 {
        assert!(shown(&h, &format!("Question {i} of 10")), "question {i}");
        ask(&mut h, &log, "again?");
    }
    h.run();
    assert_eq!(log.count(), 11);
    assert!(!enabled(&h, "Send"), "an eleventh question can be sent");
    assert!(h.query_all_by_role(Role::TextInput).next().is_none());
    assert!(shown(&h, "limit of 10 questions"));
}

#[test]
fn a_new_analysis_refreshes_the_dossier_and_empties_the_thread() {
    let (app, log) = ai_app(Lang::En);
    let mut h = common::harness(app);
    analyze(&mut h);
    ask(&mut h, &log, "first question");
    let before = h.state().ai.dossier().unwrap().to_string();
    h.state()
        .collector
        .shared
        .lock()
        .unwrap()
        .snapshot
        .processes
        .iter_mut()
        .for_each(|p| p.cpu = 99.0);
    click(&mut h, "New analysis");
    h.run();
    assert!(!shown(&h, "first question"));
    assert!(!shown(&h, "Report for"));
    assert_ne!(h.state().ai.dossier().unwrap(), before);
    assert_eq!(log.count(), 2, "a new analysis was sent without a click");
    analyze(&mut h);
    assert!(log.last().turns.is_empty());
}

#[test]
fn the_conversation_is_lost_when_the_process_changes() {
    let (app, log) = ai_app(Lang::En);
    let mut h = common::harness(app);
    analyze(&mut h);
    ask(&mut h, &log, "first question");
    h.state_mut().ai.open(AiSubject::Process(900));
    h.run();
    assert!(!shown(&h, "first question"));
    assert!(!shown(&h, "Report for"));
    click(&mut h, "Analyze code");
    wait_until(&mut h, "the second analysis", |_| log.count() == 3);
    assert!(log.last().turns.is_empty());
    assert!(log.last().dossier.contains("(PID 900)"));
}

/// Figures read long ago are not sent: a dossier nobody used is made again on the next opening.
#[test]
fn an_unused_dossier_is_refreshed_when_the_page_is_opened_again() {
    let (app, log) = ai_app(Lang::En);
    let mut h = common::harness(app);
    h.run();
    let before = h.state().ai.dossier().unwrap().to_string();
    h.state_mut().tab = Tab::Processes;
    h.run();
    h.state()
        .collector
        .shared
        .lock()
        .unwrap()
        .snapshot
        .processes
        .iter_mut()
        .for_each(|p| p.cpu = 99.0);
    h.state_mut().tab = Tab::Ai;
    h.run();
    assert_ne!(h.state().ai.dossier().unwrap(), before);
    // A conversation, on the other hand, survives a look at another page.
    analyze(&mut h);
    h.state_mut().tab = Tab::Processes;
    h.run();
    h.state_mut().tab = Tab::Ai;
    h.run();
    assert!(shown(&h, "Report for"));
    assert_eq!(h.state().ai.dossier().unwrap(), log.last().dossier);
}

#[test]
fn a_failed_question_goes_back_to_the_field() {
    let (app, log) = ai_app(Lang::En);
    let mut h = common::harness(app);
    analyze(&mut h);
    *log.fail_next.lock().unwrap() = true;
    ask(&mut h, &log, "first question");
    assert!(shown(&h, "Analysis failed"));
    assert_eq!(h.state().ai.question(), "first question");
    // Sent again, it appears once in the conversation.
    click(&mut h, "Send");
    wait_until(&mut h, "the answer", |h| shown(h, "Answer number 1."));
    assert_eq!(
        log.last().turns,
        [Turn::assistant(SHEET), Turn::user("first question")]
    );
}

#[test]
fn the_dossier_can_be_prepared_on_a_worker() {
    let (mut app, log) = ai_app(Lang::En);
    app.ai.set_prepare_inline(false);
    let mut h = common::harness(app);
    wait_until(&mut h, "the dossier is ready", |h| {
        h.state().ai.dossier().is_some()
    });
    analyze(&mut h);
    assert_eq!(log.count(), 1);
}

/// How a fake provider reacts when its request is abandoned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Like the HTTP providers: goes on until the server answers.
    Http,
    /// Like the Claude Code command: stops when asked.
    Cli,
}

/// A server the test controls, and what it saw.
#[derive(Default)]
struct Gate {
    open: AtomicBool,
    started: AtomicUsize,
    now: AtomicUsize,
    /// Most requests seen at the same time.
    most: AtomicUsize,
    stopped: AtomicUsize,
}

struct Slow {
    kind: Kind,
    gate: Arc<Gate>,
    cancel: Arc<AtomicBool>,
}

impl AiProvider for Slow {
    fn converse(&self, _: &str, _: &str, _: &[Turn]) -> anyhow::Result<AiReport> {
        let g = &self.gate;
        let n = g.started.fetch_add(1, Ordering::SeqCst) + 1;
        let now = g.now.fetch_add(1, Ordering::SeqCst) + 1;
        g.most.fetch_max(now, Ordering::SeqCst);
        let start = std::time::Instant::now();
        let mut stopped = false;
        while !g.open.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(30) {
            if self.kind == Kind::Cli && self.cancel.load(Ordering::SeqCst) {
                g.stopped.fetch_add(1, Ordering::SeqCst);
                stopped = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        g.now.fetch_sub(1, Ordering::SeqCst);
        anyhow::ensure!(!stopped, "abandoned");
        Ok(AiReport {
            text: format!("Answer of request {n}."),
            model: "slow".into(),
            input_tokens: 1,
            output_tokens: 1,
        })
    }

    fn test_connection(&self) -> anyhow::Result<String> {
        unreachable!("the AI tab never tests the connection")
    }

    fn set_cancel(&mut self, cancel: Arc<AtomicBool>) {
        self.cancel = cancel;
    }
}

/// Abandons a request with `abandon`, then analyses `next`. One request at a time, whatever
/// happens, and the abandoned one leaves no trace on the page.
fn abandon_then_analyze(kind: Kind, abandon: fn(&mut H), next: &str) {
    let (mut app, _) = ai_app(Lang::En);
    let gate = Arc::new(Gate::default());
    let g = gate.clone();
    app.ai.set_provider_builder(Arc::new(move |_, _| {
        Ok(Box::new(Slow {
            kind,
            gate: g.clone(),
            cancel: Arc::default(),
        }) as Box<dyn AiProvider>)
    }));
    let mut h = common::harness(app);
    click(&mut h, "Analyze firefox");
    wait_until(&mut h, "the request left", |_| {
        gate.started.load(Ordering::SeqCst) == 1
    });
    abandon(&mut h);
    h.step();
    h.step();
    let waiting = "The abandoned request cannot be interrupted.";
    match kind {
        Kind::Http => {
            // It cannot be interrupted: nothing else can be sent until it ends, and the page
            // says why and for how long at most.
            for _ in 0..20 {
                h.step();
                assert!(shown(&h, waiting), "{kind:?} {next}");
                assert!(shown(&h, "in 10 minutes at most ("), "{kind:?} {next}");
                assert!(!enabled(&h, next), "{kind:?} {next}");
            }
            // The greyed button gives the reason too, in its tooltip.
            h.get_by_label_contains(next).hover();
            wait_until(&mut h, "the tooltip", |h| {
                h.query_all_by_label_contains(waiting).count() >= 2
            });
            assert!(!shown(&h, "The dossier must be ready"));
            assert_eq!(gate.started.load(Ordering::SeqCst), 1);
            gate.open.store(true, Ordering::SeqCst);
        }
        Kind::Cli => wait_until(&mut h, "the command is stopped", |_| {
            gate.stopped.load(Ordering::SeqCst) == 1
        }),
    }
    wait_until(&mut h, next, |h| enabled(h, next));
    assert!(!shown(&h, waiting));
    for text in ["Answer of request 1.", "Analysis failed", "Report for"] {
        assert!(!shown(&h, text), "{text} {kind:?} {next}");
    }
    gate.open.store(true, Ordering::SeqCst);
    click(&mut h, next);
    wait_until(&mut h, "the new answer", |h| {
        shown(h, "Answer of request 2.")
    });
    assert_eq!(gate.most.load(Ordering::SeqCst), 1, "two requests at once");
}

#[test]
fn a_new_analysis_abandons_the_request_in_progress() {
    for kind in [Kind::Http, Kind::Cli] {
        abandon_then_analyze(kind, |h| click(h, "New analysis"), "Analyze firefox");
    }
}

#[test]
fn changing_process_abandons_the_request_in_progress() {
    for kind in [Kind::Http, Kind::Cli] {
        abandon_then_analyze(
            kind,
            |h| h.state_mut().ai.open(AiSubject::Process(900)),
            "Analyze code",
        );
    }
}

/// Abandoning twice must not forget the first request.
#[test]
fn abandoning_again_still_waits_for_the_request() {
    abandon_then_analyze(
        Kind::Http,
        |h| {
            h.state_mut().ai.open(AiSubject::Process(900));
            h.step();
            h.state_mut().ai.open(AiSubject::Process(801));
            h.step();
            click(h, "Refresh the dossier");
        },
        "Analyze firefox",
    );
}

#[test]
fn the_new_analysis_button_says_that_the_request_is_abandoned() {
    for (lang, words) in [
        (Lang::En, ["abandoned", "API", "wait"]),
        (Lang::Fr, ["abandonnée", "API", "attendre"]),
    ] {
        let hint = i18n::lookup(lang, "ai.new_analysis_hint").unwrap();
        for word in words {
            assert!(hint.contains(word), "{word}: {hint}");
        }
    }
    let wait = i18n::lookup(Lang::Fr, "ai.waiting_previous").unwrap();
    assert!(
        wait.contains("{minutes}") && wait.contains("{seconds}"),
        "{wait}"
    );
}

/// What is copied is what was read.
#[test]
fn the_copied_answer_has_no_hidden_character() {
    let (mut app, _) = ai_app(Lang::En);
    app.ai.set_result(
        "firefox (PID 801)".into(),
        Ok(AiReport {
            text: "Run a\u{202e}b\nthen\u{200b}c\nall:\n\tmake\tx".into(),
            model: "m".into(),
            input_tokens: 1,
            output_tokens: 1,
        }),
    );
    let mut h = common::harness(app);
    h.run();
    // Tabs are kept: a Makefile or tab-separated text must still work once pasted.
    assert_eq!(
        copied_by(&mut h, "Copy the answer"),
        "Run a b\nthen c\nall:\n\tmake\tx"
    );
}

/// The header says once that nothing leaves without a click.
#[test]
fn the_privacy_sentence_appears_once() {
    for (lang, sentence) in [
        (Lang::En, "Nothing is sent"),
        (Lang::Fr, "Rien n'est envoyé"),
    ] {
        let (app, _) = ai_app(lang);
        let mut h = common::harness(app);
        h.run();
        assert_eq!(
            h.query_all_by_label_contains(sentence).count(),
            1,
            "{lang:?}"
        );
    }
}

#[test]
fn a_code_block_can_be_copied() {
    let (mut app, _) = ai_app(Lang::En);
    app.ai.set_result(
        "firefox (PID 801)".into(),
        Ok(AiReport {
            text: "Run this:\n```powershell\nGet-Process firefox\nGet-Date\n```".into(),
            model: "m".into(),
            input_tokens: 1,
            output_tokens: 1,
        }),
    );
    let mut h = common::harness(app);
    h.run();
    h.get_by_label("Get-Process firefox\nGet-Date");
    assert_eq!(copied_by(&mut h, "Copy"), "Get-Process firefox\nGet-Date");
}
