//! The shared contract of lot 3: the results of the local analysis (`insights`), the types of the
//! background tasks (`jobs`) and the hook of the analyzer. The next tasks build on these types:
//! what is pinned here is what they may rely on.

use std::sync::Arc;

use kernelpulse_core::analyzer::{Analyzer, AnomalyKind, Severity};
use kernelpulse_core::config::InsightsSettings;
use kernelpulse_core::insights::{
    BaselineSet, Deviation, Incident, MIN_RELIABLE_MINUTES, Trend, UsualRange, compare,
};
use kernelpulse_core::jobs::{
    Conditions, JobAction, JobInfo, JobKind, JobState, Trigger, WaitReason,
};

const MIB: u64 = 1 << 20;

fn range() -> UsualRange {
    UsualRange {
        minutes: 1_000,
        days: 5,
        cpu_p50: 1.0,
        cpu_p95: 4.0,
        mem_p50: 100 * MIB,
        mem_p95: 200 * MIB,
        mem_max: 300 * MIB,
        instances_p50: 1,
        instances_p95: 2,
    }
}

#[test]
fn a_baseline_set_that_knows_nothing_is_empty() {
    let set = BaselineSet::default();
    assert!(set.is_empty());
    assert!(set.get("firefox.exe").is_none());
}

#[test]
fn ranges_are_found_by_program_name() {
    let set = BaselineSet::from_ranges([("firefox.exe".to_string(), range())]);
    assert!(!set.is_empty());
    assert_eq!(set.get("firefox.exe"), Some(&range()));
    assert!(set.get("chrome.exe").is_none());
}

#[test]
fn too_little_history_is_unknown_never_normal() {
    assert_eq!(MIN_RELIABLE_MINUTES, 240);
    let short = UsualRange {
        minutes: MIN_RELIABLE_MINUTES - 1,
        ..range()
    };
    // Even a value far above the range says nothing without enough history.
    assert_eq!(compare(&short, 0.0, 0, 1), Deviation::Unknown);
    assert_eq!(compare(&short, 90.0, 900 * MIB, 9), Deviation::Unknown);
    let enough = UsualRange {
        minutes: MIN_RELIABLE_MINUTES,
        ..range()
    };
    assert_eq!(compare(&enough, 1.0, 100 * MIB, 1), Deviation::WithinUsual);
}

#[test]
fn a_value_up_to_the_95th_percentile_is_within_the_usual_range() {
    let r = range();
    assert_eq!(compare(&r, 0.0, 0, 0), Deviation::WithinUsual);
    assert_eq!(compare(&r, 4.0, 200 * MIB, 2), Deviation::WithinUsual);
}

#[test]
fn a_value_beyond_the_range_is_above_with_its_ratios() {
    let r = range();
    let Deviation::Above {
        cpu_ratio,
        mem_ratio,
    } = compare(&r, 6.0, 150 * MIB, 1)
    else {
        panic!("expected Above");
    };
    assert!((cpu_ratio - 1.5).abs() < 1e-4, "{cpu_ratio}");
    assert!((mem_ratio - 0.75).abs() < 1e-4, "{mem_ratio}");
}

#[test]
fn twice_the_range_is_far_above() {
    let r = range();
    let Deviation::FarAbove { mem_ratio, .. } = compare(&r, 1.0, 600 * MIB, 1) else {
        panic!("expected FarAbove");
    };
    assert!((mem_ratio - 3.0).abs() < 1e-4, "{mem_ratio}");
    assert!(matches!(
        compare(&r, 8.0, 100 * MIB, 1),
        Deviation::FarAbove { .. }
    ));
}

#[test]
fn more_instances_than_usual_is_above_even_when_the_figures_are_not() {
    let r = range();
    assert!(matches!(
        compare(&r, 1.0, 100 * MIB, 3),
        Deviation::Above { .. }
    ));
}

#[test]
fn a_program_with_a_zero_range_does_not_divide_by_zero() {
    let idle = UsualRange {
        cpu_p95: 0.0,
        mem_p95: 0,
        ..range()
    };
    let d = compare(&idle, 2.0, MIB, 1);
    let (Deviation::Above {
        cpu_ratio,
        mem_ratio,
    }
    | Deviation::FarAbove {
        cpu_ratio,
        mem_ratio,
    }) = d
    else {
        panic!("expected a deviation, got {d:?}");
    };
    assert!(cpu_ratio.is_finite() && mem_ratio.is_finite());
}

