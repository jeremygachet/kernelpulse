//! Process actions from the interface (T22b): confirmation, protected processes, shortcuts, and
//! the Problems tab. The actions go through a simulated executor: no real process is touched.

mod common;

use std::sync::{Arc, Mutex};

use eframe::egui::{Key, accesskit::Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use kernelpulse::i18n;
use kernelpulse::ui::confirm::{ActionRequest, ActionRunner};
use kernelpulse::ui::{App, PendingAction, Tab, icons};
use kernelpulse_core::actions::{
    Action, ActionError, Plan, ProcTarget, ProtectedList, Scope, TreeReport, plan,
};
use kernelpulse_core::analyzer::{Anomaly, AnomalyKind};
use kernelpulse_core::config::Os;
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::ProcInfo;

/// A PID that is none of the fixture's: the interface itself.
const OWN_PID: u32 = 4_000_000_000;

/// The start time the fixture gives to process `pid`.
fn start_time(pid: u32) -> u64 {
    1_699_990_000 + u64::from(pid)
}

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
    os: Os,
    calls: Calls,
    failure: Arc<Mutex<Option<ActionError>>>,
}

impl MockRunner {
    fn new(list: ProtectedList) -> (Self, Calls) {
        let calls = Calls::default();
        (
            Self {
                list,
                os: Os::Linux,
                calls: calls.clone(),
                failure: Arc::default(),
            },
            calls,
        )
    }
}

impl ActionRunner for MockRunner {
    fn os(&self) -> Os {
        self.os
    }

    fn plan(&self, scope: Scope, target: &ProcTarget, procs: &[ProcInfo]) -> Plan {
        plan(scope, target, procs, &self.list, OWN_PID)
    }

    fn run(&self, request: &ActionRequest, _procs: &[ProcInfo]) -> Result<TreeReport, ActionError> {
        self.calls.0.lock().expect("calls").push(request.clone());
        match self.failure.lock().expect("failure").take() {
            Some(error) => Err(error),
            None => Ok(TreeReport {
                sent: vec![request.target.pid],
                failed: vec![],
            }),
        }
    }
}

fn app_with(runner: MockRunner, lang: Lang) -> App {
    let mut settings = common::test_settings(None);
    settings.language = Some(lang);
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path());
    app.set_action_runner(Box::new(runner));
    app
}

fn pending(pid: u32, name: &str, action: Action, scope: Scope) -> PendingAction {
    PendingAction::new(pid, name, start_time(pid), action, scope)
}

fn harness_with_pending(
    list: ProtectedList,
    pending: PendingAction,
) -> (Harness<'static, App>, Calls) {
    let (runner, calls) = MockRunner::new(list);
    let mut app = app_with(runner, Lang::En);
    app.pending = Some(pending);
    let mut harness = common::harness(app);
    harness.run();
    (harness, calls)
}

fn confirm_button<'a>(
    harness: &'a Harness<'static, App>,
    label: &'a str,
) -> egui_kittest::Node<'a> {
    harness.get_by_role_and_label(Role::Button, label)
}

const TYPE_NAME_LABEL: &str = "Type the exact process name to confirm:";

fn type_name(harness: &mut Harness<'static, App>, text: &str) {
    harness
        .get_by_role_and_label(Role::TextInput, TYPE_NAME_LABEL)
        .focus();
    harness.run();
    harness
        .get_by_role_and_label(Role::TextInput, TYPE_NAME_LABEL)
        .type_text(text);
    harness.run();
}

#[test]
fn delete_key_opens_confirmation() {
    let (runner, calls) = MockRunner::new(ProtectedList::empty());
    let mut app = app_with(runner, Lang::En);
    app.selected = Some(801);
    let mut harness = common::harness(app);
    harness.run();
    assert!(harness.state().pending.is_none());

    harness.key_press(Key::Delete);
    harness.run();

    let state = harness.state();
    let pending = state.pending.as_ref().expect("a pending action");
    assert_eq!((pending.pid, pending.action), (801, Action::Terminate));
    assert_eq!(pending.scope, Scope::Single);
    assert_eq!(pending.start_time, start_time(801));
    harness.get_by_label("Terminate firefox?");
    assert!(calls.all().is_empty(), "opening the window sends nothing");
}

#[test]
fn delete_and_f9_are_ignored_while_a_text_field_has_focus() {
    for key in [Key::Delete, Key::F9] {
        let (runner, _) = MockRunner::new(ProtectedList::empty());
        let mut app = app_with(runner, Lang::En);
        app.selected = Some(801);
        let mut harness = common::harness(app);
        harness.run();
        // F3 moves the focus to the filter box.
        harness.key_press(Key::F3);
        harness.run();
        harness.run();
        assert!(
            harness.ctx.egui_wants_keyboard_input(),
            "the filter box must have the focus"
        );
        harness.key_press(key);
        harness.run();
        assert!(
            harness.state().pending.is_none(),
            "{key:?} typed in a text field must not open a confirmation"
        );
    }
}

