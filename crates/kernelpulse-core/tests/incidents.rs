//! Incidents: alerts of the same program, or of programs with the same parent, that follow each
//! other closely form one incident. Pure grouping, plus the one query that feeds it.

use std::collections::HashMap;
use std::time::Instant;

use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::history::store::{Store, StoredAnomaly};
use kernelpulse_core::insights::incidents::{self, group};
use kernelpulse_core::model::{ProcEvent, ProcEventKind};

const GAP: f64 = 600.0;

fn alert(ts: f64, name: &str, kind: AnomalyKind, severity: Severity) -> StoredAnomaly {
    StoredAnomaly {
        ts,
        pid: 1,
        name: name.to_string(),
        kind: kind.label_key().to_string(),
        severity: severity.label_key().to_string(),
        message: String::new(),
    }
}

fn warn(ts: f64, name: &str, kind: AnomalyKind) -> StoredAnomaly {
    alert(ts, name, kind, Severity::Warning)
}

fn no_parent(_: &str) -> Option<String> {
    None
}

#[test]
fn nothing_gives_no_incident() {
    assert!(group(&[], &no_parent, GAP).is_empty());
}

#[test]
fn close_alerts_of_one_program_form_one_incident() {
    let a = [
        warn(1_000.0, "app.exe", AnomalyKind::CrashLoop),
        warn(1_300.0, "app.exe", AnomalyKind::SustainedCpu),
        warn(1_800.0, "app.exe", AnomalyKind::CrashLoop),
    ];
    let got = group(&a, &no_parent, GAP);
    assert_eq!(got.len(), 1);
    let i = &got[0];
    assert_eq!((i.from, i.to, i.alerts), (1_000.0, 1_800.0, 3));
    assert_eq!(i.programs, ["app.exe"]);
    assert_eq!(i.kinds, [AnomalyKind::SustainedCpu, AnomalyKind::CrashLoop]);
    assert_eq!(i.max_severity, Severity::Warning);
    assert_eq!(i.cause, None);
}

#[test]
fn the_gap_is_counted_from_the_previous_alert_of_the_incident() {
    // 1000, 1500, 2000, 2500: each step is under the gap, the whole is not.
    let a: Vec<_> = (0..4)
        .map(|i| {
            warn(
                1_000.0 + 500.0 * f64::from(i),
                "app.exe",
                AnomalyKind::CrashLoop,
            )
        })
        .collect();
    assert_eq!(group(&a, &no_parent, GAP).len(), 1);
    // Exactly the gap apart is already a new incident ("less than gap_secs").
    let b = [
        warn(0.0, "app.exe", AnomalyKind::CrashLoop),
        warn(GAP, "app.exe", AnomalyKind::CrashLoop),
    ];
    assert_eq!(group(&b, &no_parent, GAP).len(), 2);
}

#[test]
fn input_order_does_not_matter() {
    let a = [
        warn(1_800.0, "app.exe", AnomalyKind::CrashLoop),
        warn(1_000.0, "app.exe", AnomalyKind::CrashLoop),
        warn(5_000.0, "other.exe", AnomalyKind::MemoryLeak),
    ];
    let mut r = a.clone();
    r.reverse();
    assert_eq!(group(&a, &no_parent, GAP), group(&r, &no_parent, GAP));
}

#[test]
fn different_programs_without_a_parent_stay_apart() {
    let a = [
        warn(1_000.0, "a.exe", AnomalyKind::CrashLoop),
        warn(1_010.0, "b.exe", AnomalyKind::CrashLoop),
    ];
    assert_eq!(group(&a, &no_parent, GAP).len(), 2);
}

