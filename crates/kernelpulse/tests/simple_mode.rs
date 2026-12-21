//! Simple mode (T31): one row per application, impact levels, application card, alert feed with
//! "ignore in future", the Simple / Advanced toggle, and the "not an antivirus" positioning
//! (first-launch notice, permanent footer, tooltip of the Verified badge, scan hints).
//!
//! The simple mode builds its own settings (`ui_mode: Some(Simple)`, or `None` for the first
//! launch): `common::test_app` stays in advanced mode.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::{Harness, SnapshotOptions};
use kernelpulse::i18n;
use kernelpulse::ui::confirm::{ActionRequest, ActionRunner};
use kernelpulse::ui::simple::IdentityProvider;
use kernelpulse::ui::simple::app_list::{Impact, build_rows};
use kernelpulse::ui::theme::Level;
use kernelpulse::ui::tour::model::TOUR_VERSION;
use kernelpulse::ui::{App, Tab};
use kernelpulse_ai::subject::AiSubject;
use kernelpulse_core::actions::{
    Action, ActionError, Plan, ProcTarget, ProtectedList, Scope, TreeReport, plan,
};
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::config::{
    IgnoreBinding, Offer, Os, Settings, ThemePref, TutorialState, UiMode,
};
use kernelpulse_core::identity::{AppIdentity, LocalizedText, Signature};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{ProcInfo, Snapshot};

/// A PID that is none of the fixture's: the interface itself.
const OWN_PID: u32 = 4_000_000_000;
const PUBLISHER: &str = "Mozilla Corporation";
const FIREFOX_EXE: &str = "/usr/bin/firefox";

/// Identities are scripted: nothing reads the machine's files, signatures or package manager.
struct Scripted {
    signature: Signature,
}

impl IdentityProvider for Scripted {
    fn identify(&self, exe: &Path, _lang: Lang) -> AppIdentity {
        let is_firefox = exe == Path::new(FIREFOX_EXE);
        let name = exe
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        AppIdentity {
            display_name: if is_firefox { "Firefox".into() } else { name },
            publisher: is_firefox.then(|| PUBLISHER.to_string()),
            signature: if is_firefox {
                self.signature.clone()
            } else {
                Signature::Unknown
            },
            description: is_firefox.then(|| LocalizedText {
                en: "Web browser".into(),
                fr: "Navigateur web".into(),
            }),
            icon_key: None,
            package: None,
            impersonation: None,
        }
    }
}

fn verified() -> Signature {
    Signature::Verified {
        signer: PUBLISHER.into(),
    }
}

fn settings(mode: Option<UiMode>, lang: Lang, theme: ThemePref) -> Settings {
    Settings {
        ui_mode: mode,
        language: Some(lang),
        theme,
        not_antivirus_notice_seen: true,
        // Frozen as done: the tour offer card would appear in every test and every screenshot.
        tutorial: TutorialState {
            version_seen: TOUR_VERSION,
            offer: Offer::Done,
        },
        ..Settings::default()
    }
}

/// Fixture snapshot with two more `firefox` processes (three instances in all).
fn snapshot() -> Snapshot {
    let mut snapshot = common::fixture_snapshot();
    let firefox = snapshot
        .processes
        .iter()
        .find(|p| p.pid == 801)
        .expect("firefox")
        .clone();
    for pid in [802, 803] {
        snapshot.processes.push(ProcInfo {
            pid,
            start_time: 1_699_990_000 + u64::from(pid),
            cpu: 1.0,
            mem: 100 * 1024 * 1024,
            ..firefox.clone()
        });
    }
    snapshot
}

fn simple_app(settings: Settings, signature: Signature) -> App {
    let mut app = App::new_for_test(settings, snapshot(), common::temp_db_path());
    app.set_identity_provider(Box::new(Scripted { signature }));
    app
}

fn default_app(signature: Signature) -> App {
    simple_app(
        settings(Some(UiMode::Simple), Lang::En, ThemePref::Dark),
        signature,
    )
}

fn run(app: App) -> Harness<'static, App> {
    let mut harness = common::harness(app);
    harness.run();
    harness
}

