//! Problems tab, "By incident": the alerts of the last day grouped into incidents, with the
//! counter, expandable rows and accessible names.

mod common;

use std::time::{Duration, Instant};

use egui_kittest::kittest::{NodeT, Queryable};
use kernelpulse::ui::{App, Tab};
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::config::InsightsSettings;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{ProcEvent, ProcEventKind, now_ts};

fn alert(ts: f64, name: &str, kind: AnomalyKind) -> Anomaly {
    Anomaly {
        pid: 1,
        name: name.to_string(),
        kind,
        severity: Severity::Warning,
        message: String::new(),
        since: ts,
    }
}

/// A database with three alerts of one program (one incident) and one of another, an hour apart.
fn db_with_alerts() -> std::path::PathBuf {
    let path = common::temp_db_path();
    let now = now_ts();
    let mut store = Store::open(&path).unwrap();
    store
        .record_events(&[ProcEvent {
            ts: now - 4_000.0,
            pid: 5,
            name: "looping.exe".into(),
            kind: ProcEventKind::Started,
            lifetime: 0.0,
            cmd: String::new(),
            parent: "launcher.exe".into(),
        }])
        .unwrap();
    store
        .record_anomalies(&[
            alert(now - 600.0, "looping.exe", AnomalyKind::CrashLoop),
            alert(now - 500.0, "looping.exe", AnomalyKind::CrashLoop),
            alert(now - 400.0, "looping.exe", AnomalyKind::CrashLoop),
            alert(now - 7_200.0, "leaky.exe", AnomalyKind::MemoryLeak),
        ])
        .unwrap();
    path
}

fn open(lang: Lang, insights: InsightsSettings) -> egui_kittest::Harness<'static, App> {
    let mut settings = common::test_settings(None);
    settings.language = Some(lang);
    settings.insights = insights;
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), db_with_alerts());
    app.tab = Tab::Problems;
    let mut h = common::harness(app);
    h.run();
    h
}

/// Runs the harness until `label` is drawn (the history is read on a worker thread).
fn run_until(h: &mut egui_kittest::Harness<'static, App>, label: &str) {
    let end = Instant::now() + Duration::from_secs(10);
    while h.query_by_label_contains(label).is_none() {
        assert!(Instant::now() < end, "never showed {label:?}");
        std::thread::sleep(Duration::from_millis(20));
        h.run();
    }
}

#[test]
fn the_toggle_shows_the_counter_and_expandable_incidents() {
    let mut h = open(Lang::En, InsightsSettings::default());
    h.get_by_label("By incident").click();
    run_until(&mut h, "4 alerts in 2 incidents");
    // Accessible names: the row says severity, program, kind, count and cause in words.
    let row = h.get_by_label_contains("looping.exe");
    assert!(row.accesskit_node().label().is_some_and(|l| {
        l.contains("Crash / restart loop")
            && l.contains("3 alerts")
            && l.contains("restarted by launcher.exe")
    }));
    // The alerts of the incident appear once it is expanded.
    assert!(h.query_all_by_label_contains("looping.exe").count() == 1);
    row.click();
    h.run();
    assert!(h.query_all_by_label_contains("looping.exe").count() > 1);
    // And back to the grouping by program.
    h.get_by_label("By program").click();
    h.run();
    assert!(h.query_by_label_contains("alerts in").is_none());
}

#[test]
fn the_counter_is_in_french_too() {
    let mut h = open(Lang::Fr, InsightsSettings::default());
    h.get_by_label("Par incident").click();
    run_until(&mut h, "4 alertes en 2 incidents");
}

#[test]
fn nothing_is_offered_when_the_local_analysis_is_off() {
    let h = open(
        Lang::En,
        InsightsSettings {
            enabled: false,
            ..InsightsSettings::default()
        },
    );
    assert!(h.query_by_label("By incident").is_none());
}