#[test]
fn programs_with_the_same_parent_form_one_incident_with_a_cause() {
    let a = [
        warn(1_000.0, "a.exe", AnomalyKind::CrashLoop),
        warn(1_100.0, "b.exe", AnomalyKind::CrashLoop),
        warn(1_200.0, "a.exe", AnomalyKind::CrashLoop),
    ];
    let parents = |n: &str| (n != "other.exe").then(|| "launcher.exe".to_string());
    let got = group(&a, &parents, GAP);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].programs, ["a.exe", "b.exe"]);
    assert_eq!(got[0].cause.as_deref(), Some("restarted by launcher.exe"));
    assert_eq!(got[0].restarting_parent(), Some("launcher.exe"));
}

#[test]
fn two_parents_give_no_cause() {
    let a = [
        warn(1_000.0, "a.exe", AnomalyKind::CrashLoop),
        warn(1_100.0, "a.exe", AnomalyKind::CrashLoop),
        warn(1_200.0, "b.exe", AnomalyKind::CrashLoop),
    ];
    let parents = |n: &str| match n {
        "a.exe" => Some("one.exe".to_string()),
        _ => Some("two.exe".to_string()),
    };
    // a.exe and b.exe have different parents and no program in common: two incidents,
    // each explained by its own parent.
    let got = group(&a, &parents, GAP);
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].cause.as_deref(), Some("restarted by one.exe"));
    assert_eq!(got[1].cause.as_deref(), Some("restarted by two.exe"));
}

#[test]
fn a_cause_needs_restarts_and_never_the_program_itself() {
    let leak = [warn(1_000.0, "a.exe", AnomalyKind::MemoryLeak)];
    let parent = |_: &str| Some("launcher.exe".to_string());
    assert_eq!(group(&leak, &parent, GAP)[0].cause, None);
    let own = [warn(1_000.0, "a.exe", AnomalyKind::CrashLoop)];
    let itself = |_: &str| Some("a.exe".to_string());
    assert_eq!(group(&own, &itself, GAP)[0].cause, None);
}

#[test]
fn the_worst_severity_and_the_count_are_kept() {
    let a = [
        alert(1_000.0, "a.exe", AnomalyKind::MemoryLeak, Severity::Info),
        alert(
            1_010.0,
            "a.exe",
            AnomalyKind::MemoryLeak,
            Severity::Critical,
        ),
        alert(1_020.0, "a.exe", AnomalyKind::MemoryLeak, Severity::Warning),
    ];
    let got = group(&a, &no_parent, GAP);
    assert_eq!(
        (got[0].max_severity, got[0].alerts),
        (Severity::Critical, 3)
    );
}

#[test]
fn programs_are_capped_for_display_but_alerts_are_all_counted() {
    let a: Vec<_> = (0..25)
        .map(|i| {
            warn(
                1_000.0 + f64::from(i),
                &format!("p{i:02}.exe"),
                AnomalyKind::CrashLoop,
            )
        })
        .collect();
    let parent = |_: &str| Some("launcher.exe".to_string());
    let got = group(&a, &parent, GAP);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].alerts, 25);
    assert_eq!(got[0].programs.len(), incidents::MAX_PROGRAMS);
    assert_eq!(got[0].programs[0], "p00.exe");
}

#[test]
fn an_alert_linking_two_open_incidents_merges_them() {
    let a = [
        warn(1_000.0, "a.exe", AnomalyKind::CrashLoop),
        warn(1_001.0, "b.exe", AnomalyKind::CrashLoop),
        // Same parent as a, same program as b: ties the two together.
        warn(1_002.0, "b.exe", AnomalyKind::CrashLoop),
    ];
    let parents = |n: &str| (n == "a.exe").then(|| "x.exe".to_string());
    assert_eq!(group(&a, &parents, GAP).len(), 2);
    let all = |_: &str| Some("x.exe".to_string());
    assert_eq!(group(&a, &all, GAP).len(), 1);
}

fn open_store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("history.sqlite3")).unwrap();
    (dir, store)
}

