//! Nothing that names the user or the computer leaves in any dossier that reads the machine: the
//! program, the process and the alert dossier hide personal folders, accounts, host names and
//! addresses in every value copied from the computer (names, paths, command lines, alert
//! messages, parents), with the same rules.

use jiff::tz::{self, TimeZone};
use kernelpulse_ai::context::{self, ContextInput, private_text, private_words as words_of};
use kernelpulse_ai::context_alert::{self, AlertInput, Presence};
use kernelpulse_ai::context_machine::{self, MachineInput};
use kernelpulse_ai::context_program::{self, ProgramInput};
use kernelpulse_ai::subject::AlertRef;
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::history::store::{
    GroupedAnomaly, StoredAnomaly, StoredEvent, StoredEventCmd,
};
use kernelpulse_core::history::summary::{PeriodFacts, ProgramUse, Sampling};
use kernelpulse_core::identity::{AppIdentity, Signature};
use kernelpulse_core::insights::{Deviation, Incident, Trend};
use kernelpulse_core::model::{ProcInfo, ProcState, SnapshotExtras, SystemStats};

const T: f64 = 1_700_000_000.0;

/// What must not appear anywhere in a dossier (compared without regard to letter case).
const SECRETS: &[&str] = &[
    "alice", "corp", "zo\u{eb}", "durand", "10.0.0.5", "\\\\srv", "bob",
];

fn system() -> SystemStats {
    SystemStats {
        ts: T,
        mem_total: 16 << 30,
        mem_used: 8 << 30,
        host_name: "ALICE-PC".into(),
        os_name: "TestOS 1.0".into(),
        ..SystemStats::default()
    }
}

/// The words of a user `alice` of the domain `CORP`, whose profile folder is `D:\Zoë Durand`: not
/// under `Users`, with a space, and different from the account name.
fn private() -> Vec<String> {
    let env = |key: &str| {
        match key {
            "USERNAME" => Some("alice"),
            "USERDOMAIN" => Some("CORP"),
            "COMPUTERNAME" => Some("ALICE-PC"),
            "USERPROFILE" => Some("D:\\Zo\u{eb} Durand"),
            _ => None,
        }
        .map(String::from)
    };
    words_of(&system(), &env)
}

fn assert_no_secret(dossier: &str) {
    let lower = dossier.to_lowercase();
    for secret in SECRETS {
        assert!(!lower.contains(secret), "{secret:?} leaks in:\n{dossier}");
    }
}

/// The hostile values: each one names the user or the computer in another way.
const EXE: &str = "D:\\Zo\u{eb} Durand\\docs\\sync.exe";
const MESSAGE: &str = "New application started from C:\\Users\\alice\\AppData\\Local\\Temp\\a.exe \
     (folder C:\\Users\\bob\\Downloads, share \\\\srv\\share)";
const NAME: &str = "sync-alice.exe";
const PARENT: &str = "alice-pc-launcher.exe";

