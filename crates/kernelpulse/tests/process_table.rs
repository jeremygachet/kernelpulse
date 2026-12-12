//! Process table: configurable columns and the state remembered between launches.

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use eframe::Storage as _;
use eframe::egui::{self, accesskit::Role};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use kernelpulse::ui::columns::{ColumnConfig, ColumnId};
use kernelpulse::ui::confirm::{ActionRequest, ActionRunner};
use kernelpulse::ui::process_table::group_programs;
use kernelpulse::ui::{App, SortKey, Tab};
use kernelpulse_core::actions::{
    Action, ActionError, Plan, ProcTarget, ProtectedList, Scope, TreeReport, plan,
};
use kernelpulse_core::config::Os;
use kernelpulse_core::model::ProcInfo;

/// In-memory stand-in for the storage eframe hands to the application.
#[derive(Default)]
struct MemStorage(HashMap<String, String>);

impl eframe::Storage for MemStorage {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.to_string(), value);
    }
    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }
    fn flush(&mut self) {}
}

#[test]
fn hidden_column_not_rendered() {
    let mut harness = common::harness(common::test_app(None));
    harness.run();
    assert!(harness.query_by_label("Thr").is_some(), "shown by default");
    assert!(harness.query_by_label("Write").is_some());

    harness
        .state_mut()
        .columns
        .set_visible(ColumnId::Threads, false);
    harness
        .state_mut()
        .columns
        .set_visible(ColumnId::Write, false);
    harness.run();
    assert!(harness.query_by_label("Thr").is_none());
    assert!(harness.query_by_label("Write").is_none());
    assert!(harness.query_by_label("Read").is_some(), "others stay");
}

#[test]
fn column_order_persists_across_restart() {
    let mut app = common::test_app(None);
    app.columns.set_visible(ColumnId::Command, false);
    app.columns.move_column(ColumnId::Name, 0);
    let expected = app.columns.clone();
    assert_eq!(expected.order[0], ColumnId::Name);

    let mut storage = MemStorage::default();
    app.save_state(&mut storage);

    let mut restarted = common::test_app(None);
    assert_ne!(restarted.columns, expected);
    restarted.restore_state(&storage);
    assert_eq!(restarted.columns, expected);
    assert!(!restarted.columns.is_visible(ColumnId::Command));
}

#[test]
fn sort_and_tab_persist() {
    let mut app = common::test_app(None);
    app.sort = SortKey::Mem;
    app.sort_desc = false;
    app.tab = Tab::History;
    app.group_by_program = true;
    let mut storage = MemStorage::default();
    app.save_state(&mut storage);

    let mut restarted = common::test_app(None);
    restarted.restore_state(&storage);
    assert_eq!(restarted.sort, SortKey::Mem);
    assert!(!restarted.sort_desc);
    assert_eq!(restarted.tab, Tab::History);
    assert!(restarted.group_by_program);
}

#[test]
fn panel_width_persists() {
    let mut app = common::test_app(None);
    app.panel_width = 333.0;
    let mut storage = MemStorage::default();
    app.save_state(&mut storage);

    let mut restarted = common::test_app(None);
    restarted.restore_state(&storage);
    assert_eq!(restarted.panel_width, 333.0);
}

#[test]
fn damaged_state_falls_back_to_defaults() {
    let mut storage = MemStorage::default();
    storage.set_string("kernelpulse.table_state", "{not json".into());
    let mut app = common::test_app(None);
    app.restore_state(&storage);
    assert_eq!(app.columns, ColumnConfig::default());
    assert_eq!(app.tab, Tab::Processes);
}

/// Three instances of one program, 10 % CPU and 20 MiB each.
fn three_workers() -> Vec<ProcInfo> {
    let template = common::fixture_snapshot().processes[0].clone();
    (0..3)
        .map(|i| ProcInfo {
            pid: 5000 + i,
            name: "worker".to_string(),
            cpu: 10.0,
            mem: 20 * 1024 * 1024,
            ..template.clone()
        })
        .collect()
}

#[test]
fn grouping_sums_cpu_and_mem() {
    let procs = three_workers();
    let groups = group_programs(&procs, "");
    assert_eq!(groups.len(), 1);
    let group = &groups[0];
    assert_eq!(group.name, "worker");
    assert_eq!(group.count, 3);
    assert_eq!(group.members.len(), 3);
    assert!((group.cpu - 30.0).abs() < 1e-3, "cpu {}", group.cpu);
    assert_eq!(group.mem, 60 * 1024 * 1024);
}

fn grouped_harness(filter: &str) -> Harness<'static, App> {
    let mut app = common::test_app(None);
    app.group_by_program = true;
    app.filter = filter.to_string();
    let mut harness = common::harness(app);
    harness.run();
    harness
}