fn anomaly(pid: u32, name: &str, kind: AnomalyKind, severity: Severity) -> Anomaly {
    Anomaly {
        pid,
        name: name.to_string(),
        kind,
        severity,
        message: "injected anomaly".to_string(),
        since: common::FIXTURE_TS - 60.0,
    }
}

fn inject(app: &App, anomalies: Vec<Anomaly>) {
    let mut shared = app.collector.shared.lock().expect("shared state");
    shared.analyzer.active.extend(anomalies);
}

/// Text of a node: its value (labels) or its label (buttons).
fn text_of(node: &egui_kittest::Node<'_>) -> String {
    let n = node.accesskit_node();
    n.value()
        .or_else(|| n.label())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// Application list
// ---------------------------------------------------------------------------------------------

#[test]
fn one_row_per_application() {
    let snapshot = snapshot();
    let rows = build_rows(&snapshot.processes, &snapshot.system, OWN_PID);
    let firefox: Vec<_> = rows.iter().filter(|r| r.name == "firefox").collect();
    assert_eq!(firefox.len(), 1, "three processes, one row");
    assert_eq!(firefox[0].instances, 3);
    assert_eq!(firefox[0].pids.len(), 3);

    // And on screen: one name, and the count of instances.
    let harness = run(default_app(verified()));
    assert_eq!(harness.query_all_by_label("Firefox").count(), 1);
    harness.get_by_label("6 processes");
}

#[test]
fn impact_levels_follow_thresholds() {
    // (CPU % of the machine, memory % of the RAM) -> impact.
    for (cpu, mem, expected) in [
        (0.0, 0.0, Impact::Low),
        (4.9, 2.9, Impact::Low),
        (5.0, 0.0, Impact::Medium),
        (0.0, 3.0, Impact::Medium),
        (24.9, 9.9, Impact::Medium),
        (25.0, 0.0, Impact::High),
        (0.0, 10.0, Impact::High),
        (80.0, 50.0, Impact::High),
    ] {
        assert_eq!(Impact::classify(cpu, mem), expected, "cpu {cpu}, mem {mem}");
    }

    // The fixture: rustc runs at 250 % of one core on 8 cores = 31 % of the machine.
    let snapshot = snapshot();
    let rows = build_rows(&snapshot.processes, &snapshot.system, OWN_PID);
    let rustc = rows.iter().find(|r| r.name == "rustc").expect("rustc");
    assert_eq!(rustc.impact, Impact::High);
    let cron = rows.iter().find(|r| r.name == "cron").expect("cron");
    assert_eq!(cron.impact, Impact::Low);
    // The heaviest application comes first.
    assert_eq!(rows[0].name, "rustc");
}

#[test]
fn impact_is_never_colour_only() {
    let harness = run(default_app(verified()));
    for (word, level) in [("High", Level::Crit), ("Medium", Level::Warn)] {
        let nodes: Vec<_> = harness.query_all_by_label_contains(word).collect();
        assert!(!nodes.is_empty(), "no {word} impact on screen");
        assert!(
            nodes
                .iter()
                .any(|n| text_of(n).contains(level.icon()) && text_of(n).contains(word)),
            "{word} is shown without its icon"
        );
    }
}

#[test]
fn unsigned_badge_shown() {
    let harness = run(default_app(Signature::Unsigned));
    let node = harness.get_by_label_contains("Unsigned");
    assert!(text_of(&node).contains(Level::Warn.icon()), "icon and word");
    assert!(harness.query_by_label_contains("Verified").is_none());
}

#[test]
fn verified_badge_shown_with_icon_and_word() {
    let harness = run(default_app(verified()));
    let node = harness.get_by_label_contains("Verified");
    assert!(text_of(&node).contains(Level::Ok.icon()), "icon and word");
}

// ---------------------------------------------------------------------------------------------
// Closing an application
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Default)]
struct Calls(Arc<Mutex<Vec<ActionRequest>>>);

impl Calls {
    fn all(&self) -> Vec<ActionRequest> {
        self.0.lock().expect("calls").clone()
    }
}

/// Records every request instead of sending it.
struct MockRunner {
    list: ProtectedList,
    calls: Calls,
}

impl ActionRunner for MockRunner {
    fn os(&self) -> Os {
        Os::Linux
    }

