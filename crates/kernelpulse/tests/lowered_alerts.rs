//! An alert that the triage lowered to information is never hidden without a reason: the simple
//! mode and the History say that it is within the usual range of its program, as the Problems tab
//! does, and every such mark follows the switch of the local analysis.

mod common;

use std::path::Path;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use kernelpulse::ui::simple::IdentityProvider;
use kernelpulse::ui::{App, Tab};
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::config::UiMode;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::identity::{AppIdentity, Signature};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::now_ts;

type H = Harness<'static, App>;

/// Identities are scripted: nothing reads the files of the machine.
struct Scripted;

impl IdentityProvider for Scripted {
    fn identify(&self, exe: &Path, _lang: Lang) -> AppIdentity {
        AppIdentity {
            display_name: exe
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
            publisher: None,
            signature: Signature::Unknown,
            description: None,
            icon_key: None,
            package: None,
            impersonation: None,
        }
    }
}

fn alert(pid: u32, name: &str, kind: AnomalyKind, severity: Severity) -> Anomaly {
    Anomaly {
        pid,
        name: name.to_string(),
        kind,
        severity,
        message: "steady growth of 10.0 MiB/min".to_string(),
        since: now_ts() - 60.0,
    }
}

fn simple(lang: Lang, alerts: Vec<Anomaly>) -> H {
    let mut settings = common::test_settings(None);
    settings.language = Some(lang);
    settings.ui_mode = Some(UiMode::Simple);
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path());
    app.set_identity_provider(Box::new(Scripted));
    app.collector
        .shared
        .lock()
        .expect("shared state")
        .analyzer
        .active
        .extend(alerts);
    let mut h = common::harness(app);
    h.run();
    h
}

const WITHIN: &str = "Within the usual range of this program";
const WITHIN_FR: &str = "Dans la plage habituelle du programme";

#[test]
fn the_simple_feed_counts_the_lowered_alerts_and_says_why_on_their_card() {
    let alerts = || {
        vec![
            alert(801, "firefox", AnomalyKind::MemoryLeak, Severity::Info),
            alert(1000, "postgres", AnomalyKind::SustainedCpu, Severity::Info),
            alert(1020, "docker", AnomalyKind::MemoryLeak, Severity::Warning),
        ]
    };
    for (lang, header, chip, marker) in [
        (
            Lang::En,
            "2 alerts lowered to information: within the usual range of their program",
            "Show info alerts (2)",
            WITHIN,
        ),
        (
            Lang::Fr,
            "2 alertes abaissées en information : dans la plage habituelle de leur programme",
            "Afficher les infos (2)",
            WITHIN_FR,
        ),
    ] {
        let mut h = simple(lang, alerts());
        // The header is there while the information alerts are still behind their chip.
        h.get_by_label_contains(header);
        assert!(h.query_by_label_contains(marker).is_none());
        h.get_by_label(chip).click();
        h.run();
        assert_eq!(h.query_all_by_label_contains(marker).count(), 2, "{lang:?}");
    }
}

#[test]
fn one_lowered_alert_is_said_in_the_singular_in_the_simple_feed() {
    let h = simple(
        Lang::En,
        vec![alert(
            801,
            "firefox",
            AnomalyKind::MemoryLeak,
            Severity::Info,
        )],
    );
    h.get_by_label_contains(
        "1 alert lowered to information: within the usual range of its program",
    );
}

#[test]
fn an_information_alert_of_another_kind_is_not_called_lowered_in_the_simple_feed() {
    let mut h = simple(
        Lang::En,
        vec![alert(
            801,
            "firefox",
            AnomalyKind::NewApplication,
            Severity::Info,
        )],
    );
    assert!(h.query_by_label_contains("lowered").is_none());
    h.get_by_label("Show info alerts (1)").click();
    h.run();
    assert!(h.query_by_label_contains("usual range").is_none());
}

#[test]
fn the_simple_feed_follows_the_switch_of_the_local_analysis() {
    let mut h = simple(
        Lang::En,
        vec![alert(
            801,
            "firefox",
            AnomalyKind::MemoryLeak,
            Severity::Info,
        )],
    );
    h.get_by_label("Show info alerts (1)").click();
    h.run();
    assert!(h.query_by_label_contains(WITHIN).is_some());
    h.state().settings.write().unwrap().insights.enabled = false;
    h.run();
    assert!(h.query_by_label_contains("usual range").is_none());
    assert!(h.query_by_label_contains("lowered").is_none());
    // The alert itself is still there.
    assert!(h.query_all_by_label_contains("firefox").count() >= 1);
    h.state().settings.write().unwrap().insights.enabled = true;
    h.run();
    assert!(h.query_by_label_contains(WITHIN).is_some());
}

// ---- History ----

/// The History tab on a database that holds `alerts`, on the list of past anomalies.
fn history(lang: Lang, alerts: &[Anomaly]) -> H {
    let db = common::temp_db_path();
    Store::open(&db).unwrap().record_anomalies(alerts).unwrap();
    let mut settings = common::test_settings(None);
    settings.language = Some(lang);
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), db);
    app.tab = Tab::History;
    let mut h = common::harness(app);
    let tab = format!("({})", alerts.len());
    for _ in 0..100 {
        h.step();
        if h.query_by_label_contains(&tab).is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let label = if lang == Lang::En {
        "Past anomalies"
    } else {
        "Anomalies passées"
    };
    h.get_by_label_contains(label).click();
    for _ in 0..40 {
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    h
}

#[test]
fn the_history_marks_a_lowered_row_and_only_that_one() {
    let alerts = [
        alert(801, "firefox", AnomalyKind::MemoryLeak, Severity::Info),
        alert(1020, "docker", AnomalyKind::MemoryLeak, Severity::Warning),
        alert(
            1000,
            "newcomer",
            AnomalyKind::NewApplication,
            Severity::Info,
        ),
    ];
    for (lang, marker) in [(Lang::En, WITHIN), (Lang::Fr, WITHIN_FR)] {
        let h = history(lang, &alerts);
        assert_eq!(h.query_all_by_label_contains(marker).count(), 1, "{lang:?}");
    }
}

#[test]
fn the_history_marker_follows_the_switch_of_the_local_analysis() {
    let alerts = [alert(
        801,
        "firefox",
        AnomalyKind::MemoryLeak,
        Severity::Info,
    )];
    let mut h = history(Lang::En, &alerts);
    assert!(h.query_by_label_contains(WITHIN).is_some());
    h.state().settings.write().unwrap().insights.enabled = false;
    h.step();
    h.step();
    assert!(h.query_by_label_contains("usual range").is_none());
    h.state().settings.write().unwrap().insights.enabled = true;
    h.step();
    h.step();
    assert!(h.query_by_label_contains(WITHIN).is_some());
}