fn cmd() -> Vec<String> {
    [
        "sync.exe",
        "--user=alice",
        "runas",
        "/user:CORP\\alice",
        "ssh",
        "alice@10.0.0.5",
        "\\\\srv\\share\\x",
        "--config=D:\\Zo\u{eb} Durand\\conf.ini",
        "--out=C:\\\\Users\\\\bob\\\\out",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

fn proc_(pid: u32, ppid: Option<u32>, name: &str) -> ProcInfo {
    ProcInfo {
        pid,
        ppid,
        name: name.into(),
        exe: Some(EXE.into()),
        cmd: cmd(),
        user: Some("alice".into()),
        state: ProcState::Running,
        cpu: 3.0,
        mem: 1 << 20,
        vmem: 2 << 20,
        threads: Some(2),
        read_bps: 0.0,
        write_bps: 0.0,
        start_time: 0,
        run_time: 100,
        nice: None,
    }
}

fn stored(kind: AnomalyKind, message: &str) -> StoredAnomaly {
    StoredAnomaly {
        ts: T,
        pid: 7,
        name: NAME.into(),
        kind: kind.label_key().into(),
        severity: Severity::Warning.label_key().into(),
        message: message.into(),
    }
}

#[test]
fn the_program_dossier_hides_every_value_that_names_the_user() {
    let procs = [proc_(7, Some(1), NAME), proc_(8, Some(1), NAME)];
    let (sys, extras, zone) = (system(), SnapshotExtras::default(), TimeZone::UTC);
    let identity = AppIdentity {
        display_name: "Sync of Zo\u{eb}".into(),
        publisher: Some("Zo\u{eb} Durand Software".into()),
        signature: Signature::Unsigned,
        description: None,
        icon_key: None,
        package: None,
        impersonation: None,
    };
    let dossier = context_program::build(&ProgramInput {
        name: NAME,
        system: &sys,
        instances: procs.iter().collect(),
        extras: &extras,
        identities: vec![&identity],
        parents: vec![(PARENT.into(), 2)],
        starts_24h: Some(3),
        past_anomalies: vec![stored(AnomalyKind::NewApplication, MESSAGE)],
        usual: None,
        trend: None,
        analysis_off: false,
        tz: &zone,
        private_words: private(),
    });
    assert_no_secret(&dossier);
    // What is not private stays: the program is still described.
    assert!(dossier.contains("a.exe"), "{dossier}");
    assert!(dossier.contains("<user>"), "{dossier}");
    assert!(dossier.contains("--config="), "{dossier}");
}

#[test]
fn the_program_dossier_hides_the_names_in_its_summary_levels_too() {
    // 400 instances push the dossier to its short levels: nothing leaks there either.
    let procs: Vec<ProcInfo> = (1..=400).map(|n| proc_(n, Some(1), NAME)).collect();
    let (sys, extras, zone) = (system(), SnapshotExtras::default(), TimeZone::UTC);
    let dossier = context_program::build(&ProgramInput {
        name: NAME,
        system: &sys,
        instances: procs.iter().collect(),
        extras: &extras,
        identities: vec![],
        parents: vec![(PARENT.into(), 400)],
        starts_24h: None,
        past_anomalies: vec![stored(AnomalyKind::NewApplication, MESSAGE)],
        usual: None,
        trend: None,
        analysis_off: false,
        tz: &zone,
        private_words: private(),
    });
    assert_no_secret(&dossier);
}

#[test]
fn the_process_dossier_hides_every_value_that_names_the_user() {
    let target = proc_(7, Some(1), NAME);
    let parent = proc_(1, None, PARENT);
    let child = proc_(8, Some(7), "child-of-alice.exe");
    let sys = system();
    let active = Anomaly {
        pid: 7,
        name: NAME.into(),
        kind: AnomalyKind::NewApplication,
        severity: Severity::Warning,
        message: MESSAGE.into(),
        since: T,
    };
    let dossier = context::build(&ContextInput {
        tz: &TimeZone::UTC,
        proc_: &target,
        parent: Some(&parent),
        children: vec![&child],
        system: &sys,
        series: None,
        active_anomalies: vec![&active],
        past_anomalies: vec![stored(AnomalyKind::NewApplication, MESSAGE)],
        starts_24h: Some(3),
        private_words: private(),
    });
    assert_no_secret(&dossier);
    assert!(dossier.contains("a.exe"), "{dossier}");
}

#[test]
fn the_alert_dossier_hides_every_value_that_names_the_user() {
    let alert = AlertRef {
        ts: T,
        pid: 7,
        name: NAME.into(),
        kind: AnomalyKind::NewApplication.label_key().into(),
    };
    let sys = system();
    let mut i = AlertInput::new(&alert, &sys);
    i.zone = TimeZone::fixed(tz::offset(1));
    i.private_words = private();
    i.presence = Presence::Gone { last_exit: None };
    i.neighbours = vec![stored(AnomalyKind::NewApplication, MESSAGE)];
    i.events = vec![StoredEventCmd {
        event: StoredEvent {
            ts: T - 60.0,
            pid: 7,
            name: NAME.into(),
            kind: "start".into(),
            lifetime: 0.0,
            parent: PARENT.into(),
        },
        cmd: cmd().join(" "),
    }];
    let dossier = context_alert::build(&i);
    assert_no_secret(&dossier);
}

#[test]
fn the_user_s_profile_folder_is_a_private_word_wherever_it_is() {
    let words = private();
    // Not under `Users`, with a space, different from the account name.
    for text in [
        "D:\\Zo\u{eb} Durand\\docs\\x",
        "D:/Zo\u{eb} Durand/docs/x",
        "\"D:\\Zo\u{eb} Durand\\docs\\x y\"",
        "Durand",
    ] {
        let out = private_text(text, &words);
        assert!(
            !out.contains("Durand") && !out.contains('\u{eb}'),
            "{text} -> {out}"
        );
    }
    assert_eq!(
        private_text("D:\\Zo\u{eb} Durand\\docs", &words),
        "D:\\<private>\\docs"
    );
}

#[test]
fn the_home_folder_of_a_unix_user_is_private_and_root_is_not() {
    let env = |key: &str| match key {
        "HOME" => Some("/home/carol".to_string()),
        _ => None,
    };
    assert!(words_of(&SystemStats::default(), &env).contains(&"carol".to_string()));
    let root = |key: &str| (key == "HOME").then(|| "/root".to_string());
    assert!(words_of(&SystemStats::default(), &root).is_empty());
    // Nothing set, nothing private.
    assert!(words_of(&SystemStats::default(), &|_| None).is_empty());
}

#[test]
fn the_machine_dossier_hides_every_value_that_names_the_user() {
    let use_of = |name: &str| ProgramUse {
        name: name.into(),
        avg_cpu: 1.0,
        avg_mem: 1.0,
        max_cpu: 2.0,
        max_mem: 2,
        samples: 10,
        instances: 1,
    };
    let facts = PeriodFacts {
        top_cpu: vec![use_of(NAME)],
        top_mem: vec![use_of("D:\\Zo\u{eb} Durand\\docs\\sync.exe")],
        alert_groups: vec![GroupedAnomaly {
            name: PARENT.into(),
            kind: "C:\\Users\\bob\\kind".into(),
            severity: "\\\\srv\\sev".into(),
            count: 2,
            first_ts: T,
            last_ts: T + 60.0,
        }],
        alert_group_total: 1,
        alerts: 2,
        most_started: vec![("starter-of-alice.exe".into(), 4)],
        starts_complete: true,
        system: None,
        programs: 2,
        sampling: Sampling {
            minute_stride: 1,
            hour_stride: 1,
        },
    };
    let sys = system();
    let mut i = MachineInput::new(T, T + 86_400.0, &sys);
    i.facts = Some(&facts);
    i.private_words = private();
    i.deviations = vec![(
        "above-alice.exe".into(),
        Deviation::FarAbove {
            cpu_ratio: 3.0,
            mem_ratio: 1.0,
        },
    )];
    i.trends = vec![(
        "growing-alice.exe".into(),
        Trend {
            mem_bytes_per_day: 1e9,
            days: 5,
            r2: 0.9,
        },
    )];
    // The grouped alerts (incidents not computed), then the incidents.
    let groups = context_machine::build(&i);
    assert_no_secret(&groups);
    i.incidents = Some(vec![Incident {
        from: T,
        to: T + 60.0,
        programs: vec![NAME.into()],
        kinds: vec![AnomalyKind::CrashLoop],
        max_severity: Severity::Warning,
        alerts: 3,
        cause: Some(format!("restarted by {PARENT} in D:\\Zo\u{eb} Durand")),
    }]);
    let incidents = context_machine::build(&i);
    assert_no_secret(&incidents);
    // What is not private stays.
    assert!(incidents.contains("restarted by"), "{incidents}");
    assert!(incidents.contains("<private>"), "{incidents}");
}
