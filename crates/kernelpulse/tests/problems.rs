//! Problems tab: safety positioning, ignore button and the list of ignore rules (T19).

mod common;

use std::path::{Path, PathBuf};

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use kernelpulse::ui::{App, Tab};
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind};
use kernelpulse_core::config::{IgnoreBinding, IgnoreRule};
use kernelpulse_core::identity::{AppIdentity, Signature};
use kernelpulse_core::lang::Lang;

const FOOTER_EN: &str = "not a replacement for an antivirus";
const FOOTER_FR: &str = "ne remplace pas un antivirus";
const HINT_EN: &str = "Scan it with your antivirus";
const HINT_FR: &str = "Analysez-le avec votre antivirus";

fn anomaly(pid: u32, name: &str, kind: AnomalyKind) -> Anomaly {
    Anomaly {
        pid,
        name: name.to_string(),
        kind,
        severity: kind.default_severity(),
        message: "injected anomaly".to_string(),
        since: common::FIXTURE_TS - 60.0,
    }
}

fn inject(app: &App, anomalies: Vec<Anomaly>) {
    let mut shared = app.collector.shared.lock().expect("shared state");
    shared.analyzer.active.extend(anomalies);
}

fn app_with(lang: Lang, anomalies: Vec<Anomaly>) -> App {
    let mut settings = common::test_settings(None);
    settings.language = Some(lang);
    let app = App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path());
    inject(&app, anomalies);
    app
}

fn problems_harness(app: App) -> egui_kittest::Harness<'static, App> {
    let mut app = app;
    app.tab = Tab::Problems;
    let mut harness = common::harness(app);
    harness.run();
    harness
}

/// An app whose process 801 runs from a real file, so that its hash can be computed.
fn app_with_real_exe(tag: &str, anomalies: Vec<Anomaly>) -> (App, PathBuf) {
    let exe = std::env::temp_dir().join(format!(
        "kernelpulse-ignore-{tag}-{}.bin",
        std::process::id()
    ));
    std::fs::write(&exe, b"not really an executable").expect("write the fake executable");
    let mut snapshot = common::fixture_snapshot();
    for p in &mut snapshot.processes {
        if p.pid == 801 {
            p.exe = Some(exe.display().to_string());
        }
    }
    let app = App::new_for_test(
        common::test_settings(None),
        snapshot,
        common::temp_db_path(),
    );
    inject(&app, anomalies);
    (app, exe)
}

fn rules(app: &App) -> Vec<IgnoreRule> {
    app.settings.read().expect("settings").ignore.clone()
}

fn identity(signature: Signature) -> AppIdentity {
    AppIdentity {
        display_name: "Firefox".into(),
        publisher: None,
        signature,
        description: None,
        icon_key: None,
        package: None,
        impersonation: None,
    }
}

#[test]
fn problems_tab_shows_disclaimer() {
    for (lang, expected) in [(Lang::En, FOOTER_EN), (Lang::Fr, FOOTER_FR)] {
        // With and without an active anomaly: the line is permanent.
        for anomalies in [
            vec![],
            vec![anomaly(801, "firefox", AnomalyKind::MemoryHog)],
        ] {
            let harness = problems_harness(app_with(lang, anomalies));
            harness.get_by_label_contains(expected);
        }
    }
}

#[test]
fn impersonation_alert_suggests_antivirus_scan() {
    for (lang, hint) in [(Lang::En, HINT_EN), (Lang::Fr, HINT_FR)] {
        let app = app_with(
            lang,
            vec![anomaly(801, "svchost", AnomalyKind::Impersonation)],
        );
        let harness = problems_harness(app);
        let node = harness.get_by_label_contains(hint);
        let text = node
            .accesskit_node()
            .value()
            .expect("hint text")
            .to_lowercase();
        for forbidden in ["safe", "malicious", "sûr", "malveillant"] {
            assert!(!text.contains(forbidden), "{forbidden:?} in {text:?}");
        }
    }
    // No hint for a plain resource anomaly.
    let harness = problems_harness(app_with(
        Lang::En,
        vec![anomaly(801, "firefox", AnomalyKind::MemoryHog)],
    ));
    assert!(harness.query_by_label_contains(HINT_EN).is_none());
}

