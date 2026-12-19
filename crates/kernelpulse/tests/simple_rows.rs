//! Simple mode rows (lot 1c, S1): one row per program with its subprocesses counted across
//! names, and a "Kill" button on every row that asks for a confirmation before stopping the
//! program and everything it started.
//!
//! The actions go through a simulated executor: no real process is touched (the only real
//! process of this file is a child `sleep`, used to check the identity guard, with a harmless
//! signal).

mod common;

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::{Harness, SnapshotOptions};
use kernelpulse::ui::App;
use kernelpulse::ui::confirm::{ActionRequest, ActionRunner};
use kernelpulse::ui::simple::IdentityProvider;
use kernelpulse::ui::simple::app_list::{AppRow, ROW_HEIGHT, build_rows, kill_button_text};
use kernelpulse::ui::theme;
use kernelpulse::ui::tour::model::TOUR_VERSION;
use kernelpulse_core::actions::{
    Action, ActionError, Plan, ProcTarget, ProtectedList, Scope, TreeReport, plan,
    send_group_checked, send_group_tree_checked,
};
use kernelpulse_core::config::{Offer, Os, Settings, ThemePref, TutorialState, UiMode};
use kernelpulse_core::identity::{AppIdentity, LocalizedText, Signature};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{ProcInfo, ProcState, Snapshot};

/// A PID that is none of the fixture's: the interface itself.
const OWN_PID: u32 = 4_000_000_000;
const FIREFOX_EXE: &str = "/usr/bin/firefox";
const BASE_START: u64 = 1_699_990_000;

/// Identities are scripted: nothing reads the machine's files, signatures or package manager.
struct Scripted;

impl IdentityProvider for Scripted {
    fn identify(&self, exe: &Path, _lang: Lang) -> AppIdentity {
        let is_firefox = exe == Path::new(FIREFOX_EXE);
        let name = exe
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        AppIdentity {
            display_name: if is_firefox { "Firefox".into() } else { name },
            publisher: None,
            signature: Signature::Unknown,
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

fn proc(pid: u32, ppid: u32, name: &str) -> ProcInfo {
    ProcInfo {
        pid,
        ppid: Some(ppid),
        name: name.to_string(),
        exe: Some(format!("/usr/bin/{name}")),
        cmd: vec![format!("/usr/bin/{name}")],
        user: Some("alice".to_string()),
        state: ProcState::Sleeping,
        cpu: 0.1,
        mem: 10 * 1024 * 1024,
        vmem: 30 * 1024 * 1024,
        threads: Some(1),
        read_bps: 0.0,
        write_bps: 0.0,
        start_time: BASE_START + u64::from(pid),
        run_time: 1_000,
        nice: Some(0),
    }
}

/// Synthetic processes:
/// - `firefox` x3 (801-803), four descendants of other names (822, 823, 840, and 850 under 822);
/// - `bash` (900) with three `sleep` (901-903) and two grandchildren `sleep` (904, 905);
/// - `zsh` x2 (910, 911 under 910) with one `cat` (912) under 911.
fn processes() -> Vec<ProcInfo> {
    vec![
        proc(801, 1, "firefox"),
        proc(802, 1, "firefox"),
        proc(803, 1, "firefox"),
        proc(822, 801, "Web Content"),
        proc(823, 801, "Web Content"),
        proc(840, 802, "RDD Process"),
        proc(850, 822, "crashhelper"),
        proc(900, 1, "bash"),
        proc(901, 900, "sleep"),
        proc(902, 900, "sleep"),
        proc(903, 900, "sleep"),
        proc(904, 901, "sleep"),
        proc(905, 902, "sleep"),
        proc(910, 1, "zsh"),
        proc(911, 910, "zsh"),
        proc(912, 911, "cat"),
    ]
}

fn snapshot_of(processes: Vec<ProcInfo>) -> Snapshot {
    let mut snapshot = common::fixture_snapshot();
    snapshot.system.proc_count = processes.len();
    snapshot.processes = processes;
    snapshot
}

fn snapshot() -> Snapshot {
    snapshot_of(processes())
}

fn settings(lang: Lang, theme: ThemePref) -> Settings {
    Settings {
        ui_mode: Some(UiMode::Simple),
        language: Some(lang),
        theme,
        not_antivirus_notice_seen: true,
        tutorial: TutorialState {
            version_seen: TOUR_VERSION,
            offer: Offer::Done,
        },
        ..Settings::default()
    }
}

fn app_with(lang: Lang, theme: ThemePref) -> App {
    let mut app = App::new_for_test(settings(lang, theme), snapshot(), common::temp_db_path());
    app.set_identity_provider(Box::new(Scripted));
    app
}

fn run(app: App) -> Harness<'static, App> {
    let mut harness = common::harness(app);
    harness.run();
    harness
}

fn rows() -> Vec<AppRow> {
    let snapshot = snapshot();
    build_rows(&snapshot.processes, &snapshot.system, OWN_PID)
}

fn row<'a>(rows: &'a [AppRow], name: &str) -> &'a AppRow {
    rows.iter()
        .find(|r| r.name == name)
        .unwrap_or_else(|| panic!("no row named {name}"))
}

