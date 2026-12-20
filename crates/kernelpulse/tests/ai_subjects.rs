//! The AI page for every subject: a process (as before), a program, an alert, the machine over a
//! period. Opening one prepares its dossier on this computer and sends nothing; the analysis
//! that follows uses the prompt of the kind the subject asks for.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use kernelpulse::ui::{App, Tab};
use kernelpulse_ai::keys::{MemoryStore, SecretStore};
use kernelpulse_ai::subject::{AiSubject, AlertRef, AnalysisKind};
use kernelpulse_ai::{AiProvider, AiReport, ProviderKind, Turn, system_prompt};
use kernelpulse_core::analyzer::AnomalyKind;
use kernelpulse_core::lang::Lang;

#[derive(Default)]
struct Log {
    systems: Mutex<Vec<String>>,
    builds: AtomicUsize,
}

struct Fake(Arc<Log>);

impl AiProvider for Fake {
    fn converse(&self, system: &str, _: &str, _: &[Turn]) -> anyhow::Result<AiReport> {
        self.0.systems.lock().unwrap().push(system.to_string());
        Ok(AiReport {
            text: "## In short\nAll good.\n".into(),
            model: "fake-model".into(),
            input_tokens: 1,
            output_tokens: 2,
        })
    }

    fn test_connection(&self) -> anyhow::Result<String> {
        unreachable!("the AI tab never tests the connection")
    }
}

type H = Harness<'static, App>;

fn app_on(subject: AiSubject, lang: Lang) -> (App, Arc<Log>) {
    let mut settings = common::test_settings(None);
    settings.language = Some(lang);
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path());
    app.tab = Tab::Ai;
    app.ai.open(subject);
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

fn alert() -> AlertRef {
    AlertRef {
        ts: 1_700_000_000.0,
        pid: 4242,
        name: "worker.exe".into(),
        kind: AnomalyKind::MemoryLeak.label_key().into(),
    }
}

fn machine() -> AiSubject {
    AiSubject::Machine {
        from: 1_700_000_000.0,
        to: 1_700_003_600.0,
    }
}