#[test]
fn unsigned_new_application_suggests_antivirus_scan() {
    let app = app_with(
        Lang::En,
        vec![anomaly(801, "firefox", AnomalyKind::NewApplication)],
    );
    let harness = problems_harness(app);
    harness.get_by_label_contains(HINT_EN);
}

#[test]
fn ignore_button_adds_rule() {
    // Unsigned program: bound to the hash of the file, through the button.
    let (app, exe) = app_with_real_exe(
        "button",
        vec![anomaly(801, "firefox", AnomalyKind::MemoryHog)],
    );
    let mut harness = problems_harness(app);
    harness.get_by_label("Ignore…").click();
    harness.run();
    harness.get_by_label_contains("every anomaly").click();
    harness.run();
    let added = rules(harness.state());
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].exe_path, exe.display().to_string());
    assert_eq!(added[0].kind, None);
    let expected = kernelpulse_core::identity::sha256(&exe).expect("hash");
    assert_eq!(added[0].binding, IgnoreBinding::Sha256(expected));
    let _ = std::fs::remove_file(&exe);

    // Signed program: bound to the verified publisher, and only to the chosen kind.
    let mut app = app_with(Lang::En, vec![]);
    app.ignore_program(
        Path::new("/opt/firefox/firefox"),
        &identity(Signature::Verified {
            signer: "Mozilla Corporation".into(),
        }),
        Some(AnomalyKind::MemoryHog),
    )
    .expect("signed program");
    let added = rules(&app);
    assert_eq!(added.len(), 1);
    assert_eq!(
        added[0].binding,
        IgnoreBinding::Publisher("Mozilla Corporation".into())
    );
    assert_eq!(added[0].kind, Some(AnomalyKind::MemoryHog));
    assert_eq!(added[0].display_name, "Firefox");
}

#[test]
fn all_kinds_rule_does_not_cover_impersonation() {
    // "Ignore every anomaly" removes the other alerts of the program from the list at once,
    // but never the critical impersonation alert.
    let (mut app, exe) = app_with_real_exe(
        "all-kinds",
        vec![
            anomaly(801, "firefox", AnomalyKind::MemoryHog),
            anomaly(801, "firefox", AnomalyKind::Impersonation),
        ],
    );
    app.ignore_program(&exe, &identity(Signature::Unsigned), None)
        .expect("ignore every kind");
    let left: Vec<AnomalyKind> = app
        .collector
        .shared
        .lock()
        .expect("shared state")
        .analyzer
        .active
        .iter()
        .map(|a| a.kind)
        .collect();
    let _ = std::fs::remove_file(&exe);
    assert_eq!(left, vec![AnomalyKind::Impersonation]);
}

fn active_kinds(app: &App) -> Vec<AnomalyKind> {
    let g = app.collector.shared.lock().expect("shared state");
    g.analyzer.active.iter().map(|a| a.kind).collect()
}

#[test]
fn ignoring_leaves_the_other_alerts_of_the_list_in_place() {
    // The alerts come from the collector: the analyzer holds no episode.
    let (mut app, exe) = app_with_real_exe(
        "unrelated",
        vec![
            anomaly(801, "firefox", AnomalyKind::MemoryHog),
            anomaly(802, "svchost.exe", AnomalyKind::Impersonation),
            anomaly(802, "svchost.exe", AnomalyKind::SustainedCpu),
        ],
    );
    app.ignore_program(&exe, &identity(Signature::Unsigned), None)
        .expect("ignore");
    let _ = std::fs::remove_file(&exe);
    assert_eq!(
        active_kinds(&app),
        vec![AnomalyKind::Impersonation, AnomalyKind::SustainedCpu]
    );
}