fn target_of(row: &AppRow) -> ProcTarget {
    ProcTarget {
        pid: row.rep_pid,
        start_time: row.rep_start_time,
        name: row.name.clone(),
    }
}

// ---------------------------------------------------------------------------------------------
// Counts
// ---------------------------------------------------------------------------------------------

#[test]
fn row_counts_same_name_instances() {
    let rows = rows();
    let firefox: Vec<_> = rows.iter().filter(|r| r.name == "firefox").collect();
    assert_eq!(firefox.len(), 1, "three firefox, one row");
    assert_eq!(firefox[0].instances, 3);
    assert_eq!(firefox[0].pids.len(), 3);
}

#[test]
fn row_counts_descendants_across_names() {
    let rows = rows();
    let bash = row(&rows, "bash");
    assert_eq!(bash.instances, 1);
    assert_eq!(bash.total, 6, "bash, 3 sleep and 2 grandchildren");
    assert_eq!(bash.subprocesses, 5);
    let firefox = row(&rows, "firefox");
    assert_eq!(firefox.total, 7);
    assert_eq!(firefox.subprocesses, 4);
    let cat = row(&rows, "cat");
    assert_eq!((cat.total, cat.subprocesses), (1, 0));
}

#[test]
fn descendants_are_counted_once() {
    let rows = rows();
    // zsh 911 is both an instance of the program and a descendant of zsh 910; cat 912 hangs
    // under it: three processes, not four.
    let zsh = row(&rows, "zsh");
    assert_eq!(zsh.instances, 2);
    assert_eq!(zsh.total, 3);
    assert_eq!(zsh.subprocesses, 1);

    // Links that loop (a process that is its own parent, two processes that are each other's
    // parent) neither hang nor count a process twice.
    let mut procs = processes();
    procs.push(proc(950, 951, "loopy"));
    procs.push(proc(951, 950, "spinner"));
    procs.push(proc(952, 952, "loopy"));
    let snapshot = snapshot_of(procs);
    let rows = build_rows(&snapshot.processes, &snapshot.system, OWN_PID);
    let loopy = row(&rows, "loopy");
    assert_eq!(loopy.instances, 2);
    assert_eq!(loopy.total, 3, "950, 952 and the spinner 951 below 950");
}

#[test]
fn row_total_matches_confirmation_count() {
    let snapshot = snapshot();
    let rows = build_rows(&snapshot.processes, &snapshot.system, OWN_PID);
    let list = ProtectedList::empty();
    for row in &rows {
        let planned = plan(
            Scope::GroupTree,
            &target_of(row),
            &snapshot.processes,
            &list,
            OWN_PID,
        );
        assert_eq!(
            planned.members.len(),
            row.total,
            "the row and the confirmation count {} differently",
            row.name
        );
        let named = planned
            .members
            .iter()
            .filter(|m| m.name == row.name)
            .count();
        assert_eq!(named, row.instances, "{}", row.name);
        assert_eq!(row.total - row.instances, row.subprocesses, "{}", row.name);
    }
}