fn settle(h: &mut H) {
    for _ in 0..30 {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn dossier(h: &H) -> String {
    h.state().ai.dossier().expect("a dossier").to_string()
}

fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

#[test]
fn a_process_keeps_its_dossier_and_its_label() {
    let (app, log) = app_on(AiSubject::Process(801), Lang::En);
    let mut h = common::harness(app);
    settle(&mut h);
    let text = dossier(&h);
    assert!(text.starts_with("# Process dossier (PID 801)"), "{text}");
    assert!(text.contains("## Identity"), "{text}");
    assert!(shown(&h, "firefox (PID 801)"));
    assert!(shown(&h, "Analyze firefox"));
    assert_eq!(log.builds.load(Ordering::SeqCst), 0);
}

#[test]
fn a_program_is_prepared_without_sending_anything() {
    let (app, log) = app_on(AiSubject::Program("firefox".into()), Lang::En);
    let mut h = common::harness(app);
    settle(&mut h);
    let text = dossier(&h);
    assert!(text.starts_with("# Program dossier"), "{text}");
    assert!(text.contains("firefox"), "{text}");
    assert!(shown(&h, "Program firefox"));
    assert!(shown(&h, "Analyze firefox"));
    assert!(!shown(&h, "This process has ended"));
    assert_eq!(log.builds.load(Ordering::SeqCst), 0);
}

#[test]
fn an_alert_is_explained_from_the_alert_alone() {
    // The process of the alert (PID 4242) is not running: the dossier is made all the same.
    let (app, log) = app_on(AiSubject::Alert(alert()), Lang::En);
    let mut h = common::harness(app);
    settle(&mut h);
    let text = dossier(&h);
    assert!(text.starts_with("# Alert dossier"), "{text}");
    assert!(text.contains("Probable memory leak"), "{text}");
    assert!(shown(&h, "Alert: Probable memory leak on worker.exe"));
    assert!(!shown(&h, "This process has ended"));
    assert_eq!(log.builds.load(Ordering::SeqCst), 0);
}

#[test]
fn the_machine_over_a_period_is_prepared_too() {
    let (app, _) = app_on(machine(), Lang::En);
    let mut h = common::harness(app);
    settle(&mut h);
    let text = dossier(&h);
    assert!(text.starts_with("# Machine report dossier"), "{text}");
    // The button names the period, with the verb the way a sentence reads.
    assert!(shown(&h, "Analyze: report of "), "the button");
    assert!(!shown(&h, "Analyze Report on the machine"));
}

#[test]
fn the_labels_follow_the_language() {
    let (app, _) = app_on(AiSubject::Program("firefox".into()), Lang::Fr);
    let mut h = common::harness(app);
    settle(&mut h);
    assert!(shown(&h, "Programme firefox"));
    let (app, _) = app_on(machine(), Lang::Fr);
    let mut h = common::harness(app);
    settle(&mut h);
    assert!(shown(&h, "Analyser : point du "), "the button");
}

#[test]
fn the_sentences_around_a_machine_report_name_it_short() {
    // The button keeps the long label; the footer and the follow-up read as sentences.
    for (lang, button, footer, ask, long) in [
        (
            Lang::En,
            "Analyze: report of ",
            "Report for the machine",
            "Ask another question about the machine",
            ["Report for report of", "about report of"],
        ),
        (
            Lang::Fr,
            "Analyser : point du ",
            "Rapport pour la machine",
            "Poser une autre question sur la machine",
            ["Rapport pour point du", "sur point du"],
        ),
    ] {
        let (app, _) = app_on(machine(), lang);
        let mut h = common::harness(app);
        settle(&mut h);
        assert!(shown(&h, button), "the button keeps the long label");
        h.query_all_by_label_contains(button)
            .next()
            .unwrap()
            .click();
        for _ in 0..200 {
            h.step();
            if shown(&h, footer) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(shown(&h, footer), "{lang:?}: the footer");
        assert!(shown(&h, ask), "{lang:?}: the follow-up");
        for text in long {
            assert!(!shown(&h, text), "{lang:?}: {text}");
        }
    }
}

#[test]
fn the_analysis_uses_the_prompt_of_the_kind_of_its_subject() {
    for (subject, kind) in [
        (AiSubject::Process(801), AnalysisKind::Sheet),
        (AiSubject::Program("firefox".into()), AnalysisKind::Sheet),
        (AiSubject::Alert(alert()), AnalysisKind::Alert),
        (machine(), AnalysisKind::Report),
    ] {
        let (app, log) = app_on(subject.clone(), Lang::En);
        let mut h = common::harness(app);
        settle(&mut h);
        h.query_all_by_label_contains("Analyze")
            .next()
            .unwrap_or_else(|| panic!("an analyze button for {subject:?}"))
            .click();
        for _ in 0..200 {
            h.step();
            if !log.systems.lock().unwrap().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let sent = log.systems.lock().unwrap().clone();
        assert_eq!(sent, vec![system_prompt(Lang::En, kind)], "{subject:?}");
    }
}

#[test]
fn opening_another_subject_forgets_the_dossier_of_the_first() {
    let (app, _) = app_on(AiSubject::Program("firefox".into()), Lang::En);
    let mut h = common::harness(app);
    settle(&mut h);
    assert!(dossier(&h).starts_with("# Program dossier"));
    h.state_mut().ai.open(machine());
    h.step();
    assert!(
        h.state().ai.dossier().is_none() || !dossier(&h).starts_with("# Program dossier"),
        "the old dossier must not stay"
    );
    settle(&mut h);
    assert!(dossier(&h).starts_with("# Machine report dossier"));
}

#[test]
fn the_target_is_the_subject_that_was_opened() {
    let mut ui = kernelpulse::ui::App::new_for_test(
        common::test_settings(None),
        common::fixture_snapshot(),
        common::temp_db_path(),
    );
    assert_eq!(ui.ai.target, None);
    ui.ai.open(AiSubject::Process(801));
    assert_eq!(ui.ai.target, Some(AiSubject::Process(801)));
    ui.ai.open(AiSubject::Program("a".into()));
    assert_eq!(ui.ai.target, Some(AiSubject::Program("a".into())));
}

/// A history with one busy program in the last hour before the fixture's present, and one alert.
fn history_db() -> std::path::PathBuf {
    use kernelpulse_core::analyzer::{Anomaly, Severity};
    use kernelpulse_core::history::store::Store;
    let path = common::temp_db_path();
    let mut store = Store::open(&path).expect("database");
    for t in 0..20 {
        let mut snap = common::fixture_snapshot();
        snap.system.ts = common::FIXTURE_TS - 1800.0 + f64::from(t) * 30.0;
        for p in &mut snap.processes {
            if p.name == "firefox" {
                p.cpu = 90.0;
            }
        }
        store.record_snapshot(&snap, 5).expect("snapshot");
    }
    store
        .record_anomalies(&[Anomaly {
            pid: 801,
            name: "firefox".into(),
            kind: AnomalyKind::MemoryHog,
            severity: Severity::Warning,
            message: "m".into(),
            since: common::FIXTURE_TS - 600.0,
        }])
        .expect("anomaly");
    path
}

#[test]
fn the_machine_dossier_is_made_from_the_history_of_the_period() {
    let mut settings = common::test_settings(None);
    settings.language = Some(Lang::En);
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), history_db());
    app.tab = Tab::Ai;
    app.ai.open(AiSubject::Machine {
        from: common::FIXTURE_TS - 3600.0,
        to: common::FIXTURE_TS,
    });
    let mut h = common::harness(app);
    settle(&mut h);
    let text = dossier(&h);
    assert!(text.contains("## System over the period"), "{text}");
    assert!(text.contains("## Biggest consumers"), "{text}");
    assert!(text.contains("firefox"), "{text}");
    assert!(text.contains("Excessive memory"), "{text}");
    // Dates are local, each with its offset: `2023-11-14 22:13 +00:00`.
    let from = text
        .lines()
        .find_map(|l| l.strip_prefix("- From: "))
        .expect("the start of the period");
    let (date, offset) = from.rsplit_once(' ').expect("an offset");
    assert_eq!(date.len(), "2023-11-14 22:13".len(), "{from}");
    assert!(
        offset.len() == 6 && (offset.starts_with('+') || offset.starts_with('-')),
        "{from}"
    );
}

#[test]
fn a_machine_dossier_without_a_database_says_the_history_is_missing() {
    let (app, _) = app_on(machine(), Lang::En);
    let mut h = common::harness(app);
    settle(&mut h);
    let text = dossier(&h);
    assert!(text.contains("- History: not available"), "{text}");
}