#[test]
fn f9_opens_the_kill_confirmation() {
    let (runner, _) = MockRunner::new(ProtectedList::empty());
    let mut app = app_with(runner, Lang::En);
    app.selected = Some(801);
    let mut harness = common::harness(app);
    harness.run();
    harness.key_press(Key::F9);
    harness.run();
    harness.get_by_label("Kill firefox?");
}

#[test]
fn terminate_button_in_the_table_bar_acts_on_the_selection() {
    let (runner, _) = MockRunner::new(ProtectedList::empty());
    let mut app = app_with(runner, Lang::En);
    let mut harness = {
        app.selected = Some(801);
        common::harness(app)
    };
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, &format!("{} Terminate", icons::STOP))
        .click();
    harness.run();
    harness.get_by_label("Terminate firefox?");
}

#[test]
fn terminate_button_in_the_table_bar_needs_a_selection() {
    let (runner, _) = MockRunner::new(ProtectedList::empty());
    let mut harness = common::harness(app_with(runner, Lang::En));
    harness.run();
    let label = format!("{} Terminate", icons::STOP);
    let button = harness.get_by_role_and_label(Role::Button, &label);
    assert!(button.accesskit_node().is_disabled());
}

/// Right-clicks the row whose name cell reads `name`, at the far right of the row: the labels of
/// the cells take the clicks that land on them.
fn right_click_row(harness: &mut Harness<'static, App>, name: &str) {
    let y = harness.get_by_label(name).rect().center().y;
    let pos = eframe::egui::pos2(common::WINDOW_SIZE.x - 40.0, y);
    harness.hover_at(pos);
    harness.run();
    for pressed in [true, false] {
        harness.event(eframe::egui::Event::PointerButton {
            pos,
            button: eframe::egui::PointerButton::Secondary,
            pressed,
            modifiers: eframe::egui::Modifiers::default(),
        });
    }
    harness.run();
}

/// The group entries of KernelPulse's own program are unavailable, as in the simple mode: they
/// would open a confirmation that reaches nothing.
#[test]
fn group_entries_of_kernelpulse_itself_are_unavailable() {
    let (runner, _) = MockRunner::new(ProtectedList::empty());
    let mut app = app_with(runner, Lang::En);
    {
        let mut shared = app.collector.shared.lock().expect("shared state");
        let own = ProcInfo {
            pid: std::process::id(),
            name: "kernelpulse".into(),
            cpu: 900.0,
            ..shared.snapshot.processes[0].clone()
        };
        shared.snapshot.processes.push(own);
    }
    app.sort = kernelpulse::ui::SortKey::Cpu;
    let mut harness = common::harness(app);
    harness.run();
    right_click_row(&mut harness, "kernelpulse");
    for label in [
        "Terminate all instances of kernelpulse",
        "Kill all instances of kernelpulse",
    ] {
        let entry = harness.get_by_label(label);
        assert!(entry.accesskit_node().is_disabled(), "{label}");
    }
    for label in [
        "Terminate all instances of kernelpulse",
        "Kill all instances of kernelpulse",
    ] {
        let described = harness
            .get_by_label(label)
            .accesskit_node()
            .description()
            .unwrap_or_default();
        assert!(
            described.contains("KernelPulse itself"),
            "{label}: {described:?}"
        );
    }
    // The other entries of the menu are still there.
    harness.get_by_label("Terminate (SIGTERM)");
}

#[test]
fn context_menu_offers_tree_and_group_actions() {
    for (label, action, scope) in [
        (
            "Terminate process and its children",
            Action::Terminate,
            Scope::Tree,
        ),
        ("Kill process and its children", Action::Kill, Scope::Tree),
        (
            "Terminate all instances of firefox",
            Action::Terminate,
            Scope::Group,
        ),
        ("Kill all instances of firefox", Action::Kill, Scope::Group),
        ("Terminate (SIGTERM)", Action::Terminate, Scope::Single),
    ] {
        let (runner, _) = MockRunner::new(ProtectedList::empty());
        let mut harness = common::harness(app_with(runner, Lang::En));
        harness.run();
        right_click_row(&mut harness, "firefox");
        harness.get_by_label(label).click();
        harness.run();
        let state = harness.state();
        let pending = state.pending.as_ref().unwrap_or_else(|| panic!("{label}"));
        assert_eq!(
            (pending.pid, pending.action, pending.scope),
            (801, action, scope),
            "{label}"
        );
        assert_eq!(pending.start_time, start_time(801));
    }
}