fn event(ts: f64, name: &str, parent: &str) -> ProcEvent {
    ProcEvent {
        ts,
        pid: 7,
        name: name.to_string(),
        kind: ProcEventKind::Started,
        lifetime: 0.0,
        cmd: String::new(),
        parent: parent.to_string(),
    }
}

fn stored(ts: f64, name: &str) -> Anomaly {
    Anomaly {
        pid: 7,
        name: name.to_string(),
        kind: AnomalyKind::CrashLoop,
        severity: Severity::Warning,
        message: String::new(),
        since: ts,
    }
}

#[test]
fn the_store_gives_alerts_and_the_one_parent_of_each_program() {
    let (_dir, mut store) = open_store();
    store
        .record_events(&[
            event(900.0, "a.exe", "launcher.exe"),
            event(950.0, "a.exe", "launcher.exe"),
            // b.exe has two different parents: ambiguous, none is given.
            event(900.0, "b.exe", "one.exe"),
            event(950.0, "b.exe", "two.exe"),
            // c.exe is an old row: empty parent.
            event(900.0, "c.exe", ""),
            // d.exe started outside the period.
            event(10.0, "d.exe", "late.exe"),
        ])
        .unwrap();
    store
        .record_anomalies(&[
            stored(1_000.0, "a.exe"),
            stored(1_010.0, "b.exe"),
            stored(1_020.0, "c.exe"),
            stored(1_030.0, "d.exe"),
            stored(50_000.0, "a.exe"),
        ])
        .unwrap();
    let data = store.incident_data((500.0, 2_000.0), 100).unwrap();
    assert_eq!(data.anomalies.len(), 4);
    let parents: HashMap<_, _> = data
        .parents
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(parents, HashMap::from([("a.exe", "launcher.exe")]));
    let got = data.incidents(GAP);
    assert_eq!(got.len(), 4);
    assert_eq!(
        got.iter()
            .find(|i| i.programs == ["a.exe"])
            .unwrap()
            .cause
            .as_deref(),
        Some("restarted by launcher.exe")
    );
}

#[test]
fn the_store_query_is_bounded_by_the_limit_and_keeps_the_newest() {
    let (_dir, mut store) = open_store();
    let rows: Vec<_> = (0..10)
        .map(|i| stored(1_000.0 + f64::from(i), "a.exe"))
        .collect();
    store.record_anomalies(&rows).unwrap();
    let data = store.incident_data((0.0, 5_000.0), 3).unwrap();
    assert_eq!(data.anomalies.len(), 3);
    assert!(data.anomalies.iter().all(|a| a.ts >= 1_007.0));
}

/// An alert the triage lowered to information and that later escalated is two rows with the same
/// time, process and kind; it is one alert, at its highest severity.
#[test]
fn an_alert_written_twice_with_two_severities_counts_once_at_the_highest() {
    for order in [
        [Severity::Info, Severity::Warning],
        [Severity::Warning, Severity::Info],
    ] {
        let (_dir, mut store) = open_store();
        let leak = |severity, message: &str| Anomaly {
            kind: AnomalyKind::MemoryLeak,
            severity,
            message: message.to_string(),
            ..stored(1_000.0, "a.exe")
        };
        let other_kind = Anomaly {
            kind: AnomalyKind::SustainedCpu,
            ..stored(1_000.0, "a.exe")
        };
        let other_pid = Anomaly {
            pid: 8,
            ..leak(Severity::Warning, "other process")
        };
        store
            .record_anomalies(&[
                leak(order[0], "first"),
                leak(order[1], "second"),
                other_kind,
                other_pid,
            ])
            .unwrap();
        let data = store.incident_data((0.0, 5_000.0), 100).unwrap();
        // The two rows of one alert are one; another kind and another process are other alerts.
        assert_eq!(data.anomalies.len(), 3, "{order:?}");
        let leaks: Vec<_> = data
            .anomalies
            .iter()
            .filter(|a| a.pid == 7 && a.kind == AnomalyKind::MemoryLeak.label_key())
            .collect();
        assert_eq!(leaks.len(), 1, "{order:?}");
        assert_eq!(
            leaks[0].severity,
            Severity::Warning.label_key(),
            "{order:?}"
        );
        let got = data.incidents(GAP);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].alerts, 3, "{order:?}");
        assert_eq!(got[0].max_severity, Severity::Warning);
        // A lowered alert that escalated is not a lowered alert any more.
        assert_eq!(data.lowered_count(), 0, "{order:?}");
    }
}