#[test]
fn trend_and_incident_are_plain_values() {
    let trend = Trend {
        mem_bytes_per_day: 12.5e6,
        days: 5,
        r2: 0.9,
    };
    assert_eq!(trend.clone(), trend);
    let incident = Incident {
        from: 100.0,
        to: 400.0,
        programs: vec!["a.exe".into(), "b.exe".into()],
        kinds: vec![AnomalyKind::SustainedCpu],
        max_severity: Severity::Warning,
        alerts: 3,
        cause: Some("restarted by svc.exe".into()),
    };
    assert_eq!(incident.clone(), incident);
}

#[test]
fn the_analyzer_carries_the_baselines_it_is_given() {
    assert!(Analyzer::new().usual().is_empty());
    let set = Arc::new(BaselineSet::from_ranges([("a.exe".to_string(), range())]));
    let analyzer = Analyzer::new().with_usual(set.clone());
    assert!(Arc::ptr_eq(analyzer.usual(), &set));
    assert_eq!(analyzer.usual().get("a.exe"), Some(&range()));
}

#[test]
fn insights_are_on_by_default() {
    let s = InsightsSettings::default();
    assert!(s.enabled);
    assert!(s.triage);
}

fn infos() -> Vec<JobInfo> {
    let states = [
        JobState::Scheduled,
        JobState::Waiting(WaitReason::NotIdle),
        JobState::Waiting(WaitReason::OnBattery),
        JobState::Waiting(WaitReason::NotYet),
        JobState::Running,
        JobState::Suspended,
        JobState::Done,
        JobState::Failed("disk full".into()),
        JobState::Cancelled,
    ];
    let triggers = [
        Trigger::Now,
        Trigger::WhenIdle,
        Trigger::At(1_800_000_000.5),
    ];
    let kinds = [
        JobKind::BaselineRefresh,
        JobKind::HistoryScan,
        JobKind::ScheduledAnalysis,
    ];
    states
        .into_iter()
        .enumerate()
        .map(|(i, state)| JobInfo {
            id: i as u64,
            kind: kinds[i % kinds.len()],
            state,
            progress: (i % 2 == 0).then_some((i as u64, 100)),
            trigger: triggers[i % triggers.len()],
            conditions: Conditions {
                only_on_ac: i % 2 == 0,
                only_if_idle: i % 3 == 0,
            },
            created: 1_700_000_000.0,
            updated: 1_700_000_060.25,
            unchecked: Default::default(),
        })
        .collect()
}

#[test]
fn job_types_roundtrip_postcard_and_json() {
    for info in infos() {
        let bytes = postcard::to_stdvec(&info).expect("encode");
        assert_eq!(
            postcard::from_bytes::<JobInfo>(&bytes).expect("decode"),
            info
        );
        let text = serde_json::to_string(&info).expect("json");
        assert_eq!(serde_json::from_str::<JobInfo>(&text).expect("parse"), info);
    }
    for action in [JobAction::Suspend, JobAction::Resume, JobAction::Cancel] {
        let bytes = postcard::to_stdvec(&action).expect("encode");
        assert_eq!(
            postcard::from_bytes::<JobAction>(&bytes).expect("decode"),
            action
        );
    }
}

#[test]
fn no_condition_is_the_default() {
    assert_eq!(
        Conditions::default(),
        Conditions {
            only_on_ac: false,
            only_if_idle: false
        }
    );
}

#[test]
fn every_job_state_and_reason_has_a_label_key() {
    for info in infos() {
        assert!(info.state.label_key().starts_with("jobs.state."));
        assert!(info.kind.label_key().starts_with("jobs.kind."));
    }
    for reason in [
        WaitReason::NotIdle,
        WaitReason::OnBattery,
        WaitReason::NotYet,
    ] {
        assert!(reason.label_key().starts_with("jobs.wait."));
    }
    for d in [
        Deviation::Unknown,
        Deviation::WithinUsual,
        Deviation::Above {
            cpu_ratio: 1.0,
            mem_ratio: 1.0,
        },
        Deviation::FarAbove {
            cpu_ratio: 1.0,
            mem_ratio: 1.0,
        },
    ] {
        assert!(d.label_key().starts_with("insights."));
    }
}