    fn plan(&self, scope: Scope, target: &ProcTarget, procs: &[ProcInfo]) -> Plan {
        plan(scope, target, procs, &self.list, OWN_PID)
    }

    fn run(&self, request: &ActionRequest, procs: &[ProcInfo]) -> Result<TreeReport, ActionError> {
        self.calls.0.lock().expect("calls").push(request.clone());
        let sent = procs
            .iter()
            .filter(|p| p.name == request.target.name)
            .map(|p| p.pid)
            .collect();
        Ok(TreeReport {
            sent,
            failed: vec![],
        })
    }
}

fn close_harness(list: ProtectedList) -> (Harness<'static, App>, Calls) {
    let calls = Calls::default();
    let mut app = default_app(verified());
    app.set_action_runner(Box::new(MockRunner {
        list,
        calls: calls.clone(),
    }));
    let mut harness = run(app);
    // Open the card of the application.
    harness
        .get_by_role_and_label(Role::Button, "Firefox")
        .click();
    harness.run();
    (harness, calls)
}

#[test]
fn close_button_confirms_then_closes_all_instances() {
    let (mut harness, calls) = close_harness(ProtectedList::empty());
    harness.get_by_role_and_label(Role::Button, "Close").click();
    harness.run();
    assert!(calls.all().is_empty(), "nothing is sent before confirming");
    assert!(harness.state().pending.is_some(), "the confirmation opens");

    harness
        .get_by_role_and_label(Role::Button, "Terminate")
        .click();
    harness.run();
    let calls = calls.all();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].scope, Scope::Group, "every instance, not one");
    assert_eq!(calls[0].action, Action::Terminate);
    assert_eq!(calls[0].target.name, "firefox");
    assert_eq!(calls[0].typed_name, None);
}

/// KernelPulse never stops its own processes: the row's Kill is unavailable for it, and so is the
/// card's Close, for the same reason.
#[test]
fn close_is_unavailable_for_kernelpulse_itself() {
    let mut app = default_app(verified());
    {
        let mut shared = app.collector.shared.lock().expect("shared state");
        let own = ProcInfo {
            pid: std::process::id(),
            name: "kernelpulse".into(),
            exe: Some("/usr/bin/kernelpulse".into()),
            // The busiest program: its row is the first of the list.
            cpu: 800.0,
            ..shared.snapshot.processes[0].clone()
        };
        shared.snapshot.processes.push(own);
    }
    let calls = Calls::default();
    app.set_action_runner(Box::new(MockRunner {
        list: ProtectedList::empty(),
        calls: calls.clone(),
    }));
    let mut harness = run(app);
    harness
        .get_by_role_and_label(Role::Button, "kernelpulse")
        .click();
    harness.run();
    let close = harness.get_by_role_and_label(Role::Button, "Close");
    assert!(close.accesskit_node().is_disabled(), "Close is enabled");
    let pos = close.rect().center();
    harness.hover_at(pos);
    harness.run_steps(4);
    harness.get_by_label_contains("KernelPulse itself");
    assert!(harness.state().pending.is_none());
    assert!(calls.all().is_empty());
}

/// KernelPulse with a process of another program under it: the row still has something to kill, but
/// Close acts on the instances by name, and none is left.
#[test]
fn close_is_unavailable_for_kernelpulse_even_with_a_child_under_it() {
    let app = default_app(verified());
    {
        let mut shared = app.collector.shared.lock().expect("shared state");
        let template = shared.snapshot.processes[0].clone();
        let own = ProcInfo {
            pid: std::process::id(),
            name: "kernelpulse".into(),
            exe: Some("/usr/bin/kernelpulse".into()),
            cpu: 800.0,
            ..template.clone()
        };
        let child = ProcInfo {
            pid: 4_242,
            ppid: Some(own.pid),
            name: "worker".into(),
            exe: Some("/usr/bin/worker".into()),
            ..template
        };
        shared.snapshot.processes.push(own);
        shared.snapshot.processes.push(child);
    }
    let mut harness = run(app);
    harness
        .get_by_role_and_label(Role::Button, "kernelpulse")
        .click();
    harness.run();
    let close = harness.get_by_role_and_label(Role::Button, "Close");
    assert!(close.accesskit_node().is_disabled(), "Close is enabled");
}

