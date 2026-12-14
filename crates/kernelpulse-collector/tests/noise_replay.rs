//! Noise replay bench, notification part: desktop notifications per hour (budgets B1, B3 of S7,
//! B4). The analyzer part (episodes, rows per day) lives in
//! `kernelpulse-core/tests/noise_replay.rs`; the generators are shared by `#[path]`.

#[path = "../../kernelpulse-core/tests/support/noise.rs"]
mod noise;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use anyhow::Result;
use kernelpulse_collector::notify::{Notifications, Notifier};
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::lang::Lang;
use noise::{CycleOutcome, Report, Scenario, replay};

/// One desktop notification and the cycle time that was current when it was sent.
#[derive(Debug, Clone)]
struct Sent {
    at: f64,
    body: String,
}

struct Recording {
    clock: Rc<Cell<f64>>,
    sent: Rc<RefCell<Vec<Sent>>>,
}

impl Notifier for Recording {
    fn send(&self, _title: &str, body: &str) -> Result<()> {
        self.sent.borrow_mut().push(Sent {
            at: self.clock.get(),
            body: body.to_string(),
        });
        Ok(())
    }
}

/// Everything the analyzer found is still there for the policy: the replay has no process list
/// to ask.
fn all_active(_: &Anomaly) -> bool {
    true
}

/// Feeds the anomalies of every cycle to the notification policy, one cycle at a time, then
/// lets two more minutes of quiet cycles go by (the collector keeps cycling: a digest waits for
/// the burst to be over). The collector is taken to have started long before the scenario, so
/// its grace period is over; a time gap inside the scenario starts a new one.
fn notify_all(outcomes: &[CycleOutcome], interval_secs: f64) -> Vec<Sent> {
    let clock = Rc::new(Cell::new(0.0));
    let sent = Rc::new(RefCell::new(Vec::new()));
    let mut n = Notifications::with_start(
        Box::new(Recording {
            clock: clock.clone(),
            sent: sent.clone(),
        }),
        noise::BASE - 3_600.0,
    );
    n.set_expected_interval(interval_secs);
    let mut last = noise::BASE;
    for o in outcomes {
        clock.set(o.ts);
        n.on_anomalies(&o.fresh, &all_active, o.ts, true, Lang::En);
        last = o.ts;
    }
    for i in 1..=(120.0 / interval_secs).ceil() as u32 {
        let ts = last + f64::from(i) * interval_secs;
        clock.set(ts);
        n.on_anomalies(&[], &all_active, ts, true, Lang::En);
    }
    sent.borrow().clone()
}

fn full_report(scenario: &Scenario) -> (Report, Vec<CycleOutcome>, Vec<Sent>) {
    let outcomes = replay(scenario);
    let sent = notify_all(&outcomes, scenario.interval_secs);
    (Report::new(scenario, &outcomes, sent.len()), outcomes, sent)
}

#[test]
fn scenario_generators_are_deterministic() {
    assert_eq!(noise::all(), noise::all());
}

#[test]
fn replay_reports_episodes_rows_and_notifications() {
    let (r, outcomes, sent) = full_report(&noise::s7_impersonation());
    assert_eq!(r.id, "S7");
    assert_eq!(r.rows, r.episodes);
    assert!(r.rows >= 2, "{r:?}");
    assert_eq!(r.notifications, sent.len());
    assert!(r.notifications >= 1, "an impersonation is notified: {r:?}");
    assert_eq!(noise::count_severity(&outcomes, Severity::Critical), 2);
    assert!(
        (r.notifications_per_hour() - r.notifications as f64).abs() < 1e-9,
        "S7 lasts one hour"
    );
}

#[test]
fn quiet_machine_produces_nothing() {
    let (r, _, sent) = full_report(&noise::s8_quiet_machine());
    assert_eq!((r.episodes, r.rows, r.notifications), (0, 0, 0));
    assert!(sent.is_empty());
}

#[test]
fn b1_at_most_one_notification_per_hour_and_none_below_critical() {
    // S7 is left out: impersonations are never held back (B3), so its two alerts are the point.
    for scenario in noise::all().into_iter().filter(|s| s.id != "S7") {
        let (r, outcomes, _) = full_report(&scenario);
        assert!(
            r.notifications_per_hour() <= 1.0 + 1e-9,
            "{}: {:.1} notifications/h (budget 1)",
            r.id,
            r.notifications_per_hour()
        );
        // Anomalies of gravity Attention and Info never notify: the notified count cannot
        // exceed the number of Critical anomalies.
        let critical = noise::count_severity(&outcomes, Severity::Critical);
        assert!(r.notifications <= critical, "{}: {r:?}", r.id);
    }
}

#[test]
fn b3_s7_impersonation_is_notified_in_the_same_cycle_and_never_delayed() {
    let (_, outcomes, sent) = full_report(&noise::s7_impersonation());
    let cycles: Vec<f64> = outcomes
        .iter()
        .filter(|o| o.fresh.iter().any(|a| a.kind == AnomalyKind::Impersonation))
        .map(|o| o.ts)
        .collect();
    assert_eq!(cycles.len(), 2);
    for ts in cycles {
        assert!(
            sent.iter().any(|s| (s.at - ts).abs() < f64::EPSILON),
            "no notification in the cycle {ts} of the impersonation: {sent:?}"
        );
    }
}

#[test]
fn b4_global_cap_three_per_ten_minutes_then_one_digest() {
    // Ten different programs go critical within one minute.
    let kinds = [AnomalyKind::ForkBomb, AnomalyKind::SustainedCpu];
    let outcomes: Vec<CycleOutcome> = (0..10)
        .map(|i| {
            let ts = noise::BASE + i as f64 * 6.0;
            let a = Anomaly {
                pid: 4_000 + i,
                name: format!("burst-{i}"),
                kind: kinds[i as usize % 2],
                severity: Severity::Critical,
                message: "synthetic".into(),
                since: ts,
            };
            CycleOutcome { ts, fresh: vec![a] }
        })
        .collect();
    let sent = notify_all(&outcomes, 6.0);
    assert_eq!(
        sent.len(),
        4,
        "expected 3 bubbles then exactly one digest, got {} messages",
        sent.len()
    );
    // The digest is the last message, sent after the cap was hit, and it counts the 7
    // programs that did not get a bubble (fixed sentence plus a number).
    let digest = &sent[3];
    assert!(
        digest.body.contains('7'),
        "digest must count the 7 remaining problems: {:?}",
        digest.body
    );
    assert!(digest.at >= sent[2].at, "digest comes after the bubbles");
    for bubble in &sent[..3] {
        assert!(
            bubble.body.contains("burst-"),
            "individual bubble names its program: {:?}",
            bubble.body
        );
    }
}
