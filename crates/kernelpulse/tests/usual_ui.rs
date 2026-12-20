//! What the local analysis shows: the usual line of the detail sheet, and the lowered alerts of
//! the Problems tab (a header that counts them, a marker that says why).

mod common;

use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use kernelpulse::i18n;
use kernelpulse::ui::simple::app_card::{self, CardFacts, CardMeasures};
use kernelpulse::ui::simple::app_list::build_rows;
use kernelpulse::ui::simple::file_details::FileState;
use kernelpulse::ui::{App, Tab};
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::config::ThemePref;
use kernelpulse_core::identity::file_info::FileInfo;
use kernelpulse_core::identity::{AppIdentity, Signature};
use kernelpulse_core::insights::{MIN_RELIABLE_MINUTES, UsualRange};
use kernelpulse_core::lang::Lang;

const MIB: u64 = 1 << 20;

fn range(minutes: u32) -> UsualRange {
    UsualRange {
        minutes,
        days: 5,
        cpu_p50: 0.2,
        cpu_p95: 4.6,
        mem_p50: 137 * MIB,
        mem_p95: 547 * MIB,
        mem_max: 900 * MIB,
        instances_p50: 1,
        instances_p95: 3,
    }
}

fn identity() -> AppIdentity {
    AppIdentity {
        display_name: "firefox".into(),
        publisher: None,
        signature: Signature::Unknown,
        description: None,
        icon_key: None,
        package: None,
        impersonation: None,
    }
}

/// The card of firefox, drawn in `lang` with `usual`; the texts on screen.
fn card_texts(lang: Lang, usual: Option<UsualRange>, width: f32, scale: f32) -> Vec<String> {
    card_texts_with(lang, usual, true, width, scale)
}

/// [`card_texts`], with the usual line shown or not (the local analysis on or off).
fn card_texts_with(
    lang: Lang,
    usual: Option<UsualRange>,
    show_usual: bool,
    width: f32,
    scale: f32,
) -> Vec<String> {
    let snapshot = common::fixture_snapshot();
    let rows = build_rows(&snapshot.processes, &snapshot.system, u32::MAX);
    let row = rows.into_iter().find(|r| r.name == "firefox").expect("row");
    let measures = CardMeasures::new(&snapshot, &row);
    let file = FileState::Ready(FileInfo::default());
    let identity = identity();
    let mut h = Harness::builder()
        .with_size(egui::vec2(width, 2400.0))
        .with_context_setup(move |ctx| kernelpulse::ui::init_context(ctx, ThemePref::Dark, scale))
        .build_ui(move |ui| {
            i18n::set_lang(lang);
            let facts = CardFacts {
                measures: &measures,
                file: &file,
                sources: None,
                launch_failed: false,
                can_show_properties: false,
                usual,
                show_usual,
            };
            app_card::show(ui, &row, &identity, lang, &facts);
        });
    h.run();
    for node in h.query_all_by_label_contains("") {
        let rect = node.rect();
        assert!(
            rect.max.x <= width + 0.5 && rect.min.x >= -0.5,
            "{lang:?} x{scale}: {:?} leaves the {width} px panel",
            node.accesskit_node().label()
        );
    }
    h.query_all_by_label_contains("")
        .map(|n| {
            let node = n.accesskit_node();
            node.value()
                .or_else(|| node.label())
                .map(|s| s.to_string())
                .unwrap_or_default()
        })
        .collect()
}

fn has(texts: &[String], needle: &str) -> bool {
    texts.iter().any(|t| t.contains(needle))
}

#[test]
fn the_card_says_what_is_usual_for_the_program() {
    let en = card_texts(Lang::En, Some(range(5_000)), 400.0, 1.0);
    assert!(
        has(&en, "Usual: processor 0.2 to 4.6 % of one core"),
        "{en:?}"
    );
    assert!(has(&en, "memory 137.0 MiB to 547.0 MiB"), "{en:?}");
    assert!(has(&en, "over 5 days"), "{en:?}");
    let fr = card_texts(Lang::Fr, Some(range(5_000)), 400.0, 1.0);
    assert!(
        has(&fr, "Habituel : processeur 0,2 à 4,6 % d'un cœur"),
        "{fr:?}"
    );
    assert!(has(&fr, "mémoire 137,0 Mio à 547,0 Mio"), "{fr:?}");
    assert!(has(&fr, "sur 5 jours"), "{fr:?}");
}

#[test]
fn the_card_says_when_there_is_not_enough_history() {
    for usual in [None, Some(range(MIN_RELIABLE_MINUTES - 1))] {
        let en = card_texts(Lang::En, usual, 400.0, 1.0);
        assert!(has(&en, "Usual: not enough history"), "{en:?}");
        assert!(!has(&en, "0.2 to 4.6"), "{en:?}");
        let fr = card_texts(Lang::Fr, usual, 400.0, 1.0);
        assert!(has(&fr, "Habituel : pas assez d'historique"), "{fr:?}");
    }
}

#[test]
fn the_card_has_no_usual_line_when_the_local_analysis_is_off() {
    for lang in [Lang::En, Lang::Fr] {
        let texts = card_texts_with(lang, Some(range(5_000)), false, 400.0, 1.0);
        assert!(!has(&texts, "Usual"), "{texts:?}");
        assert!(!has(&texts, "Habituel"), "{texts:?}");
        let texts = card_texts_with(lang, None, false, 400.0, 1.0);
        assert!(!has(&texts, "enough history"), "{texts:?}");
        assert!(!has(&texts, "assez d'historique"), "{texts:?}");
    }
}