/// Clicks at the far right of the row whose name cell contains `text`: the labels of the cells
/// take the clicks that land on them.
fn click_row(harness: &mut Harness<'static, App>, text: &str, button: egui::PointerButton) {
    let y = harness.get_by_label_contains(text).rect().center().y;
    let pos = egui::pos2(common::WINDOW_SIZE.x - 40.0, y);
    harness.hover_at(pos);
    harness.run();
    for pressed in [true, false] {
        harness.event(egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::default(),
        });
    }
    harness.run();
}

#[test]
fn group_expands_to_instances() {
    let mut harness = grouped_harness("");
    harness.get_by_label_contains("Web Content (2)");
    assert!(
        harness.query_by_label("822").is_none(),
        "collapsed: no instance row"
    );

    click_row(
        &mut harness,
        "Web Content (2)",
        egui::PointerButton::Primary,
    );
    harness.get_by_label("822");
    harness.get_by_label("823");
    assert!(
        harness.state().selected.is_none(),
        "a group is not selected"
    );

    click_row(
        &mut harness,
        "Web Content (2)",
        egui::PointerButton::Primary,
    );
    assert!(harness.query_by_label("822").is_none(), "collapsed again");
}

#[test]
fn filter_applies_to_groups() {
    let snapshot = common::fixture_snapshot();
    let groups = group_programs(&snapshot.processes, "web");
    assert_eq!(groups.len(), 1);
    assert_eq!((groups[0].name, groups[0].count), ("Web Content", 2));
    assert!(group_programs(&snapshot.processes, "no-such-program").is_empty());

    let harness = grouped_harness("rsyslogd");
    harness.get_by_label_contains("rsyslogd (1)");
    assert!(harness.query_by_label_contains("firefox").is_none());
    assert!(harness.query_by_label_contains("Web Content").is_none());
}

/// Records every request instead of sending it.
struct MockRunner {
    calls: Arc<Mutex<Vec<ActionRequest>>>,
}

impl ActionRunner for MockRunner {
    fn os(&self) -> Os {
        Os::Linux
    }

    fn plan(&self, scope: Scope, target: &ProcTarget, procs: &[ProcInfo]) -> Plan {
        plan(scope, target, procs, &ProtectedList::empty(), 4_000_000_000)
    }

    fn run(&self, request: &ActionRequest, _procs: &[ProcInfo]) -> Result<TreeReport, ActionError> {
        self.calls.lock().expect("calls").push(request.clone());
        Ok(TreeReport {
            sent: vec![request.target.pid],
            failed: vec![],
        })
    }
}

#[test]
fn group_row_menu_terminates_all_instances() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let mut app = common::test_app(None);
    app.group_by_program = true;
    app.set_action_runner(Box::new(MockRunner {
        calls: calls.clone(),
    }));
    let mut harness = common::harness(app);
    harness.run();

    click_row(
        &mut harness,
        "Web Content (2)",
        egui::PointerButton::Secondary,
    );
    harness
        .get_by_label("Terminate all instances of Web Content")
        .click();
    harness.run();
    harness.get_by_label("Terminate all instances of Web Content?");
    assert!(calls.lock().expect("calls").is_empty(), "nothing sent yet");

    harness
        .get_by_role_and_label(Role::Button, "Terminate")
        .click();
    harness.run();

    let calls = calls.lock().expect("calls");
    assert_eq!(calls.len(), 1, "one call for the whole group");
    assert_eq!(calls[0].scope, Scope::Group);
    assert_eq!(calls[0].action, Action::Terminate);
    assert_eq!(calls[0].target.name, "Web Content");
}

/// Widths the user gave to the columns follow the column, not its position: after a column was
/// moved, each header keeps the width of its own column.
#[test]
fn column_widths_follow_the_column_after_a_reorder() {
    let mut harness = common::harness(common::test_app(None));
    harness.run();
    let pid_before = harness.get_by_label("PID").rect().min.x;
    let user_before = harness.get_by_label("User").rect().min.x;
    let pid_width = user_before - pid_before;
    assert!(pid_width > 60.0, "PID column is wider than 60: {pid_width}");

    // Put PID right after User: User (90 wide) now leads, PID (64 wide) follows.
    harness.state_mut().columns.move_column(ColumnId::Pid, 1);
    harness.run();
    let user_after = harness.get_by_label("User").rect().min.x;
    let pid_after = harness.get_by_label("PID").rect().min.x;
    let user_width = pid_after - user_after;
    assert!(
        user_width > 85.0,
        "User keeps its own width after the move, got {user_width} (PID had {pid_width})"
    );
}
