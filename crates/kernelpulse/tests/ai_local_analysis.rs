//! The dossiers of the AI page carry what the local analysis found: the usual range and the
//! memory trend of a program, the usual range for an alert, the incidents, the programs above
//! their usual range and the alerts the triage lowered for the machine. With the local analysis
//! off they say so, and never show a zero for what was not computed.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use kernelpulse::ui::{App, Tab};
use kernelpulse_ai::subject::{AiSubject, AlertRef};
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::history::store::Store;
use kernelpulse_core::history::store::persist::ProcessRow;
use kernelpulse_core::insights::{BaselineSet, UsualRange};
use kernelpulse_core::model::now_ts;
use kernelpulse_core::retention::{Preset, RetentionPolicy};

const MIB: u64 = 1 << 20;
const DAY: f64 = 86_400.0;
const FROM: f64 = 1_700_000_000.0;

/// A history file with its schema and nothing else.
fn empty_history() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("history.sqlite3");
    drop(Store::open(&db).unwrap());
    (dir, db)
}

fn usual(minutes: u32, cpu_p95: f32, mem_p95_mib: u64) -> UsualRange {
    UsualRange {
        minutes,
        days: 5,
        cpu_p50: 0.2,
        cpu_p95,
        mem_p50: 137 * MIB,
        mem_p95: mem_p95_mib * MIB,
        mem_max: 900 * MIB,
        instances_p50: 1,
        instances_p95: 3,
    }
}

/// One sample of `name` a day for five days ending today, the memory growing 100 MiB a day,
/// rolled up into minute rows.
fn grow(db: &Path, name: &str) {
    let mut store = Store::open(db).unwrap();
    let today = (now_ts() / DAY).floor() * DAY;
    for k in 0..5_u64 {
        let row = ProcessRow {
            pid: 10,
            name: name.into(),
            cpu: 1.0,
            mem: (500 + 100 * k) * MIB,
            read_bps: 0.0,
            write_bps: 0.0,
        };
        let ts = today - (4 - k) as f64 * DAY + 3_600.0;
        store.record_process_rows(ts, &[row]).unwrap();
    }
    store
        .maintenance(
            now_ts() + 3.0 * 3_600.0,
            &RetentionPolicy::preset(Preset::Light),
        )
        .unwrap();
}

fn alert(name: &str) -> Anomaly {
    anomaly(
        name,
        AnomalyKind::MemoryLeak,
        Severity::Warning,
        FROM + 100.0,
    )
}

fn anomaly(name: &str, kind: AnomalyKind, severity: Severity, since: f64) -> Anomaly {
    Anomaly {
        pid: 4242,
        name: name.into(),
        kind,
        severity,
        message: "x".into(),
        since,
    }
}

/// The dossier the AI page makes for `subject`, with `set` as the shared usual ranges.
fn dossier(db: &Path, subject: AiSubject, enabled: bool, set: Option<BaselineSet>) -> String {
    let mut settings = common::test_settings(None);
    settings.insights.enabled = enabled;
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), db.to_path_buf());
    if let Some(set) = set {
        app.collector.baseline.set(Arc::new(set));
    }
    app.tab = Tab::Ai;
    app.ai.open(subject);
    let mut h = common::harness(app);
    for _ in 0..40 {
        h.step();
        if h.state().ai.dossier().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    h.state().ai.dossier().expect("a dossier").to_string()
}

fn firefox_set() -> BaselineSet {
    BaselineSet::from_ranges([("firefox".to_string(), usual(5_000, 4.6, 547))])
}

fn program() -> AiSubject {
    AiSubject::Program("firefox".into())
}

fn machine() -> AiSubject {
    AiSubject::Machine {
        from: FROM,
        to: FROM + 3_600.0,
    }
}

fn alert_subject() -> AiSubject {
    AiSubject::Alert(AlertRef {
        ts: FROM,
        pid: 801,
        name: "firefox".into(),
        kind: AnomalyKind::MemoryLeak.label_key().into(),
    })
}

#[test]
fn a_program_dossier_carries_its_usual_range_and_its_memory_trend() {
    let (_dir, db) = empty_history();
    grow(&db, "firefox");
    let text = dossier(&db, program(), true, Some(firefox_set()));
    assert!(text.contains("Usual range over 5 days"), "{text}");
    // 41 % of a core and 1450 MiB against 4.6 % and 547 MiB.
    assert!(text.contains("far above the usual range"), "{text}");
    assert!(
        text.contains("- Memory trend: +100.0 MiB per day over 5 days"),
        "{text}"
    );
}

#[test]
fn a_program_without_a_range_or_enough_days_says_so() {
    let (_dir, db) = empty_history();
    let text = dossier(&db, program(), true, None);
    assert!(text.contains("- Usual range: not available"), "{text}");
    assert!(text.contains("- Memory trend: not available"), "{text}");
}

#[test]
fn a_program_dossier_with_the_analysis_off_says_it_is_off() {
    let (_dir, db) = empty_history();
    grow(&db, "firefox");
    // The set is there (it was built before the switch), but it is not used.
    let text = dossier(&db, program(), false, Some(firefox_set()));
    assert!(
        text.contains("- Usual range: not computed (the local analysis is switched off)"),
        "{text}"
    );
    assert!(
        text.contains("- Memory trend: not computed (the local analysis is switched off)"),
        "{text}"
    );
    assert!(!text.contains("per day over"), "{text}");
}

