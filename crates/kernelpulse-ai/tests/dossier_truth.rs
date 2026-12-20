//! A figure nobody measured is never written as a measure. Before the first live sample the
//! system figures are all zero: the dossiers say that nothing was measured, they do not print
//! `0 cores, 0 B of memory, no longer running` as if it were the machine.

use jiff::tz::TimeZone;
use kernelpulse_ai::context::{self, ContextInput};
use kernelpulse_ai::context_alert::{self, AlertInput, Presence};
use kernelpulse_ai::context_machine::{self, MachineInput};
use kernelpulse_ai::context_program::{self, ProgramInput};
use kernelpulse_ai::subject::AlertRef;
use kernelpulse_core::analyzer::AnomalyKind;
use kernelpulse_core::model::{ProcInfo, ProcState, SnapshotExtras, SystemStats};

const NOT_MEASURED: &str = "System: not measured (no live sample yet)";

fn measured() -> SystemStats {
    SystemStats {
        ts: 1_700_000_000.0,
        per_core: vec![1.0; 4],
        mem_total: 16 << 30,
        mem_used: 8 << 30,
        ..SystemStats::default()
    }
}

fn alert() -> AlertRef {
    AlertRef {
        ts: 1_700_000_000.0,
        pid: 7,
        name: "worker.exe".into(),
        kind: AnomalyKind::MemoryLeak.label_key().into(),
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

fn alert_text(sys: &SystemStats, presence: Presence) -> String {
    let a = alert();
    let mut i = AlertInput::new(&a, sys);
    i.presence = presence;
    context_alert::build(&i)
}

fn program_text(sys: &SystemStats, instances: &[ProcInfo]) -> String {
    let extras = SnapshotExtras::default();
    context_program::build(&ProgramInput {
        name: "worker.exe",
        system: sys,
        instances: instances.iter().collect(),
        extras: &extras,
        identities: vec![],
        parents: vec![],
        starts_24h: None,
        past_anomalies: vec![],
        usual: None,
        trend: None,
        analysis_off: false,
        tz: &TimeZone::UTC,
        private_words: vec![],
    })
}

fn machine_text(sys: &SystemStats) -> String {
    context_machine::build(&MachineInput::new(1_700_000_000.0, 1_700_086_400.0, sys))
}

fn process_text(sys: &SystemStats) -> String {
    let p = proc_();
    context::build(&ContextInput {
        tz: &TimeZone::UTC,
        proc_: &p,
        parent: None,
        children: vec![],
        system: sys,
        series: None,
        active_anomalies: vec![],
        past_anomalies: vec![],
        starts_24h: None,
        private_words: vec![],
    })
}

fn assert_no_figures(text: &str) {
    assert!(text.contains(NOT_MEASURED), "{text}");
    for figure in [
        "Logical cores",
        "Global CPU",
        "- Memory:",
        "0 B / 0 B",
        "- Swap:",
        "- Load:",
        "- Uptime:",
    ] {
        assert!(!text.contains(figure), "{figure:?} in:\n{text}");
    }
}

#[test]
fn without_a_live_sample_every_dossier_says_so_and_prints_no_figure() {
    let none = SystemStats::default();
    assert_no_figures(&alert_text(&none, Presence::Unknown));
    assert_no_figures(&program_text(&none, &[]));
    assert_no_figures(&machine_text(&none));
    assert_no_figures(&process_text(&none));
}

#[test]
fn a_sample_without_a_time_or_without_memory_is_no_sample() {
    // Either half of the default is enough to say that nothing was measured.
    let no_time = SystemStats {
        ts: 0.0,
        ..measured()
    };
    let no_memory = SystemStats {
        mem_total: 0,
        ..measured()
    };
    assert_no_figures(&alert_text(&no_time, Presence::Unknown));
    assert_no_figures(&alert_text(&no_memory, Presence::Unknown));
}

#[test]
fn with_a_live_sample_the_figures_are_printed() {
    let sys = measured();
    for text in [
        alert_text(&sys, Presence::Gone { last_exit: None }),
        program_text(&sys, &[]),
        machine_text(&sys),
        process_text(&sys),
    ] {
        assert!(!text.contains("not measured (no live sample"), "{text}");
        assert!(text.contains("- Logical cores: 4"), "{text}");
        assert!(text.contains("- Memory: 8.0 GiB / 16.0 GiB"), "{text}");
    }
}

#[test]
fn the_alert_dossier_does_not_say_that_the_program_stopped_when_nothing_is_known() {
    let text = alert_text(&SystemStats::default(), Presence::Unknown);
    assert!(
        text.contains("- Now: not known whether the program is running (no live sample yet)"),
        "{text}"
    );
    assert!(!text.contains("no longer running"), "{text}");
    assert!(!text.contains("still running"), "{text}");
    // Measured, and gone: the dossier still says so.
    let gone = alert_text(&measured(), Presence::Gone { last_exit: None });
    assert!(gone.contains("no longer running"), "{gone}");
}

#[test]
fn the_program_dossier_does_not_count_zero_instances_without_a_sample() {
    let text = program_text(&SystemStats::default(), &[]);
    assert!(text.contains("- Instances running: not known"), "{text}");
    assert!(!text.contains("Instances running: 0"), "{text}");
    // Measured and not running: zero is a measure.
    let text = program_text(&measured(), &[]);
    assert!(text.contains("- Instances running: 0"), "{text}");
    // Instances seen: they are counted, whatever the system figures say.
    let text = program_text(&SystemStats::default(), &[proc_()]);
    assert!(text.contains("- Instances running: 1"), "{text}");
}

#[test]
fn the_program_dossier_does_not_say_nothing_started_it_without_a_sample() {
    let text = program_text(&SystemStats::default(), &[]);
    assert!(text.contains("- Started by: not known"), "{text}");
    assert!(!text.contains("no other program"), "{text}");
    // Measured and not running: nobody started it, and that is a finding.
    let text = program_text(&measured(), &[]);
    assert!(text.contains("- Started by: no other program"), "{text}");
}