#[test]
fn ignoring_one_program_keeps_a_grouped_alert_until_it_is_recomputed() {
    let mut group = anomaly(802, "svchost.exe", AnomalyKind::NewApplication);
    group.message = "3 new programs in /opt/x\n/opt/x/a\n/opt/x/b\n/opt/x/c".into();
    let (mut app, exe) = app_with_real_exe("group", vec![group]);
    // The program of process 801 is not the one the alert stands for.
    app.ignore_program(&exe, &identity(Signature::Unsigned), None)
        .expect("ignore");
    let _ = std::fs::remove_file(&exe);
    assert_eq!(active_kinds(&app), vec![AnomalyKind::NewApplication]);
}

#[test]
fn ignore_button_disabled_without_exe_path() {
    // PID 999999 is not in the history: the executable path is unknown.
    let harness = problems_harness(app_with(
        Lang::En,
        vec![anomaly(999_999, "ghost", AnomalyKind::MemoryHog)],
    ));
    let button = harness.get_by_label("Ignore…");
    assert!(button.accesskit_node().is_disabled());
    assert!(rules(harness.state()).is_empty());
}

#[test]
fn ignored_rule_can_be_removed() {
    let mut app = app_with(Lang::En, vec![]);
    app.ignore_program(
        Path::new("/opt/firefox/firefox"),
        &identity(Signature::Verified {
            signer: "Mozilla Corporation".into(),
        }),
        None,
    )
    .expect("signed program");
    let mut harness = problems_harness(app);
    harness.get_by_label_contains("Mozilla Corporation");
    harness.get_by_label("Stop ignoring").click();
    harness.run();
    assert!(rules(harness.state()).is_empty());
    assert!(
        harness
            .query_by_label_contains("Mozilla Corporation")
            .is_none()
    );
}

#[test]
fn new_application_and_impersonation_details_are_localized() {
    use kernelpulse_core::analyzer::Severity;
    let cases = [
        (
            Lang::En,
            "first time this program is seen on this computer",
            "carries the name of svchost.exe",
        ),
        (
            Lang::Fr,
            "première fois que ce programme est vu sur cet ordinateur",
            "porte le nom de svchost.exe",
        ),
    ];
    for (lang, new_app, impersonation) in cases {
        let mut info = anomaly(801, "firefox", AnomalyKind::NewApplication);
        info.severity = Severity::Info;
        info.message = "core english message".into();
        let mut imp = anomaly(802, "svchost.exe", AnomalyKind::Impersonation);
        imp.message = "core english message".into();
        let mut harness = problems_harness(app_with(lang, vec![info, imp]));
        // Information alerts are hidden until the chip is clicked.
        harness
            .get_by_label_contains(if lang == Lang::En {
                "info alerts (1)"
            } else {
                "infos (1)"
            })
            .click();
        harness.run();
        harness.get_by_label_contains(new_app);
        harness.get_by_label_contains(impersonation);
        assert!(
            harness
                .query_by_label_contains("core english message")
                .is_none()
        );
    }
}

// ---------------------------------------------------------------------------------------------
// N6: one line per (program, kind), information alerts hidden by default, tab counter

fn at(mut a: Anomaly, severity: kernelpulse_core::analyzer::Severity) -> Anomaly {
    a.severity = severity;
    a
}

#[test]
fn problems_list_groups_by_program_and_kind_with_a_count() {
    use kernelpulse_core::analyzer::Severity;
    for (lang, three, one) in [
        (Lang::En, "3 episodes", "1 episode"),
        (Lang::Fr, "3 épisodes", "1 épisode"),
    ] {
        let mut anomalies = Vec::new();
        for (i, pid) in [9001u32, 9002, 9003].into_iter().enumerate() {
            let mut a = at(
                anomaly(pid, "ffmpeg", AnomalyKind::MemoryHog),
                Severity::Warning,
            );
            a.since = common::FIXTURE_TS - 600.0 + 100.0 * i as f64;
            anomalies.push(a);
        }
        // Same program, another kind: its own line.
        anomalies.push(at(
            anomaly(9001, "ffmpeg", AnomalyKind::Zombie),
            Severity::Warning,
        ));
        let harness = problems_harness(app_with(lang, anomalies));
        // The "Explain this alert" buttons are named after their alert: only texts count here.
        assert_eq!(
            harness
                .query_all_by_label_contains("ffmpeg")
                .filter(|n| n.accesskit_node().role() != Role::Button)
                .count(),
            2,
            "one line per (program, kind), not one per episode"
        );
        harness.get_by_label_contains(three);
        harness.get_by_label_contains(one);
    }
}