#[test]
fn an_alert_dossier_carries_the_usual_range_of_its_program() {
    let (_dir, db) = empty_history();
    let text = dossier(&db, alert_subject(), true, Some(firefox_set()));
    assert!(text.contains("## Usual use of this program"), "{text}");
    assert!(text.contains("95th percentile 4.6 %"), "{text}");
    let off = dossier(&db, alert_subject(), false, Some(firefox_set()));
    assert!(
        off.contains("Not computed: the local analysis is switched off."),
        "{off}"
    );
    assert!(!off.contains("95th percentile"), "{off}");
}

#[test]
fn the_machine_dossier_carries_incidents_deviations_and_what_the_triage_lowered() {
    let (_dir, db) = empty_history();
    let mut store = Store::open(&db).unwrap();
    store
        .record_anomalies(&[
            anomaly(
                "worker",
                AnomalyKind::MemoryLeak,
                Severity::Info,
                FROM + 100.0,
            ),
            anomaly(
                "worker",
                AnomalyKind::SustainedCpu,
                Severity::Info,
                FROM + 200.0,
            ),
            anomaly(
                "worker",
                AnomalyKind::MemoryLeak,
                Severity::Warning,
                FROM + 250.0,
            ),
            anomaly(
                "svc",
                AnomalyKind::CrashLoop,
                Severity::Critical,
                FROM + 3_000.0,
            ),
            // A critical alert is never lowered, and a leak outside the period is not counted.
            anomaly(
                "late",
                AnomalyKind::MemoryLeak,
                Severity::Info,
                FROM + 90_000.0,
            ),
        ])
        .unwrap();
    drop(store);
    let text = dossier(&db, machine(), true, Some(firefox_set()));
    assert!(text.contains("- Incidents: 2 incidents."), "{text}");
    assert!(
        text.contains("2 alerts were lowered from Warning to Info"),
        "{text}"
    );
    assert!(
        text.contains("firefox") && text.contains("far above its usual range"),
        "{text}"
    );
    assert!(!text.contains("Incidents: not computed"), "{text}");
}

#[test]
fn a_period_without_alerts_says_none_found_not_that_nothing_was_computed() {
    let (_dir, db) = empty_history();
    let text = dossier(&db, machine(), true, Some(BaselineSet::default()));
    assert!(
        text.contains("- Incidents: none found, no alert is recorded in this period."),
        "{text}"
    );
    assert!(text.contains("No alert was lowered"), "{text}");
    assert!(
        text.contains("Programs above their usual range: none found"),
        "{text}"
    );
}

#[test]
fn the_machine_dossier_with_the_analysis_off_says_it_is_off() {
    let (_dir, db) = empty_history();
    let mut store = Store::open(&db).unwrap();
    store.record_anomalies(&[alert("worker")]).unwrap();
    drop(store);
    let text = dossier(&db, machine(), false, Some(firefox_set()));
    assert!(
        text.contains("Incidents: not computed (the local analysis is switched off)"),
        "{text}"
    );
    assert!(
        text.contains(
            "Alerts lowered by the triage: not computed (the local analysis is switched off)"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "Programs above their usual range: not computed (the local analysis is switched off)"
        ),
        "{text}"
    );
    assert!(!text.contains("far above"), "{text}");
    assert!(!text.contains("No alert was lowered"), "{text}");
    // The stored alerts are still listed, by program and kind.
    assert!(text.contains("1 alert in 1 group"), "{text}");
}

#[test]
fn without_any_history_the_machine_dossier_computes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let text = dossier(&dir.path().join("none.sqlite3"), machine(), true, None);
    assert!(text.contains("Incidents: not computed"), "{text}");
    assert!(
        text.contains("Alerts lowered by the triage: not computed"),
        "{text}"
    );
}

/// Cost of the local analysis a machine dossier adds, on the largest period it reads: 5 000
/// alerts of 288 programs. Not a check: `cargo test -p kernelpulse --test ai_local_analysis
/// --release -- --ignored --nocapture measure` prints what the report quotes.
#[test]
#[ignore = "measurement"]
fn measure_the_cost_of_the_incidents_of_a_dossier() {
    use kernelpulse_core::insights::incidents::DEFAULT_GAP_SECS;
    use std::time::Instant;
    let (_dir, db) = empty_history();
    let mut store = Store::open(&db).unwrap();
    let kinds = [
        AnomalyKind::MemoryLeak,
        AnomalyKind::SustainedCpu,
        AnomalyKind::CrashLoop,
    ];
    let alerts: Vec<Anomaly> = (0..5_000_u32)
        .map(|n| {
            anomaly(
                &format!("program-{:03}.exe", (n * 7) % 288),
                kinds[(n % 3) as usize],
                if n % 5 == 0 {
                    Severity::Info
                } else {
                    Severity::Warning
                },
                FROM + f64::from(n) * 17.0,
            )
        })
        .collect();
    store.record_anomalies(&alerts).unwrap();
    drop(store);
    let started = Instant::now();
    let store = Store::open_read_only(&db).unwrap();
    let data = store.incident_data((FROM, FROM + 86_400.0), 5_000).unwrap();
    let read = started.elapsed();
    let grouped = Instant::now();
    let incidents = data.incidents(DEFAULT_GAP_SECS);
    let lowered = data.lowered_count();
    println!(
        "5 000 alerts: read {read:?}, grouping {:?} ({} incidents, {lowered} lowered)",
        grouped.elapsed(),
        incidents.len()
    );
}