/// The reason a Close is unavailable is also given to the screen reader, as the row menu does.
#[test]
fn the_reason_close_is_unavailable_is_the_description_of_the_button() {
    let app = default_app(verified());
    {
        let mut shared = app.collector.shared.lock().expect("shared state");
        let own = ProcInfo {
            pid: std::process::id(),
            name: "kernelpulse".into(),
            exe: Some("/usr/bin/kernelpulse".into()),
            cpu: 800.0,
            ..shared.snapshot.processes[0].clone()
        };
        shared.snapshot.processes.push(own);
    }
    let mut harness = run(app);
    harness
        .get_by_role_and_label(Role::Button, "kernelpulse")
        .click();
    harness.run();
    let close = harness.get_by_role_and_label(Role::Button, "Close");
    let described = close.accesskit_node().description().unwrap_or_default();
    assert!(described.contains("KernelPulse itself"), "{described:?}");
}

#[test]
fn protected_app_close_requires_typed_name() {
    let label = "Type the exact process name to confirm:";
    // One instance of the application is protected: the whole group asks for the name.
    let (mut harness, calls) = close_harness(ProtectedList::empty().with_pid(802));
    harness.get_by_role_and_label(Role::Button, "Close").click();
    harness.run();
    assert!(
        harness
            .get_by_role_and_label(Role::Button, "Terminate")
            .accesskit_node()
            .is_disabled(),
        "disabled until the name is typed"
    );

    harness
        .get_by_role_and_label(Role::TextInput, label)
        .focus();
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, label)
        .type_text("firefo");
    harness.run();
    assert!(
        harness
            .get_by_role_and_label(Role::Button, "Terminate")
            .accesskit_node()
            .is_disabled(),
        "a partial name does not unlock the button"
    );
    harness
        .get_by_role_and_label(Role::TextInput, label)
        .type_text("x");
    harness.run();
    let button = harness.get_by_role_and_label(Role::Button, "Terminate");
    assert!(!button.accesskit_node().is_disabled());
    button.click();
    harness.run();
    let calls = calls.all();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].typed_name.as_deref(), Some("firefox"));
}

#[test]
fn explain_with_ai_opens_the_ai_tab_on_the_application() {
    let (mut harness, _) = close_harness(ProtectedList::empty());
    harness
        .get_by_role_and_label(Role::Button, "Explain with AI")
        .click();
    harness.run();
    let state = harness.state();
    assert_eq!(state.tab, Tab::Ai);
    // A card is a program: it is explained as one, whatever its number of processes.
    assert_eq!(
        state.ai.target,
        Some(AiSubject::Program("firefox".to_string()))
    );
}

#[test]
fn explain_with_ai_on_a_single_process_card_opens_the_program() {
    let mut harness = run(default_app(verified()));
    harness.get_by_role_and_label(Role::Button, "rustc").click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Explain with AI")
        .click();
    harness.run();
    let state = harness.state();
    assert_eq!(state.tab, Tab::Ai);
    // Only the dossier of the program carries the usual range and the trend.
    assert_eq!(
        state.ai.target,
        Some(AiSubject::Program("rustc".to_string()))
    );
}

// ---------------------------------------------------------------------------------------------
// Alert feed
// ---------------------------------------------------------------------------------------------

fn rules(app: &App) -> Vec<kernelpulse_core::config::IgnoreRule> {
    app.settings.read().expect("settings").ignore.clone()
}

#[test]
fn explain_in_feed_opens_the_dossier_of_that_alert() {
    let app = default_app(verified());
    inject(
        &app,
        vec![anomaly(
            801,
            "firefox",
            AnomalyKind::MemoryHog,
            Severity::Warning,
        )],
    );
    let mut harness = run(app);
    harness.get_by_label_contains("Explain this alert").click();
    harness.run();
    let state = harness.state();
    assert_eq!(state.tab, Tab::Ai);
    assert!(
        matches!(&state.ai.target, Some(AiSubject::Alert(a)) if a.pid == 801 && a.name == "firefox"),
        "the dossier is the one of the alert, got {:?}",
        state.ai.target
    );
}