#[test]
fn row_total_excludes_own_processes_like_the_confirmation() {
    // KernelPulse launched from a terminal: the interface (by PID, under a foreign name) and the
    // collector (by name) hang under `termhost`.
    let mut procs = processes();
    procs.push(proc(960, 1, "termhost"));
    procs.push(proc(961, 960, "bash"));
    procs.push(proc(OWN_PID, 961, "ui-under-a-foreign-name"));
    procs.push(proc(962, 961, "kernelpulse-collector"));
    procs.push(proc(963, 961, "sleep"));
    let snapshot = snapshot_of(procs);
    let rows = build_rows(&snapshot.processes, &snapshot.system, OWN_PID);
    let list = ProtectedList::empty();
    for row in &rows {
        let planned = plan(
            Scope::GroupTree,
            &target_of(row),
            &snapshot.processes,
            &list,
            OWN_PID,
        );
        assert_eq!(
            planned.members.len(),
            row.total,
            "the row and the confirmation count {} differently",
            row.name
        );
    }
    let termhost = row(&rows, "termhost");
    assert_eq!(termhost.total, 3, "termhost, bash and sleep");
    assert_eq!(termhost.subprocesses, 2);
}

#[test]
fn descendants_are_computed_once_per_cycle() {
    let mut harness = run(app_with(Lang::En, ThemePref::Dark));
    for _ in 0..5 {
        harness.step();
    }
    assert_eq!(
        harness.state().simple.rows_builds(),
        1,
        "many frames of the same cycle build the rows (and the child map) once"
    );

    // A new cycle of the collector brings a new snapshot: one more build, once.
    {
        let state = harness.state();
        let mut shared = state.collector.shared.lock().expect("shared state");
        shared.snapshot.system.ts += 5.0;
    }
    for _ in 0..5 {
        harness.step();
    }
    assert_eq!(harness.state().simple.rows_builds(), 2);
}

#[test]
fn row_shows_total_and_subprocesses_in_both_languages() {
    let harness = run(app_with(Lang::En, ThemePref::Dark));
    harness.get_by_label("7 processes");
    harness.get_by_label("including 4 subprocesses");
    assert_eq!(
        harness.query_all_by_label("including 1 subprocess").count(),
        2,
        "Web Content and zsh"
    );

    let harness = run(app_with(Lang::Fr, ThemePref::Dark));
    harness.get_by_label("7 processus");
    harness.get_by_label("dont 4 sous-processus");
    assert_eq!(
        harness.query_all_by_label("dont 1 sous-processus").count(),
        2
    );
}

// ---------------------------------------------------------------------------------------------
// The Kill button
// ---------------------------------------------------------------------------------------------

fn kill_buttons<'a>(
    harness: &'a Harness<'static, App>,
    prefix: &str,
) -> Vec<egui_kittest::Node<'a>> {
    harness
        .query_all_by_role(Role::Button)
        .filter(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.starts_with(prefix))
        })
        .collect()
}

/// Makes the window tall enough for the whole list.
fn show_every_row(harness: &mut Harness<'static, App>) {
    harness.set_size(eframe::egui::vec2(1440.0, 1000.0));
    harness.run();
}

#[test]
fn every_row_has_a_kill_button() {
    let mut harness = run(app_with(Lang::En, ThemePref::Dark));
    show_every_row(&mut harness);
    let expected = rows().len();
    assert!(expected >= 8);
    assert_eq!(
        kill_buttons(&harness, "Kill ").len(),
        expected,
        "one Kill button per row"
    );
}

#[test]
fn kill_button_is_destructive_with_icon_and_word() {
    let _render = RENDER_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut harness = run(app_with(Lang::En, ThemePref::Dark));
    show_every_row(&mut harness);
    // The icon and the word, never the colour alone.
    let text = kill_button_text();
    assert!(text.contains(kernelpulse::ui::icons::SKULL), "icon: {text}");
    assert!(text.contains("Kill"), "word: {text}");

    // Drawn with the crit text and outline of the guide, not the default button look.
    let crit = theme::tokens(true).crit;
    let rect = harness
        .get_by_role_and_label(Role::Button, "Kill cat")
        .rect();
    let image = harness.render().expect("render");
    let ppp = harness.ctx.pixels_per_point();
    let close = |c: [u8; 4]| {
        let d = |a: u8, b: u8| i32::from(a).abs_diff(i32::from(b));
        d(c[0], crit.r()) + d(c[1], crit.g()) + d(c[2], crit.b()) < 60
    };
    let mut crit_pixels = 0;
    for y in (rect.min.y * ppp) as u32..(rect.max.y * ppp) as u32 {
        for x in (rect.min.x * ppp) as u32..(rect.max.x * ppp) as u32 {
            if close(image.get_pixel(x, y).0) {
                crit_pixels += 1;
            }
        }
    }
    assert!(
        crit_pixels > 20,
        "the Kill button has no crit outline or text ({crit_pixels} pixels)"
    );
}