#[test]
fn the_list_is_built_once_newest_first_with_the_alerts_of_each_incident() {
    let data = kernelpulse_core::history::store::IncidentData {
        anomalies: vec![
            warn(3_000.0, "b.exe", AnomalyKind::CrashLoop),
            alert(2_990.0, "b.exe", AnomalyKind::CrashLoop, Severity::Info),
            warn(1_000.0, "a.exe", AnomalyKind::MemoryLeak),
        ],
        parents: HashMap::new(),
    };
    let list = data.list(true, GAP, 10);
    assert_eq!((list.alerts, list.total), (3, 2));
    assert_eq!(list.shown[0].incident.programs, ["b.exe"]);
    assert_eq!(list.shown[0].alerts.len(), 2);
    assert_eq!(list.shown[1].alerts.len(), 1);
    // Information alerts are left out unless asked for.
    let list = data.list(false, GAP, 10);
    assert_eq!(list.alerts, 2);
    assert_eq!(list.shown[0].alerts.len(), 1);
    // The cap keeps the newest and still counts all.
    let list = data.list(true, GAP, 1);
    assert_eq!((list.total, list.shown.len()), (2, 1));
    assert_eq!(list.shown[0].incident.programs, ["b.exe"]);
}

/// Measure: 2 000 alerts over a day, 150 programs, 20 parents, on a database file.
#[test]
fn two_thousand_alerts_group_quickly() {
    let (_dir, mut store) = open_store();
    let kinds = [
        AnomalyKind::CrashLoop,
        AnomalyKind::MemoryLeak,
        AnomalyKind::SustainedCpu,
    ];
    let events: Vec<_> = (0..150)
        .map(|p| {
            event(
                1.0,
                &format!("prog{p}.exe"),
                &format!("parent{}.exe", p % 20),
            )
        })
        .collect();
    store.record_events(&events).unwrap();
    let alerts: Vec<_> = (0..2_000_u32)
        .map(|i| {
            let mut a = stored(
                100.0 + f64::from(i) * 43.0,
                &format!("prog{}.exe", (i * 7) % 150),
            );
            a.kind = kinds[(i % 3) as usize];
            a
        })
        .collect();
    store.record_anomalies(&alerts).unwrap();

    let t = Instant::now();
    let data = store.incident_data((0.0, 90_000.0), 5_000).unwrap();
    let query = t.elapsed();
    let t = Instant::now();
    let got = data.incidents(GAP);
    let grouping = t.elapsed();
    // What the worker builds once per reading: both lists the view switches between.
    let t = Instant::now();
    let with_info = data.list(true, GAP, 200);
    let without_info = data.list(false, GAP, 200);
    let listing = t.elapsed();
    assert_eq!(with_info.alerts, 2_000);
    assert!(without_info.alerts <= 2_000);
    println!("incidents: both lists {listing:?}");
    println!(
        "incidents: query {query:?}, grouping {grouping:?}, {} alerts in {} incidents",
        data.anomalies.len(),
        got.len()
    );
    assert_eq!(data.anomalies.len(), 2_000);
    assert_eq!(got.iter().map(|i| i.alerts).sum::<usize>(), 2_000);
    // Debug build, shared machine: far above what is measured, far below a visible stall.
    assert!(query.as_millis() < 500 && grouping.as_millis() < 200);
    assert!(listing.as_millis() < 1_000);
}