#[test]
fn ignore_in_feed_adds_whitelist_rule() {
    // Signed program: bound to its path and its verified publisher, never to its name alone.
    let app = default_app(verified());
    inject(
        &app,
        vec![anomaly(
            801,
            "firefox",
            AnomalyKind::MemoryHog,
            Severity::Warning,
        )],
    );
    let mut harness = run(app);
    harness
        .get_by_role_and_label(Role::Button, "Ignore in future")
        .click();
    harness.run();
    let added = rules(harness.state());
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].exe_path, FIREFOX_EXE);
    assert_eq!(added[0].binding, IgnoreBinding::Publisher(PUBLISHER.into()));
    assert_eq!(added[0].kind, Some(AnomalyKind::MemoryHog));
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Ignore in future")
            .is_none(),
        "the alert is gone"
    );

    // Unsigned program: bound to its path and the hash of the file.
    let exe: PathBuf =
        std::env::temp_dir().join(format!("kernelpulse-simple-{}.bin", std::process::id()));
    std::fs::write(&exe, b"not really an executable").expect("write the fake executable");
    let mut snapshot = snapshot();
    for p in &mut snapshot.processes {
        if p.pid == 801 {
            p.exe = Some(exe.display().to_string());
        }
    }
    let mut app = App::new_for_test(
        settings(Some(UiMode::Simple), Lang::En, ThemePref::Dark),
        snapshot,
        common::temp_db_path(),
    );
    app.set_identity_provider(Box::new(Scripted {
        signature: Signature::Unsigned,
    }));
    inject(
        &app,
        vec![anomaly(
            801,
            "firefox",
            AnomalyKind::MemoryHog,
            Severity::Warning,
        )],
    );
    let mut harness = run(app);
    harness
        .get_by_role_and_label(Role::Button, "Ignore in future")
        .click();
    harness.run();
    let added = rules(harness.state());
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].exe_path, exe.display().to_string());
    let expected = kernelpulse_core::identity::sha256(&exe).expect("hash");
    assert_eq!(added[0].binding, IgnoreBinding::Sha256(expected));
    let _ = std::fs::remove_file(&exe);
}

#[test]
fn feed_groups_repeated_alerts() {
    let app = default_app(verified());
    inject(
        &app,
        vec![
            anomaly(801, "firefox", AnomalyKind::MemoryHog, Severity::Warning),
            anomaly(802, "firefox", AnomalyKind::MemoryHog, Severity::Warning),
            anomaly(803, "firefox", AnomalyKind::MemoryHog, Severity::Warning),
            anomaly(802, "firefox", AnomalyKind::Zombie, Severity::Warning),
            anomaly(803, "quietapp", AnomalyKind::Zombie, Severity::Info),
        ],
    );
    let mut harness = run(app);
    // One card per (program, kind): two cards for firefox, with the count of the first.
    assert_eq!(
        harness
            .query_all_by_role_and_label(Role::Button, "Ignore in future")
            .count(),
        2
    );
    harness.get_by_label_contains("3 episodes");
    // The information alert is hidden behind a chip that says how many there are.
    assert!(harness.query_by_label_contains("quietapp").is_none());
    harness
        .get_by_label_contains("Show info alerts (1)")
        .click();
    harness.run();
    // The name, and the explain button that names its alert.
    let _ = harness.get_all_by_label_contains("quietapp");
}

#[test]
fn feed_without_alert_says_so() {
    let harness = run(default_app(verified()));
    harness.get_by_label_contains("Nothing needs your attention");
}

// ---------------------------------------------------------------------------------------------
// Simple / Advanced toggle
// ---------------------------------------------------------------------------------------------

