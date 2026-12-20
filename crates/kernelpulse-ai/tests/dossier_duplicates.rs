//! An alert the triage lowered and that later escalated is two stored rows with the same time,
//! process and kind. Every dossier that lists stored alerts shows it once, at its highest
//! severity.

use jiff::tz::TimeZone;
use kernelpulse_ai::context::{self, ContextInput};
use kernelpulse_ai::context_alert::{self, AlertInput};
use kernelpulse_ai::context_program::{self, ProgramInput};
use kernelpulse_ai::subject::AlertRef;
use kernelpulse_core::analyzer::{AnomalyKind, Severity};
use kernelpulse_core::history::store::StoredAnomaly;
use kernelpulse_core::model::{ProcInfo, ProcState, SnapshotExtras, SystemStats};

const T: f64 = 1_700_000_000.0;

fn row(ts: f64, severity: Severity, message: &str) -> StoredAnomaly {
    StoredAnomaly {
        ts,
        pid: 7,
        name: "worker.exe".into(),
        kind: AnomalyKind::MemoryLeak.label_key().into(),
        severity: severity.label_key().into(),
        message: message.into(),
    }
}

/// The same alert twice, in both orders the database can return it in.
fn pairs(ts: f64) -> [Vec<StoredAnomaly>; 2] {
    let (low, high) = (
        row(ts, Severity::Info, "lowered"),
        row(ts, Severity::Warning, "escalated"),
    );
    [vec![low.clone(), high.clone()], vec![high, low]]
}

fn system() -> SystemStats {
    SystemStats {
        ts: T,
        per_core: vec![1.0; 4],
        mem_total: 16 << 30,
        mem_used: 8 << 30,
        ..SystemStats::default()
    }
}

fn proc_() -> ProcInfo {
    ProcInfo {
        pid: 7,
        ppid: None,
        name: "worker.exe".into(),
        exe: None,
        cmd: vec![],
        user: None,
        state: ProcState::Running,
        cpu: 1.0,
        mem: 1 << 20,
        vmem: 2 << 20,
        threads: None,
        read_bps: 0.0,
        write_bps: 0.0,
        start_time: 0,
        run_time: 10,
        nice: None,
    }
}

fn assert_once_at_the_highest(text: &str) {
    assert!(text.contains("escalated"), "{text}");
    assert!(!text.contains("lowered"), "{text}");
}

#[test]
fn the_alert_dossier_lists_a_neighbour_once() {
    let alert = AlertRef {
        ts: T,
        pid: 9,
        name: "worker.exe".into(),
        kind: AnomalyKind::MemoryLeak.label_key().into(),
    };
    let sys = system();
    for neighbours in pairs(T + 60.0) {
        let mut i = AlertInput::new(&alert, &sys);
        i.zone = TimeZone::UTC;
        i.neighbours = neighbours;
        let text = context_alert::build(&i);
        assert_once_at_the_highest(&text);
        assert!(!text.contains("and 1 more"), "{text}");
    }
}

#[test]
fn the_program_dossier_lists_a_past_alert_once() {
    let (sys, extras, zone) = (system(), SnapshotExtras::default(), TimeZone::UTC);
    for past_anomalies in pairs(T) {
        let text = context_program::build(&ProgramInput {
            name: "worker.exe",
            system: &sys,
            instances: vec![],
            extras: &extras,
            identities: vec![],
            parents: vec![],
            starts_24h: None,
            past_anomalies,
            usual: None,
            trend: None,
            analysis_off: false,
            tz: &zone,
            private_words: vec![],
        });
        assert_once_at_the_highest(&text);
    }
}

#[test]
fn the_process_dossier_lists_a_past_alert_once() {
    let (target, sys) = (proc_(), system());
    for past_anomalies in pairs(T) {
        let text = context::build(&ContextInput {
            tz: &TimeZone::UTC,
            proc_: &target,
            parent: None,
            children: vec![],
            system: &sys,
            series: None,
            active_anomalies: vec![],
            past_anomalies,
            starts_24h: None,
            private_words: vec![],
        });
        assert_once_at_the_highest(&text);
    }
}