#[test]
fn cancel_sends_nothing() {
    let (mut harness, calls) = harness_with_pending(
        ProtectedList::empty(),
        pending(801, "firefox", Action::Terminate, Scope::Single),
    );
    harness.get_by_label("Terminate firefox?");
    confirm_button(&harness, "Cancel").click();
    harness.run();
    assert!(harness.state().pending.is_none());
    assert!(harness.query_by_label("Terminate firefox?").is_none());
    assert!(calls.all().is_empty());
}

#[test]
fn enter_on_the_focused_cancel_button_sends_nothing() {
    let (mut harness, calls) = harness_with_pending(
        ProtectedList::empty(),
        pending(801, "firefox", Action::Kill, Scope::Single),
    );
    confirm_button(&harness, "Cancel").focus();
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    harness.run();
    assert!(
        calls.all().is_empty(),
        "Cancel must never confirm: {:?}",
        calls.all()
    );
    assert!(
        harness.state().pending.is_none(),
        "Cancel closes the window"
    );
}

#[test]
fn enter_without_focus_still_confirms() {
    let (mut harness, calls) = harness_with_pending(
        ProtectedList::empty(),
        pending(801, "firefox", Action::Terminate, Scope::Single),
    );
    // The window opens on Cancel: the user clicked elsewhere, so nothing has the focus.
    let focused = harness
        .ctx
        .memory(|m| m.focused())
        .expect("Cancel is focused");
    harness.ctx.memory_mut(|m| m.surrender_focus(focused));
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(calls.all().len(), 1);
}

#[test]
fn escape_cancels_and_sends_nothing() {
    let (mut harness, calls) = harness_with_pending(
        ProtectedList::empty(),
        pending(801, "firefox", Action::Kill, Scope::Single),
    );
    harness.key_press(Key::Escape);
    harness.run();
    assert!(harness.state().pending.is_none());
    assert!(calls.all().is_empty());
}

#[test]
fn confirm_sends_once() {
    let (mut harness, calls) = harness_with_pending(
        ProtectedList::empty(),
        pending(801, "firefox", Action::Terminate, Scope::Single),
    );
    confirm_button(&harness, "Terminate").click();
    harness.run();
    harness.run();
    harness.run();

    let calls = calls.all();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].action, Action::Terminate);
    assert_eq!(calls[0].scope, Scope::Single);
    assert_eq!(calls[0].target.pid, 801);
    assert_eq!(calls[0].target.start_time, start_time(801));
    assert_eq!(calls[0].target.name, "firefox");
    assert_eq!(calls[0].typed_name, None);
    assert!(harness.state().pending.is_none(), "the window closes");
    let (message, is_error, _) = harness.state().status.clone().expect("a status message");
    assert!(!is_error, "{message}");
}

#[test]
fn ui_protected_confirm_disabled_until_exact_name_typed() {
    let (mut harness, calls) = harness_with_pending(
        ProtectedList::empty().with_name("firefox"),
        pending(801, "firefox", Action::Terminate, Scope::Single),
    );
    harness
        .get_by_label_contains("system process: stopping it can freeze or shut down the machine");
    assert!(
        confirm_button(&harness, "Terminate")
            .accesskit_node()
            .is_disabled(),
        "disabled before anything is typed"
    );

    type_name(&mut harness, "firefox");
    assert!(
        !confirm_button(&harness, "Terminate")
            .accesskit_node()
            .is_disabled(),
        "enabled once the exact name is typed"
    );
    assert!(calls.all().is_empty(), "typing sends nothing");

    confirm_button(&harness, "Terminate").click();
    harness.run();
    let calls = calls.all();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].typed_name.as_deref(), Some("firefox"));
}

#[test]
fn ui_typed_name_mismatch_sends_nothing() {
    for typed in ["Firefox", "firefo", "firefox ", "FIREFOX"] {
        let (mut harness, calls) = harness_with_pending(
            ProtectedList::empty().with_name("firefox"),
            pending(801, "firefox", Action::Kill, Scope::Single),
        );
        type_name(&mut harness, typed);
        assert!(
            confirm_button(&harness, "Kill")
                .accesskit_node()
                .is_disabled(),
            "{typed:?} must not enable the button"
        );
        confirm_button(&harness, "Kill").click();
        harness.key_press(Key::Enter);
        harness.run();
        assert!(calls.all().is_empty(), "{typed:?} sent something");
        assert!(harness.state().pending.is_some(), "the window stays open");
    }
}