#[test]
fn toggle_persists_mode() {
    let mut harness = run(default_app(verified()));
    assert_eq!(harness.state().ui_mode(), UiMode::Simple);

    harness.get_by_label("Advanced").click();
    harness.run();
    let state = harness.state();
    assert_eq!(state.ui_mode(), UiMode::Advanced);
    assert_eq!(
        state.settings.read().expect("settings").ui_mode,
        Some(UiMode::Advanced)
    );
    assert_eq!(state.settings_draft.ui_mode, Some(UiMode::Advanced));
    // The advanced view: the table of processes, and no simple-mode footer.
    harness.get_by_label("Problems");
    assert!(
        harness
            .query_by_label_contains("not a replacement for an antivirus")
            .is_none()
    );

    harness.get_by_label("Simple").click();
    harness.run();
    assert_eq!(
        harness.state().settings.read().expect("settings").ui_mode,
        Some(UiMode::Simple)
    );
    harness.get_by_label_contains("not a replacement for an antivirus");
}

#[test]
fn simple_is_default_on_first_launch() {
    let app = simple_app(settings(None, Lang::En, ThemePref::Dark), verified());
    let harness = run(app);
    assert_eq!(harness.state().ui_mode(), UiMode::Simple);
    harness.get_by_label_contains("not a replacement for an antivirus");
}

// ---------------------------------------------------------------------------------------------
// "Not an antivirus" positioning (H15, R8)
// ---------------------------------------------------------------------------------------------

const NOTICE_TITLE_EN: &str = "KernelPulse is not an antivirus";
const NOTICE_BODY_EN: &str = "it does not detect, block or remove malware";

#[test]
fn first_launch_shows_not_antivirus_notice_once() {
    let mut first = settings(None, Lang::En, ThemePref::Dark);
    first.not_antivirus_notice_seen = false;
    let mut harness = run(simple_app(first, verified()));
    harness.get_by_label_contains(NOTICE_BODY_EN);
    harness.get_by_label(NOTICE_TITLE_EN);

    harness
        .get_by_role_and_label(Role::Button, "Got it")
        .click();
    harness.run();
    assert!(harness.query_by_label_contains(NOTICE_BODY_EN).is_none());
    let remembered = harness.state().settings.read().expect("settings").clone();
    assert!(remembered.not_antivirus_notice_seen);

    // A new start with the same settings: no dialog.
    let harness = run(simple_app(remembered, verified()));
    assert!(harness.query_by_label_contains(NOTICE_BODY_EN).is_none());
}

#[test]
fn notice_reopenable_from_about() {
    for mode in [UiMode::Simple, UiMode::Advanced] {
        let app = simple_app(settings(Some(mode), Lang::En, ThemePref::Dark), verified());
        let mut harness = run(app);
        assert!(harness.query_by_label_contains(NOTICE_BODY_EN).is_none());
        harness.get_by_role_and_label(Role::Button, "About").click();
        harness.run();
        harness.get_by_label_contains(NOTICE_BODY_EN);
    }
}

#[test]
fn simple_footer_shows_disclaimer() {
    for (lang, expected) in [
        (Lang::En, "not a replacement for an antivirus"),
        (Lang::Fr, "ne remplace pas un antivirus"),
    ] {
        let app = simple_app(
            settings(Some(UiMode::Simple), lang, ThemePref::Dark),
            verified(),
        );
        let harness = run(app);
        harness.get_by_label_contains(expected);
    }
}

#[test]
fn verified_badge_tooltip_disclaims_safety() {
    for (lang, expected) in [
        (Lang::En, "does not guarantee the program is safe"),
        (Lang::Fr, "ne garantit pas"),
    ] {
        let app = simple_app(
            settings(Some(UiMode::Simple), lang, ThemePref::Dark),
            verified(),
        );
        let mut harness = run(app);
        let center = harness
            .get_by_label_contains(i18n::lookup(lang, "simple.badge.verified").expect("badge"))
            .rect()
            .center();
        harness.hover_at(center);
        harness.run();
        harness.run();
        harness.get_by_label_contains(expected);
    }
}

#[test]
fn new_unsigned_app_alert_suggests_antivirus_scan() {
    for (lang, hint) in [
        (Lang::En, "Scan it with your antivirus"),
        (Lang::Fr, "Analysez-le avec votre antivirus"),
    ] {
        let app = simple_app(
            settings(Some(UiMode::Simple), lang, ThemePref::Dark),
            Signature::Unsigned,
        );
        inject(
            &app,
            vec![anomaly(
                801,
                "firefox",
                AnomalyKind::NewApplication,
                Severity::Warning,
            )],
        );
        let harness = run(app);
        let node = harness.get_by_label_contains(hint);
        let text = text_of(&node).to_lowercase();
        for forbidden in ["safe", "malicious", "sûr", "malveillant"] {
            assert!(!text.contains(forbidden), "{forbidden:?} in {text:?}");
        }
    }
}