#[test]
fn info_alerts_hidden_by_default_and_chip_shows_the_count() {
    use kernelpulse_core::analyzer::Severity;
    for (lang, show, hide) in [
        (Lang::En, "Show info alerts (2)", "Hide info alerts (2)"),
        (Lang::Fr, "Afficher les infos (2)", "Masquer les infos (2)"),
    ] {
        let anomalies = vec![
            at(
                anomaly(801, "firefox", AnomalyKind::MemoryHog),
                Severity::Warning,
            ),
            at(
                anomaly(802, "quietapp", AnomalyKind::Zombie),
                Severity::Info,
            ),
            at(
                anomaly(803, "otherapp", AnomalyKind::NewApplication),
                Severity::Info,
            ),
        ];
        let mut harness = problems_harness(app_with(lang, anomalies));
        // The "Explain this alert" buttons are named after their alert: a program is on screen
        // when one of its texts or buttons is.
        let on_screen = |h: &egui_kittest::Harness<'static, App>, name: &str| {
            h.query_all_by_label_contains(name).count() > 0
        };
        assert!(on_screen(&harness, "firefox"));
        assert!(!on_screen(&harness, "quietapp"));
        assert!(!on_screen(&harness, "otherapp"));
        harness.get_by_label_contains(show).click();
        harness.run();
        assert!(on_screen(&harness, "quietapp"));
        assert!(on_screen(&harness, "otherapp"));
        harness.get_by_label_contains(hide);
    }
}

#[test]
fn only_hidden_infos_shows_the_chip_not_no_problem() {
    use kernelpulse_core::analyzer::Severity;
    let anomalies = vec![at(
        anomaly(802, "quietapp", AnomalyKind::Zombie),
        Severity::Info,
    )];
    let harness = problems_harness(app_with(Lang::En, anomalies));
    harness.get_by_label_contains("Show info alerts (1)");
    assert!(
        harness
            .query_by_label_contains("No problem detected")
            .is_none()
    );
    assert!(harness.query_by_label_contains("quietapp").is_none());
    // The reminder that nothing detected is not a clean bill of health stays.
    harness.get_by_label_contains("Keep yours turned on");
}

#[test]
fn tab_counter_counts_active_warning_and_critical_episodes() {
    use kernelpulse_core::analyzer::Severity;
    let anomalies = vec![
        at(anomaly(801, "a", AnomalyKind::MemoryHog), Severity::Warning),
        at(
            anomaly(802, "b", AnomalyKind::SustainedCpu),
            Severity::Critical,
        ),
        at(anomaly(803, "c", AnomalyKind::Zombie), Severity::Info),
        at(
            anomaly(804, "d", AnomalyKind::NewApplication),
            Severity::Info,
        ),
    ];
    let harness = problems_harness(app_with(Lang::En, anomalies));
    harness.get_by_label_contains("Problems (2)");
    // Only information alerts: no counter.
    let only_info = vec![at(anomaly(803, "c", AnomalyKind::Zombie), Severity::Info)];
    let harness = problems_harness(app_with(Lang::En, only_info));
    assert!(harness.query_by_label_contains("Problems (").is_none());
}

#[test]
fn grouping_is_never_colour_only() {
    use kernelpulse_core::analyzer::Severity;
    let anomalies = vec![
        at(
            anomaly(9001, "ffmpeg", AnomalyKind::MemoryHog),
            Severity::Warning,
        ),
        at(
            anomaly(9002, "ffmpeg", AnomalyKind::MemoryHog),
            Severity::Critical,
        ),
    ];
    let harness = problems_harness(app_with(Lang::En, anomalies));
    // The count and the severity are words, readable without the colour.
    harness.get_by_label_contains("2 episodes");
    harness.get_by_label_contains("Critical");
}