#[test]
fn the_usual_line_fits_the_narrowest_side_panel() {
    for (lang, scale) in [(Lang::En, 1.5), (Lang::Fr, 1.5), (Lang::Fr, 1.0)] {
        card_texts(lang, Some(range(5_000)), 280.0, scale);
        card_texts(lang, None, 280.0, scale);
    }
}

// ---- Problems ----

fn leak(pid: u32, name: &str, severity: Severity) -> Anomaly {
    Anomaly {
        pid,
        name: name.to_string(),
        kind: AnomalyKind::MemoryLeak,
        severity,
        message: "steady growth of 10.0 MiB/min".to_string(),
        since: common::FIXTURE_TS - 60.0,
    }
}

fn problems(lang: Lang, anomalies: Vec<Anomaly>) -> Harness<'static, App> {
    let mut settings = common::test_settings(None);
    settings.language = Some(lang);
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path());
    app.collector
        .shared
        .lock()
        .expect("shared state")
        .analyzer
        .active
        .extend(anomalies);
    app.tab = Tab::Problems;
    let mut h = common::harness(app);
    h.run();
    h
}

#[test]
fn lowered_alerts_are_counted_and_the_info_alerts_say_why() {
    let alerts = || {
        vec![
            leak(801, "firefox", Severity::Info),
            leak(1000, "postgres", Severity::Info),
            leak(1020, "docker", Severity::Warning),
        ]
    };
    for (lang, header, chip, marker) in [
        (
            Lang::En,
            "2 alerts lowered",
            "Show info alerts (2)",
            "Within the usual range of this program",
        ),
        (
            Lang::Fr,
            "2 alertes abaissées",
            "Afficher les infos (2)",
            "Dans la plage habituelle du programme",
        ),
    ] {
        let mut h = problems(lang, alerts());
        h.get_by_label_contains(header);
        // Hidden with the information alerts: the warning is the only row, and has no marker.
        assert!(h.query_by_label_contains(marker).is_none());
        h.get_by_label(chip).click();
        h.run();
        assert_eq!(h.query_all_by_label_contains(marker).count(), 2);
    }
}

#[test]
fn the_marker_and_the_header_follow_the_setting_at_once() {
    let alerts = vec![leak(801, "firefox", Severity::Info)];
    let mut h = problems(Lang::En, alerts);
    h.get_by_label("Show info alerts (1)").click();
    h.run();
    assert!(
        h.query_by_label_contains("Within the usual range of this program")
            .is_some()
    );
    h.state().settings.write().unwrap().insights.enabled = false;
    h.run();
    assert!(h.query_by_label_contains("usual range").is_none());
    assert!(h.query_by_label_contains("lowered").is_none());
    h.state().settings.write().unwrap().insights.enabled = true;
    h.run();
    assert!(h.query_all_by_label_contains("usual range").count() >= 1);
}

#[test]
fn one_lowered_alert_is_said_in_the_singular() {
    let h = problems(Lang::En, vec![leak(801, "firefox", Severity::Info)]);
    h.get_by_label_contains("1 alert lowered");
}

#[test]
fn without_a_lowered_alert_there_is_no_header_and_no_marker() {
    let h = problems(Lang::En, vec![leak(801, "firefox", Severity::Warning)]);
    assert!(h.query_by_label_contains("lowered").is_none());
    assert!(h.query_by_label_contains("usual range").is_none());
}

#[test]
fn an_information_alert_of_another_kind_is_not_called_lowered() {
    let mut a = leak(801, "firefox", Severity::Info);
    a.kind = AnomalyKind::NewApplication;
    let mut h = problems(Lang::En, vec![a]);
    assert!(h.query_by_label_contains("lowered").is_none());
    h.get_by_label("Show info alerts (1)").click();
    h.run();
    assert!(h.query_by_label_contains("usual range").is_none());
}

/// Clicks a switch on the Settings page, then comes back to the Problems tab.
fn click_in_settings(h: &mut Harness<'static, App>, label: &str) {
    h.state_mut().tab = Tab::Settings;
    h.run();
    h.get_by_label(label).scroll_to_me();
    h.run();
    h.get_by_label(label).click();
    h.run();
    h.run();
    h.state_mut().tab = Tab::Problems;
    h.run();
}

#[test]
fn the_analysis_switch_hides_the_lowered_header_and_the_usual_line_and_keeps_the_alerts() {
    let mut h = problems(Lang::En, vec![leak(801, "firefox", Severity::Info)]);
    h.get_by_label_contains("1 alert lowered");
    click_in_settings(&mut h, "Learn what is usual for each program");
    assert!(!h.state().settings.read().unwrap().insights.enabled);
    assert!(h.query_by_label_contains("lowered").is_none());
    // The alert itself is still there, without the reason of the triage.
    h.get_by_label_contains("Show info alerts").click();
    h.run();
    assert!(h.query_all_by_label_contains("firefox").count() >= 1);
    assert!(h.query_by_label_contains("usual range").is_none());
    click_in_settings(&mut h, "Learn what is usual for each program");
    h.get_by_label_contains("1 alert lowered");
}