#[test]
fn unprotected_process_has_no_name_field() {
    let (harness, _) = harness_with_pending(
        ProtectedList::empty(),
        pending(801, "firefox", Action::Terminate, Scope::Single),
    );
    assert!(
        harness
            .query_by_role_and_label(Role::TextInput, TYPE_NAME_LABEL)
            .is_none()
    );
    assert!(
        !confirm_button(&harness, "Terminate")
            .accesskit_node()
            .is_disabled()
    );
}

#[test]
fn confirmation_shows_process_count_for_tree() {
    // firefox (801) has three children in the fixture.
    let (harness, _) = harness_with_pending(
        ProtectedList::empty(),
        pending(801, "firefox", Action::Terminate, Scope::Tree),
    );
    harness.get_by_label("Terminate firefox and its children?");
    harness.get_by_label("Processes affected: 4");

    let (harness, _) = harness_with_pending(
        ProtectedList::empty(),
        pending(822, "Web Content", Action::Kill, Scope::Group),
    );
    harness.get_by_label("Kill all instances of Web Content?");
    harness.get_by_label("Processes affected: 2");

    let (harness, _) = harness_with_pending(
        ProtectedList::empty(),
        pending(801, "firefox", Action::Terminate, Scope::Single),
    );
    harness.get_by_label("Processes affected: 1");
}

#[test]
fn protected_member_of_a_tree_asks_for_the_name_of_the_root() {
    // Only a child (840, "RDD Process") is protected: the name to type is the one of the root.
    let tree = || {
        harness_with_pending(
            ProtectedList::empty().with_pid(840),
            pending(801, "firefox", Action::Terminate, Scope::Tree),
        )
    };
    let (mut harness, calls) = tree();
    assert!(
        confirm_button(&harness, "Terminate")
            .accesskit_node()
            .is_disabled()
    );
    type_name(&mut harness, "RDD Process");
    assert!(
        confirm_button(&harness, "Terminate")
            .accesskit_node()
            .is_disabled(),
        "the name of the protected child is not the one to type"
    );
    assert!(calls.all().is_empty());

    let (mut harness, calls) = tree();
    type_name(&mut harness, "firefox");
    confirm_button(&harness, "Terminate").click();
    harness.run();
    let calls = calls.all();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].scope, Scope::Tree);
    assert_eq!(calls[0].typed_name.as_deref(), Some("firefox"));
}

#[test]
fn windows_says_terminate_and_kill_are_both_immediate() {
    let (mut runner, _) = MockRunner::new(ProtectedList::empty());
    runner.os = Os::Windows;
    let mut app = app_with(runner, Lang::En);
    app.pending = Some(pending(801, "firefox", Action::Terminate, Scope::Single));
    let mut harness = common::harness(app);
    harness.run();
    harness.get_by_label_contains("both stop the process immediately");

    let (harness, _) = harness_with_pending(
        ProtectedList::empty(),
        pending(801, "firefox", Action::Terminate, Scope::Single),
    );
    assert!(
        harness
            .query_by_label_contains("both stop the process immediately")
            .is_none(),
        "the note is for Windows only"
    );
}

/// The window is as big as what it says: the whole title, and no empty space under the buttons.
#[test]
fn confirmation_window_takes_the_size_of_its_content() {
    let (mut runner, _) = MockRunner::new(ProtectedList::empty());
    runner.os = Os::Windows;
    let mut app = app_with(runner, Lang::Fr);
    app.pending = Some(pending(801, "firefox", Action::Kill, Scope::GroupTree));
    let mut harness = common::harness(app);
    harness.run();

    let window = harness.get_by_role(Role::Window);
    let title = window.accesskit_node().label().expect("the window title");
    let window = window.rect();
    let font = eframe::egui::TextStyle::Heading.resolve(&harness.ctx.global_style());
    let title_width = harness.ctx.fonts_mut(|f| {
        f.layout_no_wrap(title.clone(), font, eframe::egui::Color32::WHITE)
            .size()
            .x
    });
    assert!(
        window.width() >= title_width,
        "{title:?} is {title_width} wide, the window {}",
        window.width()
    );
    let cancel = harness
        .get_by_role_and_label(Role::Button, "Annuler")
        .rect();
    assert!(
        window.max.y - cancel.max.y < 24.0,
        "empty space under the buttons: window {window:?}, button {cancel:?}"
    );
}

