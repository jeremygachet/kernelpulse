//! Noise replay bench, analyzer part: episodes per hour and rows per day (budgets B2, B3 of S6).
//! The notification part lives in `kernelpulse-collector/tests/noise_replay.rs`.

#[path = "support/noise.rs"]
mod noise;

use kernelpulse_core::analyzer::AnomalyKind;
use noise::{Report, Scenario, all, replay};

fn report_of(scenario: &Scenario) -> Report {
    Report::new(scenario, &replay(scenario), 0)
}

fn assert_b2(scenario: &Scenario) {
    let r = report_of(scenario);
    assert!(
        r.episodes_per_hour() <= 30.0,
        "{}: {:.0} episodes/h (budget 30)",
        r.id,
        r.episodes_per_hour()
    );
    assert!(
        r.rows_per_day() <= 1000.0,
        "{}: {:.0} rows/day (budget 1000)",
        r.id,
        r.rows_per_day()
    );
}

#[test]
fn scenario_generators_are_deterministic() {
    let first = all();
    let second = all();
    assert_eq!(first.len(), 8);
    assert_eq!(first, second);
    let ids: Vec<_> = first.iter().map(|s| s.id).collect();
    assert_eq!(ids, ["S1", "S2", "S3", "S4", "S5", "S6", "S7", "S8"]);
    for s in &first {
        assert!(!s.cycles.is_empty(), "{}", s.id);
        let ts: Vec<f64> = s.cycles.iter().map(|c| c.snapshot.system.ts).collect();
        assert!(ts.windows(2).all(|w| w[0] < w[1]), "{} time order", s.id);
    }
    // The replay itself is deterministic too.
    let s1 = noise::s1_shell_loop();
    assert_eq!(replay(&s1), replay(&s1));
}

#[test]
fn replay_reports_episodes_and_rows() {
    let s = noise::s7_impersonation();
    let outcomes = replay(&s);
    let r = Report::new(&s, &outcomes, 0);
    assert_eq!(r.id, "S7");
    assert_eq!(r.rows, r.episodes);
    let impersonations = outcomes
        .iter()
        .flat_map(|o| &o.fresh)
        .filter(|a| a.kind == AnomalyKind::Impersonation)
        .count();
    assert_eq!(impersonations, 2);
    assert!((r.episodes_per_hour() - r.episodes as f64).abs() < 1e-9);
    assert!((r.rows_per_day() - r.rows as f64 * 24.0).abs() < 1e-9);
}

/// Temporary characterization test: N2 removes it in its `feat:` commit.
#[test]
fn baseline_shell_loop_reproduces_the_flood() {
    let r = report_of(&noise::s1_shell_loop());
    assert!(
        r.episodes_per_hour() >= 100.0,
        "S1 gives {:.0} new anomalies/h",
        r.episodes_per_hour()
    );
}

#[test]
fn quiet_machine_produces_nothing() {
    let s = noise::s8_quiet_machine();
    let outcomes = replay(&s);
    assert!(outcomes.iter().all(|o| o.fresh.is_empty()));
    assert_eq!(report_of(&s).rows, 0);
}

#[test]
#[ignore = "red until N2"]
fn b2_s1_shell_loop_stays_within_budget() {
    assert_b2(&noise::s1_shell_loop());
}

#[test]
#[ignore = "red until N2"]
fn b2_s3_worker_pool_stays_within_budget() {
    assert_b2(&noise::s3_worker_pool());
}

#[test]
#[ignore = "red until N3"]
fn b2_s2_compile_burst_stays_within_budget() {
    assert_b2(&noise::s2_compile_burst());
}

#[test]
#[ignore = "red until N3"]
fn b2_s4_browser_helpers_stay_within_budget() {
    assert_b2(&noise::s4_browser_helpers());
}

#[test]
#[ignore = "red until N3"]
fn b2_combined_s1_to_s4_stays_within_budget() {
    let reports: Vec<Report> = [
        noise::s1_shell_loop(),
        noise::s2_compile_burst(),
        noise::s3_worker_pool(),
        noise::s4_browser_helpers(),
    ]
    .iter()
    .map(report_of)
    .collect();
    let per_hour: f64 = reports.iter().map(Report::episodes_per_hour).sum();
    let per_day: f64 = reports.iter().map(Report::rows_per_day).sum();
    assert!(per_hour <= 30.0, "{per_hour:.0} episodes/h (budget 30)");
    assert!(per_day <= 1000.0, "{per_day:.0} rows/day (budget 1000)");
}

#[test]
#[ignore = "red until N3"]
fn b3_s6_crash_loop_is_reported_once_within_120s() {
    let s = noise::s6_crash_loop();
    let loops: Vec<_> = replay(&s)
        .into_iter()
        .flat_map(|o| o.fresh)
        .filter(|a| a.name == "mydaemon" && a.kind == AnomalyKind::CrashLoop)
        .collect();
    assert_eq!(loops.len(), 1, "reported {} times: {loops:?}", loops.len());
    assert!(
        loops[0].since - noise::BASE <= 120.0,
        "reported after {:.0} s",
        loops[0].since - noise::BASE
    );
}