#[test]
fn impersonation_alert_suggests_antivirus_scan() {
    let app = default_app(verified());
    inject(
        &app,
        vec![anomaly(
            801,
            "svchost",
            AnomalyKind::Impersonation,
            Severity::Critical,
        )],
    );
    let harness = run(app);
    harness.get_by_label_contains("Scan it with your antivirus");
}

// ---------------------------------------------------------------------------------------------
// Reference screenshots
// ---------------------------------------------------------------------------------------------

/// Rendering is serialised: see `ui_snapshots.rs`.
static RENDER_LOCK: Mutex<()> = Mutex::new(());

fn snapshot_check(name: &str, theme: ThemePref) {
    let _render = RENDER_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut app = simple_app(settings(Some(UiMode::Simple), Lang::En, theme), verified());
    app.ai.force_key_present(false);
    inject(
        &app,
        vec![
            anomaly(961, "rustc", AnomalyKind::SustainedCpu, Severity::Critical),
            anomaly(
                801,
                "firefox",
                AnomalyKind::NewApplication,
                Severity::Warning,
            ),
        ],
    );
    let mut harness = common::harness(app);
    harness.run();
    let options = SnapshotOptions::new().output_path(common::snapshot_dir());
    harness.snapshot_options(name, &options);
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn simple_light() {
    snapshot_check("simple_light", ThemePref::Light);
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn simple_dark() {
    snapshot_check("simple_dark", ThemePref::Dark);
}

// ---------------------------------------------------------------------------------------------
// Code-review fixes
// ---------------------------------------------------------------------------------------------

#[test]
fn timeline_is_not_loaded_before_the_first_real_sample() {
    use kernelpulse::ui::period::{Env, Period};
    let mut app = default_app(verified());
    let ctx = eframe::egui::Context::default();
    // The shared snapshot is still the default seed: no clock, no memory size.
    let env = Env::new(&app, Period::Hour, 0.0, 0);
    app.simple
        .refresh_timeline(&ctx, &mut app.period, &env, &[]);
    assert_eq!(
        app.simple.timeline_range(),
        None,
        "nothing must be loaded (nor remembered as loaded) for the 1970 seed"
    );
    // The first real sample arrives: the timeline loads for the real period, at once.
    let now = 1_700_000_000.0;
    let env = Env::new(&app, Period::Hour, now, 8 * 1024 * 1024 * 1024);
    app.simple
        .refresh_timeline(&ctx, &mut app.period, &env, &[]);
    assert_eq!(app.simple.timeline_range(), Some((now - 3600.0, now)));
}

/// Fixture snapshot where `firefox` also runs from a second, different file (a look-alike).
fn snapshot_with_lookalike() -> Snapshot {
    let mut snapshot = snapshot();
    let firefox = snapshot
        .processes
        .iter()
        .find(|p| p.pid == 801)
        .expect("firefox")
        .clone();
    snapshot.processes.push(ProcInfo {
        pid: 900,
        start_time: 1_699_990_900,
        exe: Some("/tmp/firefox".to_string()),
        ..firefox
    });
    snapshot
}

#[test]
fn group_with_different_executables_has_no_single_identity() {
    let mixed = snapshot_with_lookalike();
    let rows = build_rows(&mixed.processes, &mixed.system, OWN_PID);
    let firefox = rows.iter().find(|r| r.name == "firefox").expect("firefox");
    assert_eq!(firefox.instances, 4);
    assert_eq!(
        firefox.exe, None,
        "the identity of the oldest instance must not speak for the look-alike"
    );

    // Same file everywhere: unchanged.
    let snapshot = snapshot();
    let rows = build_rows(&snapshot.processes, &snapshot.system, OWN_PID);
    let firefox = rows.iter().find(|r| r.name == "firefox").expect("firefox");
    assert_eq!(firefox.exe.as_deref(), Some(FIREFOX_EXE));
}

#[test]
fn mixed_group_is_not_shown_as_verified() {
    let mut app = App::new_for_test(
        settings(Some(UiMode::Simple), Lang::En, ThemePref::Dark),
        snapshot_with_lookalike(),
        common::temp_db_path(),
    );
    app.set_identity_provider(Box::new(Scripted {
        signature: verified(),
    }));
    app.simple.selected = Some("firefox".to_string());
    let harness = run(app);
    assert_eq!(
        harness.query_all_by_label("Verified").count(),
        0,
        "no Verified badge for a group of different files"
    );
    assert_eq!(harness.query_all_by_label_contains(PUBLISHER).count(), 0);
    harness.get_by_label_contains("different files");
}

/// A provider that records the thread it is called on and holds the answer back until released.
struct Gated {
    ui_thread: std::thread::ThreadId,
    called_on: Arc<Mutex<Vec<std::thread::ThreadId>>>,
    released: Arc<std::sync::atomic::AtomicBool>,
}

impl IdentityProvider for Gated {
    fn identify(&self, exe: &Path, lang: Lang) -> AppIdentity {
        let me = std::thread::current().id();
        self.called_on.lock().expect("calls").push(me);
        // On the UI thread never wait: the test then fails fast instead of hanging.
        if me != self.ui_thread {
            let start = std::time::Instant::now();
            while !self.released.load(std::sync::atomic::Ordering::SeqCst)
                && start.elapsed() < std::time::Duration::from_secs(10)
            {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        Scripted {
            signature: verified(),
        }
        .identify(exe, lang)
    }
}

/// Runs frames until `done` holds, or fails after a while.
fn run_until(
    harness: &mut Harness<'static, App>,
    what: &str,
    done: impl Fn(&Harness<'_, App>) -> bool,
) {
    for _ in 0..500 {
        harness.run();
        if done(harness) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("timed out waiting for: {what}");
}

fn gated_app(
    anomalies: Vec<Anomaly>,
) -> (
    App,
    Arc<Mutex<Vec<std::thread::ThreadId>>>,
    Arc<std::sync::atomic::AtomicBool>,
) {
    let called_on = Arc::new(Mutex::new(Vec::new()));
    let released = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut app = App::new_for_test(
        settings(Some(UiMode::Simple), Lang::En, ThemePref::Dark),
        snapshot(),
        common::temp_db_path(),
    );
    app.set_identity_provider(Box::new(Gated {
        ui_thread: std::thread::current().id(),
        called_on: called_on.clone(),
        released: released.clone(),
    }));
    app.simple.identity_lookup_inline = false;
    inject(&app, anomalies);
    (app, called_on, released)
}

#[test]
fn identities_are_resolved_off_the_ui_thread() {
    let (app, called_on, released) = gated_app(vec![]);
    let mut harness = common::harness(app);
    harness.run();
    let ui = std::thread::current().id();
    assert!(
        called_on.lock().expect("calls").iter().all(|t| *t != ui),
        "the signature / package check ran on the UI thread"
    );
    assert_eq!(
        harness.query_all_by_label_contains(PUBLISHER).count(),
        0,
        "the plain identity is shown until the lookup lands"
    );
    harness.get_by_label("6 processes");

    released.store(true, std::sync::atomic::Ordering::SeqCst);
    run_until(&mut harness, "the publisher to appear", |h| {
        h.query_all_by_label_contains(PUBLISHER).count() > 0
    });
}

#[test]
fn ignore_waits_for_the_resolved_identity() {
    let anomalies = vec![anomaly(
        801,
        "firefox",
        AnomalyKind::MemoryHog,
        Severity::Warning,
    )];
    let (app, _called_on, released) = gated_app(anomalies);
    let mut harness = common::harness(app);
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Ignore in future")
        .click();
    harness.run();
    assert!(
        rules(harness.state()).is_empty(),
        "no rule may be bound to an identity that is not known yet"
    );

    released.store(true, std::sync::atomic::Ordering::SeqCst);
    run_until(&mut harness, "the ignore rule", |h| {
        !rules(h.state()).is_empty()
    });
    let added = rules(harness.state());
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].binding, IgnoreBinding::Publisher(PUBLISHER.into()));
}
