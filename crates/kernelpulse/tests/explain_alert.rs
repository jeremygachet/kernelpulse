//! "Explain this alert": a button on every alert of Problems and of History, also when the
//! process has no PID or is gone, opens the AI page on that alert; the dossier is made from the
//! history alone and keeps private data out.

mod common;

use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use kernelpulse::ui::{App, Tab, local_time};
use kernelpulse_ai::subject::{AiSubject, AlertRef};
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::history::store::Store;
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{ProcEvent, ProcEventKind, Snapshot, now_ts};

type H = Harness<'static, App>;

fn anomaly(pid: u32, name: &str, kind: AnomalyKind) -> Anomaly {
    Anomaly {
        pid,
        name: name.into(),
        kind,
        severity: Severity::Warning,
        message: "injected anomaly".into(),
        since: common::FIXTURE_TS - 60.0,
    }
}

fn app_with(lang: Lang, db: std::path::PathBuf, anomalies: Vec<Anomaly>) -> App {
    let mut settings = common::test_settings(None);
    settings.language = Some(lang);
    let app = App::new_for_test(settings, common::fixture_snapshot(), db);
    app.collector
        .shared
        .lock()
        .unwrap()
        .analyzer
        .active
        .extend(anomalies);
    app
}

fn settle(h: &mut H) {
    for _ in 0..40 {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The "Explain this alert" buttons: each one is named after its alert, so they are found by the
/// beginning of their name.
fn buttons(h: &H, label: &str) -> usize {
    h.query_all_by_label_contains(label).count()
}

#[test]
fn every_alert_of_problems_has_an_explain_button_even_without_a_process() {
    for (lang, label) in [
        (Lang::En, "Explain this alert"),
        (Lang::Fr, "Expliquer cette alerte"),
    ] {
        let mut app = app_with(
            lang,
            common::temp_db_path(),
            vec![
                // Running process.
                anomaly(801, "firefox", AnomalyKind::MemoryHog),
                // A PID nobody has now.
                anomaly(9_999, "gone.exe", AnomalyKind::MemoryLeak),
                // An alert that is not about one process.
                anomaly(0, "newcomer.exe", AnomalyKind::NewApplication),
            ],
        );
        app.tab = Tab::Problems;
        let mut h = common::harness(app);
        h.run();
        assert_eq!(buttons(&h, label), 3, "{lang:?}");
    }
}

#[test]
fn every_explain_button_is_named_after_its_alert() {
    for (lang, label, kind) in [
        (Lang::En, "Explain this alert", "Excessive memory"),
        (Lang::Fr, "Expliquer cette alerte", "Mémoire excessive"),
    ] {
        let mut app = app_with(
            lang,
            common::temp_db_path(),
            vec![
                anomaly(801, "firefox", AnomalyKind::MemoryHog),
                Anomaly {
                    since: common::FIXTURE_TS - 3_600.0,
                    ..anomaly(1_020, "docker", AnomalyKind::MemoryHog)
                },
            ],
        );
        app.tab = Tab::Problems;
        let mut h = common::harness(app);
        h.run();
        let time = |since: f64| local_time::format_local(since, "%d/%m %H:%M:%S");
        let expected = [
            format!(
                "{label}: firefox, {kind}, {}",
                time(common::FIXTURE_TS - 60.0)
            ),
            format!(
                "{label}: docker, {kind}, {}",
                time(common::FIXTURE_TS - 3_600.0)
            ),
        ];
        for name in &expected {
            assert_eq!(h.query_all_by_label(name).count(), 1, "{lang:?}: {name}");
        }
    }
}

#[test]
fn the_buttons_of_the_history_are_named_after_their_alert_too() {
    let db = common::temp_db_path();
    let since = now_ts() - 30.0;
    Store::open(&db)
        .unwrap()
        .record_anomalies(&[Anomaly {
            since,
            ..anomaly(9_999, "gone.exe", AnomalyKind::MemoryLeak)
        }])
        .unwrap();
    let mut app = app_with(Lang::En, db, vec![]);
    app.tab = Tab::History;
    let mut h = common::harness(app);
    for _ in 0..100 {
        h.step();
        if h.query_by_label_contains("Past anomalies (1)").is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    h.get_by_label_contains("Past anomalies (1)").click();
    settle(&mut h);
    let name = format!(
        "Explain this alert: gone.exe, Probable memory leak, {}",
        local_time::format_local(since, "%d/%m %H:%M:%S")
    );
    assert_eq!(h.query_all_by_label(&name).count(), 1);
}

#[test]
fn the_button_opens_the_alert_on_the_ai_page() {
    let mut app = app_with(
        Lang::En,
        common::temp_db_path(),
        vec![anomaly(0, "newcomer.exe", AnomalyKind::NewApplication)],
    );
    app.tab = Tab::Problems;
    let mut h = common::harness(app);
    h.run();
    h.get_by_label_contains("Explain this alert").click();
    h.run();
    assert_eq!(h.state().tab, Tab::Ai);
    assert_eq!(
        h.state().ai.target,
        Some(AiSubject::Alert(AlertRef {
            ts: common::FIXTURE_TS - 60.0,
            pid: 0,
            name: "newcomer.exe".into(),
            kind: AnomalyKind::NewApplication.label_key().into(),
        }))
    );
}

#[test]
fn the_button_of_a_gone_process_still_opens_the_alert() {
    let mut app = app_with(
        Lang::En,
        common::temp_db_path(),
        vec![anomaly(9_999, "gone.exe", AnomalyKind::MemoryLeak)],
    );
    app.tab = Tab::Problems;
    let mut h = common::harness(app);
    h.run();
    h.get_by_label_contains("Explain this alert").click();
    h.run();
    assert!(matches!(h.state().ai.target, Some(AiSubject::Alert(_))));
}

#[test]
fn every_alert_of_history_has_an_explain_button() {
    let db = common::temp_db_path();
    let since = now_ts() - 30.0;
    {
        let mut store = Store::open(&db).unwrap();
        store
            .record_anomalies(&[
                Anomaly {
                    since,
                    ..anomaly(0, "system-wide", AnomalyKind::SustainedCpu)
                },
                Anomaly {
                    since: since - 5.0,
                    ..anomaly(9_999, "gone.exe", AnomalyKind::MemoryLeak)
                },
            ])
            .unwrap();
    }
    let mut app = app_with(Lang::En, db.clone(), vec![]);
    app.tab = Tab::History;
    let mut h = common::harness(app);
    for _ in 0..100 {
        h.step();
        if h.query_by_label_contains("Past anomalies (2)").is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    h.get_by_label_contains("Past anomalies (2)").click();
    settle(&mut h);
    assert_eq!(buttons(&h, "Explain this alert"), 2);
    h.query_all_by_label_contains("Explain this alert")
        .next()
        .unwrap()
        .click();
    h.run();
    assert_eq!(h.state().tab, Tab::Ai);
    let Some(AiSubject::Alert(a)) = h.state().ai.target.clone() else {
        panic!("an alert was expected");
    };
    assert!(a.name == "system-wide" || a.name == "gone.exe");
    let _ = std::fs::remove_file(&db);
}

// ---------------------------------------------------------------------------------------------
// The dossier, from the history

fn event(ts: f64, name: &str, kind: ProcEventKind, parent: &str, cmd: &str) -> ProcEvent {
    ProcEvent {
        ts,
        pid: 9_999,
        name: name.into(),
        kind,
        lifetime: 12.0,
        cmd: cmd.into(),
        parent: parent.into(),
    }
}

fn seeded_db(name: &str, ts: f64) -> std::path::PathBuf {
    let db = common::temp_db_path();
    let mut store = Store::open(&db).unwrap();
    store
        .record_events(&[
            event(
                ts - 600.0,
                name,
                ProcEventKind::Started,
                "services.exe",
                "x --token hunter2 --server=db01.corp.example.com C:\\Users\\Zed Q\\a.txt",
            ),
            event(
                ts + 30.0,
                name,
                ProcEventKind::Exited,
                "services.exe",
                "x --run",
            ),
        ])
        .unwrap();
    store
        .record_anomalies(&[Anomaly {
            since: ts,
            ..anomaly(9_999, name, AnomalyKind::MemoryLeak)
        }])
        .unwrap();
    db
}

fn open_alert(app: &mut App, name: &str, ts: f64) {
    app.tab = Tab::Ai;
    app.ai.open(AiSubject::Alert(AlertRef {
        ts,
        pid: 9_999,
        name: name.into(),
        kind: AnomalyKind::MemoryLeak.label_key().into(),
    }));
}

#[test]
fn the_dossier_of_a_gone_process_comes_from_the_history() {
    let ts = now_ts() - 120.0;
    let db = seeded_db("gone.exe", ts);
    let mut app = app_with(Lang::En, db.clone(), vec![]);
    open_alert(&mut app, "gone.exe", ts);
    let mut h = common::harness(app);
    settle(&mut h);
    let text = h.state().ai.dossier().expect("a dossier").to_string();
    let _ = std::fs::remove_file(&db);
    assert!(text.starts_with("# Alert dossier"), "{text}");
    assert!(text.contains("1 start, 1 exit"), "{text}");
    assert!(text.contains("injected anomaly"), "{text}");
    assert!(
        text.contains("no longer running; last exit recorded"),
        "{text}"
    );
    for secret in ["hunter2", "db01", "Zed Q", "Zed"] {
        assert!(!text.contains(secret), "{secret} leaked:\n{text}");
    }
}

#[test]
fn a_program_that_still_runs_is_said_to_run() {
    let ts = now_ts() - 120.0;
    let db = seeded_db("firefox", ts);
    let mut app = app_with(Lang::En, db.clone(), vec![]);
    open_alert(&mut app, "firefox", ts);
    let mut h = common::harness(app);
    settle(&mut h);
    let text = h.state().ai.dossier().expect("a dossier").to_string();
    let _ = std::fs::remove_file(&db);
    assert!(text.contains("still running"), "{text}");
}

#[test]
fn without_a_database_the_dossier_still_names_the_alert() {
    let mut app = app_with(Lang::En, common::temp_db_path(), vec![]);
    open_alert(&mut app, "gone.exe", now_ts());
    let mut h = common::harness(app);
    settle(&mut h);
    let text = h.state().ai.dossier().expect("a dossier").to_string();
    assert!(text.contains("Probable memory leak"), "{text}");
    assert!(text.contains("no exit recorded"), "{text}");
}

/// The first dossier of a session, before any live sample: the snapshot has no process and no
/// figure, and the dossier does not say that the program stopped.
fn empty_app(db: std::path::PathBuf) -> App {
    let mut settings = common::test_settings(None);
    settings.language = Some(Lang::En);
    App::new_for_test(settings, Snapshot::default(), db)
}

#[test]
fn before_the_first_live_sample_the_alert_dossier_does_not_say_the_program_stopped() {
    let mut app = empty_app(common::temp_db_path());
    open_alert(&mut app, "gone.exe", now_ts());
    let mut h = common::harness(app);
    settle(&mut h);
    let text = h.state().ai.dossier().expect("a dossier").to_string();
    assert!(text.contains("System: not measured"), "{text}");
    assert!(
        text.contains("not known whether the program is running"),
        "{text}"
    );
    assert!(!text.contains("no longer running"), "{text}");
}

#[test]
fn before_the_first_live_sample_the_program_dossier_does_not_count_zero_instances() {
    let mut app = empty_app(common::temp_db_path());
    app.tab = Tab::Ai;
    app.ai.open(AiSubject::Program("firefox".into()));
    let mut h = common::harness(app);
    settle(&mut h);
    let text = h.state().ai.dossier().expect("a dossier").to_string();
    assert!(text.contains("System: not measured"), "{text}");
    assert!(text.contains("- Instances running: not known"), "{text}");
}