/// A settings file that still cannot be read: a rule is kept in memory (and hides the alert), but
/// nothing is written over the file, and the user is told.
#[test]
fn a_rule_is_not_written_over_a_settings_file_that_still_cannot_be_read() {
    use kernelpulse_core::config::{Settings, SettingsFault, SettingsRead};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let writes = Arc::new(AtomicUsize::new(0));
    let mut app = app_with(Lang::En, vec![]);
    let counter = writes.clone();
    app.set_settings_writer(move |_: &Settings| {
        counter.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    let unreadable = || SettingsFault::Unreadable("used by another process".into());
    app.set_settings_reader(Arc::new(move || SettingsRead {
        settings: Settings::default(),
        fault: Some(unreadable()),
    }));
    app.set_settings_fault(Some(unreadable()));
    let mut harness = problems_harness(app);
    harness
        .state_mut()
        .ignore_program(
            Path::new("/opt/firefox/firefox"),
            &identity(Signature::Verified {
                signer: "Mozilla Corporation".into(),
            }),
            None,
        )
        .expect("the rule");
    for _ in 0..20 {
        harness.run();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(rules(harness.state()).len(), 1, "active in memory");
    assert_eq!(writes.load(Ordering::SeqCst), 0, "nothing is written");
    assert!(harness.state().settings_fault().is_some());
    harness.get_by_label_contains("not saved yet");
}

#[test]
fn take_stock_opens_the_machine_report_for_the_shared_period() {
    use kernelpulse_ai::subject::AiSubject;
    for (lang, label) in [(Lang::En, "Take stock"), (Lang::Fr, "Faire le point")] {
        let mut harness = problems_harness(app_with(lang, vec![]));
        harness.get_by_label_contains(label).click();
        // The Ai page starts a background job and keeps repainting: a few frames are enough.
        harness.run_steps(3);
        let app = harness.state();
        assert_eq!(app.tab, Tab::Ai, "{lang:?}");
        // The period the other tabs show, ending at the present of the fixture: a day by default.
        assert_eq!(
            app.ai.target,
            Some(AiSubject::Machine {
                from: common::FIXTURE_TS - 86_400.0,
                to: common::FIXTURE_TS
            }),
            "{lang:?}"
        );
    }
}

#[test]
fn take_stock_follows_the_period_chosen_in_another_tab() {
    use kernelpulse::ui::period::Period;
    use kernelpulse_ai::subject::AiSubject;
    let mut app = app_with(
        Lang::En,
        vec![anomaly(801, "firefox", AnomalyKind::MemoryHog)],
    );
    app.period.choose(Period::ThreeHours);
    let mut harness = problems_harness(app);
    harness.get_by_label_contains("Take stock").click();
    // The Ai page starts a background job and keeps repainting: a few frames are enough.
    harness.run_steps(3);
    assert_eq!(
        harness.state().ai.target,
        Some(AiSubject::Machine {
            from: common::FIXTURE_TS - 3.0 * 3600.0,
            to: common::FIXTURE_TS
        })
    );
}

#[test]
fn take_stock_is_there_without_any_alert_too() {
    let harness = problems_harness(app_with(Lang::En, vec![]));
    harness.get_by_label_contains("Take stock");
    harness.get_by_label_contains("No problem");
}

#[test]
fn take_stock_sits_on_the_row_of_the_period_selector() {
    use eframe::egui::accesskit::Role;
    let mut harness = problems_harness(app_with(Lang::En, vec![]));
    let centre = |h: &egui_kittest::Harness<'static, App>| {
        let combo = h.get_by_role(Role::ComboBox).rect().center().y;
        let button = h.get_by_label_contains("Take stock").rect().center().y;
        (combo, button)
    };
    let (combo, button) = centre(&harness);
    assert!(
        (combo - button).abs() < 6.0,
        "the button is at y={button}, the selector at y={combo}"
    );
    // Narrow: it wraps below instead of leaving the panel.
    harness.set_size(eframe::egui::vec2(420.0, 900.0));
    harness.run();
    let button = harness.get_by_label_contains("Take stock").rect();
    assert!(button.max.x <= 420.5 && button.min.x >= -0.5, "{button:?}");
}