#[test]
fn failure_is_reported_in_plain_words() {
    let (runner, _) = MockRunner::new(ProtectedList::empty());
    *runner.failure.lock().expect("failure") = Some(ActionError::PermissionDenied);
    let mut app = app_with(runner, Lang::En);
    app.pending = Some(pending(801, "firefox", Action::Terminate, Scope::Single));
    let mut harness = common::harness(app);
    harness.run();
    confirm_button(&harness, "Terminate").click();
    harness.run();
    let (message, is_error, _) = harness.state().status.clone().expect("a status message");
    assert!(is_error);
    assert!(
        message.contains("Permission denied: the process belongs to another user"),
        "{message}"
    );
}

#[test]
fn problems_tab_has_terminate_button() {
    let (runner, calls) = MockRunner::new(ProtectedList::empty());
    let mut app = app_with(runner, Lang::En);
    {
        let mut shared = app.collector.shared.lock().expect("shared state");
        shared.analyzer.active.push(Anomaly {
            pid: 801,
            name: "firefox".into(),
            kind: AnomalyKind::MemoryHog,
            severity: AnomalyKind::MemoryHog.default_severity(),
            message: "injected anomaly".into(),
            since: common::FIXTURE_TS - 60.0,
        });
        shared.analyzer.active.push(Anomaly {
            pid: 999_999,
            name: "ghost".into(),
            kind: AnomalyKind::MemoryHog,
            severity: AnomalyKind::MemoryHog.default_severity(),
            message: "injected anomaly".into(),
            since: common::FIXTURE_TS - 60.0,
        });
    }
    app.tab = Tab::Problems;
    let mut harness = common::harness(app);
    harness.run();

    let buttons: Vec<_> = harness
        .query_all_by_role_and_label(Role::Button, "Terminate")
        .collect();
    assert_eq!(buttons.len(), 2, "one per anomaly");
    // The process that is no longer there cannot be targeted.
    assert_eq!(
        buttons
            .iter()
            .filter(|b| b.accesskit_node().is_disabled())
            .count(),
        1
    );
    buttons
        .into_iter()
        .find(|b| !b.accesskit_node().is_disabled())
        .expect("an enabled button")
        .click();
    harness.run();
    let state = harness.state();
    let pending = state.pending.as_ref().expect("the confirmation opens");
    assert_eq!((pending.pid, pending.action), (801, Action::Terminate));
    assert_eq!(pending.start_time, start_time(801));
    harness.get_by_label("Terminate firefox?");
    assert!(calls.all().is_empty());
}

#[test]
fn labels_translated_fr_en() {
    for (lang, title, count, ok, cancel) in [
        (
            Lang::En,
            "Terminate firefox and its children?",
            "Processes affected: 4",
            "Terminate",
            "Cancel",
        ),
        (
            Lang::Fr,
            "Terminer firefox et ses enfants ?",
            "Processus concernés : 4",
            "Terminer",
            "Annuler",
        ),
    ] {
        let (runner, _) = MockRunner::new(ProtectedList::empty().with_name("firefox"));
        let mut app = app_with(runner, lang);
        app.pending = Some(pending(801, "firefox", Action::Terminate, Scope::Tree));
        let mut harness = common::harness(app);
        harness.run();
        harness.get_by_label(title);
        harness.get_by_label(count);
        confirm_button(&harness, ok);
        confirm_button(&harness, cancel);
        harness.get_by_role_and_label(
            Role::TextInput,
            i18n::lookup(lang, "common.confirm.type_name").expect("catalog text"),
        );
    }
    // The catalog texts exist in both languages, and none is empty.
    for key in [
        "common.verb.terminate",
        "common.verb.kill",
        "common.verb.suspend",
        "common.verb.resume",
        "common.verb.hangup",
        "common.verb.interrupt",
        "common.confirm.title_single",
        "common.confirm.title_tree",
        "common.confirm.title_group",
        "common.confirm.affected",
        "common.confirm.type_name",
        "common.confirm.windows_note",
        "common.confirm.cancel",
        "common.menu.terminate_tree",
        "common.menu.kill_tree",
        "common.menu.terminate_group",
        "common.menu.kill_group",
        "common.protection.reason.system",
        "common.protection.reason.own",
        "common.protection.reason.ancestor",
        "common.error.needs_name",
        "common.error.process_gone",
        "common.error.pid_reused",
        "common.error.permission_denied",
        "common.error.unsupported",
        "common.error.failed",
        "common.result.sent_one",
        "common.result.sent_many",
        "common.result.partial",
    ] {
        for lang in [Lang::En, Lang::Fr] {
            let text =
                i18n::lookup(lang, key).unwrap_or_else(|| panic!("{key} missing in {lang:?}"));
            assert!(!text.trim().is_empty(), "{key} empty in {lang:?}");
        }
    }
}