#[test]
fn kill_button_has_an_accessible_name_with_counts() {
    let harness = run(app_with(Lang::En, ThemePref::Dark));
    harness.get_by_role_and_label(Role::Button, "Kill Firefox and its 4 subprocesses");
    harness.get_by_role_and_label(Role::Button, "Kill bash and its 5 subprocesses");
    harness.get_by_role_and_label(Role::Button, "Kill zsh and its 1 subprocess");
    harness.get_by_role_and_label(Role::Button, "Kill cat");
}

#[test]
fn kill_label_follows_the_language() {
    let harness = run(app_with(Lang::Fr, ThemePref::Dark));
    harness.get_by_role_and_label(Role::Button, "Tuer Firefox et ses 4 sous-processus");
    harness.get_by_role_and_label(Role::Button, "Tuer zsh et son sous-processus");
    harness.get_by_role_and_label(Role::Button, "Tuer cat");
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Kill cat")
            .is_none()
    );
}

#[test]
fn kill_button_is_keyboard_reachable() {
    let mut harness = run(app_with(Lang::En, ThemePref::Dark));
    harness
        .get_by_role_and_label(Role::Button, "Kill Firefox and its 4 subprocesses")
        .focus();
    harness.run();
    harness.key_press(eframe::egui::Key::Enter);
    harness.run();
    assert!(
        harness.state().pending.is_some(),
        "Enter on the focused button opens the confirmation"
    );
}

#[test]
fn row_height_stays_44px() {
    assert_eq!(ROW_HEIGHT, 44.0);
    let harness = run(app_with(Lang::En, ThemePref::Dark));
    let mut centers: Vec<f32> = kill_buttons(&harness, "Kill ")
        .iter()
        .map(|n| {
            let r = n.rect();
            assert!(r.height() <= ROW_HEIGHT, "the button fits in the row");
            r.center().y
        })
        .collect();
    centers.sort_by(f32::total_cmp);
    for pair in centers.windows(2) {
        let step = pair[1] - pair[0];
        assert!(
            (ROW_HEIGHT..=ROW_HEIGHT + 8.0).contains(&step),
            "rows are {step} px apart"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Confirmation and sending (simulated executor)
// ---------------------------------------------------------------------------------------------

type Call = (ActionRequest, Vec<u32>);

#[derive(Clone, Default)]
struct Calls(Arc<Mutex<Vec<Call>>>);

impl Calls {
    fn all(&self) -> Vec<Call> {
        self.0.lock().expect("calls").clone()
    }
}

/// Records every request, and the processes it reaches, instead of sending it.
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
        let reached: Vec<u32> = plan(request.scope, &request.target, procs, &self.list, OWN_PID)
            .members
            .iter()
            .map(|m| m.pid)
            .collect();
        self.calls
            .0
            .lock()
            .expect("calls")
            .push((request.clone(), reached.clone()));
        Ok(TreeReport {
            sent: reached,
            failed: vec![],
        })
    }
}

fn kill_harness(list: ProtectedList) -> (Harness<'static, App>, Calls) {
    let calls = Calls::default();
    let mut app = app_with(Lang::En, ThemePref::Dark);
    app.set_action_runner(Box::new(MockRunner {
        list,
        calls: calls.clone(),
    }));
    (run(app), calls)
}

const FIREFOX_KILL: &str = "Kill Firefox and its 4 subprocesses";

#[test]
fn kill_opens_confirmation_with_the_process_count() {
    let (mut harness, calls) = kill_harness(ProtectedList::empty());
    harness
        .get_by_role_and_label(Role::Button, FIREFOX_KILL)
        .click();
    harness.run();
    assert!(calls.all().is_empty(), "nothing is sent before confirming");
    let pending = harness.state().pending.as_ref().expect("a confirmation");
    assert_eq!(pending.action, Action::Kill);
    assert_eq!(pending.scope, Scope::GroupTree);
    assert_eq!(pending.name, "firefox");
    harness.get_by_label("Kill firefox and its 4 subprocesses?");
    harness.get_by_label("Processes affected: 7");
    harness.get_by_label_contains("Unsaved data will be lost.");
}

#[test]
fn kill_confirmed_sends_kill_to_group_and_descendants() {
    let (mut harness, calls) = kill_harness(ProtectedList::empty());
    harness
        .get_by_role_and_label(Role::Button, FIREFOX_KILL)
        .click();
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Kill").click();
    harness.run();
    let calls = calls.all();
    assert_eq!(calls.len(), 1);
    let (request, reached) = &calls[0];
    assert_eq!(request.action, Action::Kill);
    assert_eq!(request.scope, Scope::GroupTree);
    assert_eq!(request.target.name, "firefox");
    assert_eq!(request.typed_name, None);
    let reached: BTreeSet<u32> = reached.iter().copied().collect();
    assert_eq!(
        reached,
        BTreeSet::from([801, 802, 803, 822, 823, 840, 850]),
        "every instance and every descendant, once"
    );
    assert!(harness.state().pending.is_none());
}

#[test]
fn kill_cancel_sends_nothing() {
    let (mut harness, calls) = kill_harness(ProtectedList::empty());
    harness
        .get_by_role_and_label(Role::Button, FIREFOX_KILL)
        .click();
    harness.run();
    harness
        .get_by_role_and_label(Role::Button, "Cancel")
        .click();
    harness.run();
    assert!(calls.all().is_empty());
    assert!(harness.state().pending.is_none());
}

#[test]
fn protected_app_requires_the_typed_name() {
    let label = "Type the exact process name to confirm:";
    // One descendant of another name is protected: the whole program asks for its name.
    let (mut harness, calls) = kill_harness(ProtectedList::empty().with_pid(823));
    harness
        .get_by_role_and_label(Role::Button, FIREFOX_KILL)
        .click();
    harness.run();
    assert!(
        harness
            .get_by_role_and_label(Role::Button, "Kill")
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
            .get_by_role_and_label(Role::Button, "Kill")
            .accesskit_node()
            .is_disabled(),
        "a partial name does not unlock the button"
    );
    harness
        .get_by_role_and_label(Role::TextInput, label)
        .type_text("x");
    harness.run();
    harness.get_by_role_and_label(Role::Button, "Kill").click();
    harness.run();
    let calls = calls.all();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0.typed_name.as_deref(), Some("firefox"));
}

