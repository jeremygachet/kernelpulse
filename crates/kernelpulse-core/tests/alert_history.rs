//! What the history gives to the dossier of an alert: the starts and exits of one program over a
//! window of time, with the command line the history kept, and the alerts of the same program
//! around a moment. Both read the database only and answer newest first.

use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::history::store::Store;
use kernelpulse_core::model::{ProcEvent, ProcEventKind};

fn open() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("history.sqlite3")).unwrap();
    (dir, store)
}

fn event(ts: f64, name: &str, kind: ProcEventKind, cmd: &str, parent: &str) -> ProcEvent {
    ProcEvent {
        ts,
        pid: 100,
        name: name.into(),
        kind,
        lifetime: 5.0,
        cmd: cmd.into(),
        parent: parent.into(),
    }
}

fn anomaly(ts: f64, name: &str, kind: AnomalyKind) -> Anomaly {
    Anomaly {
        pid: 100,
        name: name.into(),
        kind,
        severity: Severity::Warning,
        message: format!("message at {ts}"),
        since: ts,
    }
}

#[test]
fn events_come_with_their_command_line_for_one_program_in_a_window() {
    let (_dir, mut store) = open();
    store
        .record_events(&[
            event(
                100.0,
                "svc.exe",
                ProcEventKind::Started,
                "svc --run",
                "init",
            ),
            event(200.0, "svc.exe", ProcEventKind::Exited, "svc --run", "init"),
            event(300.0, "svc.exe", ProcEventKind::Started, "svc --late", ""),
            event(150.0, "other.exe", ProcEventKind::Started, "other", ""),
            event(50.0, "svc.exe", ProcEventKind::Started, "svc --early", ""),
        ])
        .unwrap();
    let rows = store
        .events_with_cmd("svc.exe", (100.0, 250.0), 10)
        .unwrap();
    let seen: Vec<(f64, &str, &str)> = rows
        .iter()
        .map(|r| (r.event.ts, r.event.kind.as_str(), r.cmd.as_str()))
        .collect();
    assert_eq!(
        seen,
        vec![(200.0, "exit", "svc --run"), (100.0, "start", "svc --run")],
        "this program, inside the window, newest first"
    );
    assert_eq!(rows[0].event.parent, "init");
    assert_eq!(rows[0].event.name, "svc.exe");
}

#[test]
fn the_event_limit_keeps_the_newest() {
    let (_dir, mut store) = open();
    let batch: Vec<ProcEvent> = (0..20)
        .map(|i| event(f64::from(i), "svc.exe", ProcEventKind::Started, "svc", ""))
        .collect();
    store.record_events(&batch).unwrap();
    let rows = store.events_with_cmd("svc.exe", (0.0, 100.0), 3).unwrap();
    let ts: Vec<f64> = rows.iter().map(|r| r.event.ts).collect();
    assert_eq!(ts, vec![19.0, 18.0, 17.0]);
}

#[test]
fn an_old_row_without_command_line_or_parent_reads_as_empty() {
    let (_dir, mut store) = open();
    store
        .record_events(&[event(10.0, "svc.exe", ProcEventKind::Exited, "", "")])
        .unwrap();
    let rows = store.events_with_cmd("svc.exe", (0.0, 20.0), 5).unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].cmd.is_empty());
    assert!(rows[0].event.parent.is_empty());
}

#[test]
fn anomalies_of_one_program_inside_a_window_come_newest_first() {
    let (_dir, mut store) = open();
    store
        .record_anomalies(&[
            anomaly(1_000.0, "svc.exe", AnomalyKind::MemoryLeak),
            anomaly(1_500.0, "svc.exe", AnomalyKind::SustainedCpu),
            anomaly(1_600.0, "other.exe", AnomalyKind::SustainedCpu),
            anomaly(5_000.0, "svc.exe", AnomalyKind::MemoryHog),
            anomaly(100.0, "svc.exe", AnomalyKind::Zombie),
        ])
        .unwrap();
    let rows = store
        .anomalies_between("svc.exe", (900.0, 2_000.0), 10)
        .unwrap();
    let ts: Vec<f64> = rows.iter().map(|a| a.ts).collect();
    assert_eq!(ts, vec![1_500.0, 1_000.0]);
    assert_eq!(rows[0].kind, AnomalyKind::SustainedCpu.label_key());
    assert_eq!(rows[0].severity, Severity::Warning.label_key());
    assert_eq!(rows[0].message, "message at 1500");
    let limited = store
        .anomalies_between("svc.exe", (0.0, 9_000.0), 2)
        .unwrap();
    assert_eq!(limited.len(), 2);
}

#[test]
fn a_name_that_looks_like_a_pattern_matches_only_itself() {
    let (_dir, mut store) = open();
    store
        .record_events(&[event(10.0, "svc.exe", ProcEventKind::Started, "svc", "")])
        .unwrap();
    assert!(
        store
            .events_with_cmd("%", (0.0, 20.0), 5)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .anomalies_between("' OR 1=1 --", (0.0, 20.0), 5)
            .unwrap()
            .is_empty()
    );
}