// ---------------------------------------------------------------------------------------------
// The verified send of the core
// ---------------------------------------------------------------------------------------------

#[test]
fn protection_is_evaluated_on_the_whole_union() {
    let procs = processes();
    let root = ProcTarget::from_proc(&procs[1]);
    // "Web Content" is neither a firefox instance nor in the same-name group: only the union
    // (instances and descendants) reaches it.
    let list = ProtectedList::empty().with_name("Web Content");
    let by_name = plan(Scope::Group, &root, &procs, &list, OWN_PID);
    assert!(matches!(
        by_name.protection,
        kernelpulse_core::actions::Protection::None
    ));
    let union = plan(Scope::GroupTree, &root, &procs, &list, OWN_PID);
    assert!(matches!(
        union.protection,
        kernelpulse_core::actions::Protection::Protected { .. }
    ));
    assert_eq!(union.confirm_name, "firefox");

    // And the verified send refuses without the exact name, before touching anything.
    for typed in [None, Some("Web Content"), Some("Firefox"), Some("")] {
        assert_eq!(
            send_group_tree_checked("firefox", Action::Resume, &procs, &list, OWN_PID, typed)
                .unwrap_err(),
            ActionError::NeedsTypedName,
            "typed {typed:?}"
        );
    }
}

#[test]
fn own_processes_are_excluded_even_with_the_typed_name() {
    let own_pid = std::process::id();
    let mut procs = processes();
    procs.push(proc(own_pid, 1, "kernelpulse"));
    procs.push(proc(970, own_pid, "kernelpulse-collector"));
    procs.push(proc(971, 1, "kernelpulse-collector"));
    let list = ProtectedList::default_for(Os::Linux);

    // The plan leaves them out, whichever program the user asked about.
    let target = ProcTarget::from_proc(procs.iter().find(|p| p.pid == own_pid).expect("own"));
    let planned = plan(Scope::GroupTree, &target, &procs, &list, own_pid);
    assert!(planned.members.is_empty(), "{:?}", planned.members);

    // Sending to a program made only of KernelPulse processes fails, typed name or not. The
    // signal is harmless in case of a bug (SIGCONT).
    for typed in [None, Some("kernelpulse")] {
        let result =
            send_group_tree_checked("kernelpulse", Action::Resume, &procs, &list, own_pid, typed);
        assert!(
            matches!(result, Err(ActionError::Failed(_))),
            "typed {typed:?}: {result:?}"
        );
    }

    // A foreign program that spawned them is planned without them.
    let mut procs = processes();
    procs.push(proc(own_pid, 801, "kernelpulse"));
    procs.push(proc(971, 801, "kernelpulse-collector"));
    let root = ProcTarget::from_proc(&procs[1]);
    let planned = plan(Scope::GroupTree, &root, &procs, &list, own_pid);
    assert_eq!(planned.members.len(), 7);
    assert!(
        planned
            .members
            .iter()
            .all(|m| !m.name.starts_with("kernelpulse"))
    );
}

/// The card's Close acts on every instance by name (`Scope::Group`): KernelPulse's own processes
/// are left out of that as well, whichever name is typed.
#[test]
fn own_processes_are_excluded_from_a_group_by_name_too() {
    let own_pid = std::process::id();
    let mut procs = processes();
    procs.push(proc(own_pid, 1, "kernelpulse"));
    procs.push(proc(971, 1, "kernelpulse-collector"));
    let list = ProtectedList::default_for(Os::Linux);

    let target = ProcTarget::from_proc(procs.iter().find(|p| p.pid == own_pid).expect("own"));
    let planned = plan(Scope::Group, &target, &procs, &list, own_pid);
    assert!(planned.members.is_empty(), "{:?}", planned.members);
    let collector = ProcTarget::from_proc(procs.iter().find(|p| p.pid == 971).expect("collector"));
    let planned = plan(Scope::Group, &collector, &procs, &list, own_pid);
    assert!(planned.members.is_empty(), "{:?}", planned.members);

    // The signal is harmless in case of a bug (SIGCONT).
    for (name, typed) in [
        ("kernelpulse", None),
        ("kernelpulse", Some("kernelpulse")),
        ("kernelpulse-collector", Some("kernelpulse-collector")),
    ] {
        let result = send_group_checked(name, Action::Resume, &procs, &list, own_pid, typed);
        assert!(
            matches!(result, Err(ActionError::Failed(_))),
            "{name} typed {typed:?}: {result:?}"
        );
    }

    // A program that is not KernelPulse is planned as before.
    let firefox = ProcTarget::from_proc(&procs[0]);
    let planned = plan(Scope::Group, &firefox, &procs, &list, own_pid);
    assert_eq!(planned.members.len(), 3);
}

/// What the card's Close reaches is the instances by name, KernelPulse's own left out: a program
/// of KernelPulse's processes only has none, whatever it started.
#[test]
fn a_row_counts_the_instances_that_closing_reaches() {
    let own_pid = std::process::id();
    let mut procs = processes();
    procs.push(proc(own_pid, 1, "kernelpulse"));
    procs.push(proc(own_pid + 1, own_pid, "helper"));
    let snapshot = snapshot_of(procs);
    let rows = build_rows(&snapshot.processes, &snapshot.system, own_pid);
    let own = row(&rows, "kernelpulse");
    assert_eq!(own.closable, 0);
    assert_eq!(own.total, 1, "its helper is not KernelPulse's own process");
    assert_eq!(row(&rows, "firefox").closable, 3);
}

#[cfg(unix)]
#[test]
fn pid_reuse_is_refused_by_identity_check() {
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .expect("spawn sleep");
    // The list says that this PID started long before the real process did: as far as the
    // verified send can tell, the PID now belongs to another process.
    let mut stale = proc(child.id(), 1, "sleeper");
    stale.start_time = 1_000;
    let procs = vec![stale];
    let result = send_group_tree_checked(
        "sleeper",
        Action::Resume,
        &procs,
        &ProtectedList::empty(),
        OWN_PID,
        None,
    );
    let alive = child.try_wait().expect("wait").is_none();
    child.kill().expect("kill child");
    child.wait().expect("reap child");
    assert_eq!(result.unwrap_err(), ActionError::PidReused);
    assert!(alive, "nothing was sent to the process");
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
    let mut app = app_with(Lang::En, theme);
    app.ai.force_key_present(false);
    let mut harness = common::harness(app);
    harness.run();
    let options = SnapshotOptions::new().output_path(common::snapshot_dir());
    harness.snapshot_options(name, &options);
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn simple_rows_light() {
    snapshot_check("simple_rows_light", ThemePref::Light);
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn simple_rows_dark() {
    snapshot_check("simple_rows_dark", ThemePref::Dark);
}
