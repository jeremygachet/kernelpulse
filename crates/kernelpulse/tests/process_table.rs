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
use kernelpulse::ui::process_table::{
    GroupCells, MAX_CELL_VALUES, PriorityCache, PriorityProvider, compare_gpu, concat_values,
    group_programs, group_programs_cached, process_gpu,
};
use kernelpulse::ui::{App, SortKey, Tab};
use kernelpulse_core::actions::{
    Action, ActionError, Plan, ProcTarget, ProtectedList, Scope, TreeReport, plan,
};
use kernelpulse_core::config::Os;
use kernelpulse_core::model::{GpuUsage, ProcInfo};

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

// ---------------------------------------------------------------------------------------------
// Clicks anywhere on a row, name included.
// ---------------------------------------------------------------------------------------------

/// Presses and releases `button` on the middle of the cell that reads `text`.
fn click_on_label(harness: &mut Harness<'static, App>, text: &str, button: egui::PointerButton) {
    let pos = harness.get_by_label(text).rect().center();
    click_at(harness, pos, button);
}

fn click_at(harness: &mut Harness<'static, App>, pos: egui::Pos2, button: egui::PointerButton) {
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
fn left_click_on_the_name_selects_the_process() {
    let mut harness = common::harness(common::test_app(None));
    harness.run();
    click_on_label(&mut harness, "firefox", egui::PointerButton::Primary);
    assert_eq!(harness.state().selected, Some(801));
}

#[test]
fn right_click_on_the_name_opens_the_menu() {
    let mut harness = common::harness(common::test_app(None));
    harness.run();
    click_on_label(&mut harness, "firefox", egui::PointerButton::Secondary);
    harness.get_by_label("Terminate (SIGTERM)");
}

#[test]
fn click_on_the_name_of_a_group_expands_it() {
    let mut app = common::test_app(None);
    app.group_by_program = true;
    let mut harness = common::harness(app);
    harness.run();
    let pos = harness
        .get_by_label_contains("Web Content (2)")
        .rect()
        .center();
    click_at(&mut harness, pos, egui::PointerButton::Primary);
    harness.get_by_label("822");
}

// ---------------------------------------------------------------------------------------------
// Grouped mode: the values of the instances.
// ---------------------------------------------------------------------------------------------

fn texts(values: &[Option<&str>]) -> Vec<Option<String>> {
    values.iter().map(|v| v.map(str::to_string)).collect()
}

#[test]
fn concatenation_drops_duplicates_and_keeps_the_order_of_first_appearance() {
    let cell = concat_values(texts(&[Some("alice"), Some("root"), Some("alice")]), ", ");
    assert_eq!(cell.shown, "alice, root");
    assert_eq!(cell.all, ["alice", "root"]);
    assert!(!cell.truncated);
}

#[test]
fn concatenation_ignores_unknown_values_and_can_be_empty() {
    let cell = concat_values(texts(&[None, Some("S"), None]), ", ");
    assert_eq!(cell.shown, "S");
    let empty = concat_values(texts(&[None, None]), ", ");
    assert_eq!(empty.shown, "");
    assert!(empty.all.is_empty());
    assert!(!empty.truncated);
}

#[test]
fn concatenation_shows_five_values_then_an_ellipsis() {
    let seven: Vec<Option<String>> = (1..=7).map(|n| Some(n.to_string())).collect();
    let cell = concat_values(seven, ", ");
    assert_eq!(MAX_CELL_VALUES, 5);
    assert_eq!(cell.shown, "1, 2, 3, 4, 5, …");
    assert_eq!(cell.all.len(), 7);
    assert!(cell.truncated);

    let five: Vec<Option<String>> = (1..=5).map(|n| Some(n.to_string())).collect();
    let cell = concat_values(five, ", ");
    assert_eq!(cell.shown, "1, 2, 3, 4, 5");
    assert!(!cell.truncated);
}

#[test]
fn group_pids_are_sorted_and_the_common_user_is_shown_once() {
    let mut procs = three_workers();
    procs.reverse();
    procs[0].state = kernelpulse_core::model::ProcState::Running;
    let groups = group_programs(&procs, "");
    let group = &groups[0];
    assert_eq!(group.pids.shown, "5000, 5001, 5002");
    assert_eq!(group.users.all.len(), 1, "one user for the three instances");
    assert_eq!(group.users.shown, procs[0].user.clone().unwrap_or_default());
    // 5002 comes last in PID order; the state of the first PID leads.
    let first_state = procs
        .iter()
        .find(|p| p.pid == 5000)
        .map(|p| p.state.letter())
        .unwrap_or_default();
    assert!(group.states.shown.starts_with(first_state));
}

#[test]
fn group_row_shows_pid_user_priority_and_state_of_its_instances() {
    let harness = grouped_harness("");
    harness.get_by_label("822, 823");
    harness.get_by_label("R, S");
    // The fixture gives every process priority 0 and the same user to both instances.
    assert!(
        harness.query_all_by_label("0").count() >= 1,
        "the priority cell of the group"
    );
    assert!(
        harness.query_by_label_contains("--fixture").is_none(),
        "the Command column of a group stays empty"
    );
}

/// Seven instances of one program with seven different users.
fn seven_users_app() -> App {
    let app = common::test_app(None);
    {
        let mut shared = app.collector.shared.lock().expect("shared state");
        let template = shared.snapshot.processes[0].clone();
        shared.snapshot.processes = (0..7)
            .map(|i| ProcInfo {
                pid: 7000 + i,
                name: "svc".to_string(),
                user: Some(format!("user{i}")),
                ..template.clone()
            })
            .collect();
    }
    let mut app = app;
    app.group_by_program = true;
    app
}

#[test]
fn group_cell_with_more_than_five_values_ends_with_an_ellipsis() {
    let mut harness = common::harness(seven_users_app());
    harness.run();
    harness.get_by_label("user0, user1, user2, user3, user4, …");
}

#[test]
fn truncated_cell_gets_its_tooltip_after_one_second_not_before() {
    let mut harness = common::harness(seven_users_app());
    harness.run();
    let pos = harness
        .get_by_label("user0, user1, user2, user3, user4, …")
        .rect()
        .center();
    harness.hover_at(pos);
    // A step is a quarter of a second: 0.5 s is less than the delay of this tooltip.
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("7 User").is_none());
    harness.run_steps(6);
    harness.get_by_label_contains("7 User");
}

#[test]
fn a_cell_that_is_not_truncated_has_no_slow_tooltip() {
    let mut harness = grouped_harness("");
    let pos = harness.get_by_label("822, 823").rect().center();
    harness.hover_at(pos);
    harness.run_steps(12);
    assert!(harness.query_by_label_contains("2 PID").is_none());
}

// ---------------------------------------------------------------------------------------------
// GPU.
// ---------------------------------------------------------------------------------------------

fn with_gpu(app: &App, gpu: Option<GpuUsage>) {
    app.collector
        .shared
        .lock()
        .expect("shared state")
        .snapshot
        .extras
        .gpu = gpu;
}

fn usage(total: f32, per_process: &[(u32, f32)]) -> GpuUsage {
    GpuUsage {
        total_pct: total,
        per_process: Some(per_process.iter().copied().collect()),
        partial: false,
    }
}

#[test]
fn gpu_column_is_shown_by_default_and_unmeasured_values_are_dashes() {
    let mut harness = common::harness(common::test_app(None));
    harness.run();
    harness.get_by_label_contains("GPU%");
    assert!(
        harness.query_all_by_label("—").count() >= 10,
        "no source: a dash on every row, never a zero"
    );
}

#[test]
fn gpu_cell_without_source_says_not_measured() {
    let mut harness = common::harness(common::test_app(None));
    harness.run();
    let pos = harness
        .query_all_by_label("—")
        .next()
        .expect("a cell")
        .rect()
        .center();
    harness.hover_at(pos);
    harness.run_steps(4);
    harness.get_by_label_contains("Not measured");
}

#[test]
fn gpu_column_shows_the_value_of_each_process() {
    let app = common::test_app(None);
    with_gpu(&app, Some(usage(63.0, &[(801, 41.5), (610, 7.5)])));
    let mut harness = common::harness(app);
    harness.run();
    for value in ["41.5", "7.5"] {
        assert!(
            harness.query_all_by_label_contains(value).count() >= 1,
            "{value} is not shown"
        );
    }
    assert!(harness.query_by_label("—").is_none(), "a source is there");
}

#[test]
fn gpu_column_sorts_in_both_directions() {
    let sorted = |desc: bool| {
        let mut app = common::test_app(None);
        with_gpu(&app, Some(usage(80.0, &[(801, 50.0), (610, 20.0)])));
        app.sort = SortKey::Gpu;
        app.sort_desc = desc;
        let mut harness = common::harness(app);
        harness.run();
        harness
    };
    let harness = sorted(true);
    let y = |name: &str| harness.get_by_label(name).rect().min.y;
    assert!(y("firefox") < y("gnome-shell"), "most used first");
    // Ascending: the processes that use no GPU lead, the busiest ones are far down the list.
    let harness = sorted(false);
    harness.get_by_label("systemd");
    assert!(harness.query_by_label("firefox").is_none());
}

#[test]
fn gpu_of_a_group_is_the_sum_of_its_instances_capped_at_100() {
    let app = common::test_app(None);
    with_gpu(
        &app,
        Some(usage(90.0, &[(822, 10.0), (823, 15.5), (801, 60.0)])),
    );
    let mut app = app;
    app.group_by_program = true;
    let mut harness = common::harness(app);
    harness.run();
    assert!(harness.query_all_by_label_contains("25.5").count() >= 1);

    let app = common::test_app(None);
    with_gpu(&app, Some(usage(95.0, &[(822, 70.0), (823, 60.0)])));
    let mut app = app;
    app.group_by_program = true;
    let mut harness = common::harness(app);
    harness.run();
    assert!(harness.query_all_by_label_contains("100.0").count() >= 1);
}

#[test]
fn header_gauge_shows_the_total_or_a_dash() {
    let app = common::test_app(None);
    with_gpu(&app, Some(usage(63.0, &[])));
    let mut harness = common::harness(app);
    harness.run();
    harness.get_by_label_contains("63.0%");

    let mut harness = common::harness(common::test_app(None));
    harness.run();
    harness.get_by_label("GPU");
}

// ---------------------------------------------------------------------------------------------
// A partial reading: the figures are lower bounds, and say so.
// ---------------------------------------------------------------------------------------------

fn partial_usage(total: f32, per_process: &[(u32, f32)]) -> GpuUsage {
    GpuUsage {
        partial: true,
        ..usage(total, per_process)
    }
}

#[test]
fn a_partial_header_gauge_is_a_lower_bound() {
    let app = common::test_app(None);
    with_gpu(&app, Some(partial_usage(3.0, &[(801, 3.0)])));
    let mut harness = common::harness(app);
    harness.run();
    harness.get_by_label_contains("≥ 3.0%");
}

#[test]
fn a_complete_header_gauge_is_exact() {
    let app = common::test_app(None);
    with_gpu(&app, Some(usage(3.0, &[(801, 3.0)])));
    let mut harness = common::harness(app);
    harness.run();
    harness.get_by_label_contains("3.0%");
    assert!(harness.query_by_label_contains("≥").is_none());
}

#[test]
fn a_partial_header_gauge_explains_itself_on_hover() {
    let app = common::test_app(None);
    with_gpu(&app, Some(partial_usage(3.0, &[(801, 3.0)])));
    let mut harness = common::harness(app);
    harness.run();
    let pos = harness.get_by_label_contains("≥ 3.0%").rect().center();
    harness.hover_at(pos);
    harness.run_steps(4);
    harness.get_by_label_contains("could not be read");
}

#[test]
fn a_group_with_an_unread_member_is_a_lower_bound() {
    // 823 is missing from the reading: the group of 822 and 823 is at least what 822 uses.
    let app = common::test_app(None);
    with_gpu(&app, Some(partial_usage(90.0, &[(822, 10.0), (801, 60.0)])));
    let mut app = app;
    app.group_by_program = true;
    let mut harness = common::harness(app);
    harness.run();
    assert!(harness.query_all_by_label_contains("≥ 10.0").count() >= 1);
}

#[test]
fn a_group_whose_members_were_all_read_is_exact_even_in_a_partial_reading() {
    let app = common::test_app(None);
    with_gpu(
        &app,
        Some(partial_usage(
            90.0,
            &[(822, 10.0), (823, 15.5), (801, 60.0)],
        )),
    );
    let mut app = app;
    app.group_by_program = true;
    let mut harness = common::harness(app);
    harness.run();
    assert!(harness.query_all_by_label_contains("25.5").count() >= 1);
    assert!(harness.query_all_by_label_contains("≥ 25.5").count() == 0);
}

#[test]
fn the_gpu_curve_is_named_a_lower_bound_while_the_reading_is_partial() {
    use kernelpulse::ui::process_table::gpu_curve_name;
    let partial = partial_usage(3.0, &[]);
    let complete = usage(3.0, &[]);
    assert_eq!(gpu_curve_name(Some(&complete)), "GPU %");
    assert_ne!(gpu_curve_name(Some(&partial)), "GPU %");
    assert!(gpu_curve_name(Some(&partial)).contains("GPU"));
    assert_eq!(gpu_curve_name(None), "GPU %");
}

// ---------------------------------------------------------------------------------------------
// Saved column layouts.
// ---------------------------------------------------------------------------------------------

const OLD_ORDER: &str =
    r#""Pid","User","Nice","State","Cpu","Mem","Threads","Read","Write","Time","Name","Command""#;

fn old_layout(visible: &str) -> ColumnConfig {
    let json = format!(r#"{{"visible":[{visible}],"order":[{OLD_ORDER}]}}"#);
    serde_json::from_str::<ColumnConfig>(&json)
        .expect("a layout saved before the GPU column")
        .sanitized()
}

#[test]
fn old_default_layout_gets_the_gpu_column_right_after_cpu() {
    let config = old_layout(OLD_ORDER);
    let shown = config.shown();
    let cpu = shown.iter().position(|c| *c == ColumnId::Cpu).expect("cpu");
    assert_eq!(shown[cpu + 1], ColumnId::Gpu);
    assert_eq!(shown.len(), ColumnId::ALL.len());
}

#[test]
fn old_customised_layout_keeps_its_choice_and_offers_the_gpu_column_hidden() {
    let config = old_layout(r#""Pid","Cpu","Name""#);
    assert_eq!(
        config.shown(),
        [ColumnId::Pid, ColumnId::Cpu, ColumnId::Name]
    );
    assert!(config.order.contains(&ColumnId::Gpu), "it can be shown");
    assert!(!config.is_visible(ColumnId::Gpu));
}

#[test]
fn default_layout_has_the_gpu_column_after_cpu() {
    let order = ColumnConfig::default().order;
    let cpu = order.iter().position(|c| *c == ColumnId::Cpu).expect("cpu");
    assert_eq!(order[cpu + 1], ColumnId::Gpu);
}

// ---------------------------------------------------------------------------------------------
// Review fixes.
// ---------------------------------------------------------------------------------------------

fn total_only(total: f32) -> GpuUsage {
    GpuUsage {
        total_pct: total,
        per_process: None,
        partial: false,
    }
}

#[test]
fn a_total_only_source_leaves_processes_unmeasured_but_shows_the_total() {
    let app = common::test_app(None);
    with_gpu(&app, Some(total_only(63.0)));
    let mut harness = common::harness(app);
    harness.run();
    harness.get_by_label_contains("63.0%");
    assert!(
        harness.query_all_by_label("—").count() >= 10,
        "no figure per process: a dash, never a zero"
    );
}

#[test]
fn a_total_only_source_leaves_groups_unmeasured_too() {
    let app = common::test_app(None);
    with_gpu(&app, Some(total_only(63.0)));
    let mut app = app;
    app.group_by_program = true;
    let mut harness = common::harness(app);
    harness.run();
    assert!(harness.query_all_by_label("—").count() >= 3);
}

#[test]
fn a_process_missing_from_the_listed_processes_uses_zero() {
    let app = common::test_app(None);
    with_gpu(&app, Some(usage(50.0, &[(801, 10.0)])));
    let mut harness = common::harness(app);
    harness.run();
    assert!(harness.query_by_label("—").is_none());
    assert!(harness.query_all_by_label_contains("0.0").count() >= 1);
}

#[test]
fn a_process_missing_from_a_partial_reading_is_unmeasured() {
    let partial = GpuUsage {
        partial: true,
        ..usage(50.0, &[(801, 10.0)])
    };
    assert_eq!(process_gpu(Some(&partial), 801), Some(10.0));
    assert_eq!(process_gpu(Some(&partial), 802), None);
    let complete = usage(50.0, &[(801, 10.0)]);
    assert_eq!(process_gpu(Some(&complete), 802), Some(0.0));
}

#[test]
fn unmeasured_gpu_goes_last_in_both_directions() {
    use std::cmp::Ordering::{Greater, Less};
    for desc in [true, false] {
        assert_eq!(compare_gpu(Some(1.0), None, desc), Less);
        assert_eq!(compare_gpu(None, Some(1.0), desc), Greater);
    }
    assert_eq!(compare_gpu(Some(1.0), Some(2.0), false), Less);
    assert_eq!(compare_gpu(Some(1.0), Some(2.0), true), Greater);
}

/// Presses Tab until the node that reads `label` has the focus; false if a full round of the
/// focusable widgets of the window never reaches it.
fn tab_to(harness: &mut Harness<'static, App>, label: &str) -> bool {
    for _ in 0..120 {
        harness.key_press(egui::Key::Tab);
        harness.run_steps(2);
        if harness
            .query_all_by_label_contains(label)
            .any(|node| node.is_focused())
        {
            return true;
        }
    }
    false
}

#[test]
fn truncated_cell_shows_its_tooltip_on_keyboard_focus() {
    let mut harness = common::harness(seven_users_app());
    harness.run();
    assert!(tab_to(
        &mut harness,
        "user0, user1, user2, user3, user4, user5"
    ));
    assert!(harness.query_all_by_label_contains("7 User").count() >= 1);
}

#[test]
fn a_cell_that_shows_everything_is_not_a_tab_stop() {
    let mut harness = grouped_harness("");
    assert!(!tab_to(&mut harness, "822, 823"));
}

#[test]
fn group_cells_are_built_once_per_snapshot() {
    let procs = three_workers();
    let mut cache = GroupCells::default();
    let first = group_programs_cached(&procs, "", 10.0, &mut cache);
    let again = group_programs_cached(&procs, "work", 10.0, &mut cache);
    assert!(std::sync::Arc::ptr_eq(&first[0].pids, &again[0].pids));
    assert!(std::sync::Arc::ptr_eq(&first[0].users, &again[0].users));
    let next = group_programs_cached(&procs, "", 11.0, &mut cache);
    assert!(!std::sync::Arc::ptr_eq(&first[0].pids, &next[0].pids));
    assert_eq!(first[0].pids.shown, next[0].pids.shown);
}

/// Counts the reads and answers with the PID itself.
struct Counting(std::sync::Arc<std::sync::atomic::AtomicUsize>);

impl PriorityProvider for Counting {
    fn priority(&self, pid: u32) -> Option<i32> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Some(pid as i32)
    }
}

#[test]
fn priority_reads_of_a_frame_are_capped_and_old_values_stay_visible() {
    use std::sync::atomic::Ordering::SeqCst;
    let reads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut cache = PriorityCache::new(Box::new(Counting(reads.clone())));
    let t0 = std::time::Instant::now();
    let mut budget = 24;
    let known = (0..100)
        .filter(|pid| cache.get_within(*pid, t0, &mut budget).is_some())
        .count();
    assert_eq!((reads.load(SeqCst), known), (24, 24));
    // Next frame: the 24 are fresh, the budget reads 24 more.
    let mut budget = 24;
    for pid in 0..100 {
        cache.get_within(pid, t0, &mut budget);
    }
    assert_eq!(reads.load(SeqCst), 48);
    // Much later everything is stale, but with no budget left the old value is still shown.
    let later = t0 + std::time::Duration::from_secs(30);
    let mut none = 0;
    assert_eq!(cache.get_within(3, later, &mut none), Some(3));
    assert_eq!(reads.load(SeqCst), 48);
}

#[test]
fn gauge_without_a_source_has_no_level_icon_and_says_not_measured() {
    use kernelpulse::ui::theme::Level;
    let mut harness = common::harness(common::test_app(None));
    harness.run();
    harness.get_by_label("GPU: not measured");
    assert!(
        harness
            .query_by_label(&format!("{} —", Level::Ok.icon()))
            .is_none(),
        "the green icon would say all is well"
    );
}

/// Two programs with seven users each: both group cells are cut.
fn two_cut_groups_app() -> App {
    let app = common::test_app(None);
    {
        let mut shared = app.collector.shared.lock().expect("shared state");
        let template = shared.snapshot.processes[0].clone();
        shared.snapshot.processes = ["aaa", "bbb"]
            .iter()
            .enumerate()
            .flat_map(|(g, name)| {
                let template = template.clone();
                (0..7).map(move |i| ProcInfo {
                    pid: 7000 + (g as u32) * 100 + i,
                    name: (*name).to_string(),
                    user: Some(format!("user{i}")),
                    ..template.clone()
                })
            })
            .collect();
    }
    let mut app = app;
    app.group_by_program = true;
    app.sort = SortKey::Name;
    app.sort_desc = false;
    app
}

#[test]
fn a_new_sort_does_not_carry_the_hover_delay_to_another_group() {
    let mut harness = common::harness(two_cut_groups_app());
    harness.run();
    let pos = harness
        .query_all_by_label("user0, user1, user2, user3, user4, …")
        .next()
        .expect("a cut cell")
        .rect()
        .center();
    harness.hover_at(pos);
    harness.run_steps(3); // 0.75 s on "aaa"
    harness.state_mut().sort_desc = true; // "bbb" now sits under the pointer
    harness.run_steps(2); // 1.25 s since the first hover, 0.5 s on "bbb"
    assert!(harness.query_by_label_contains("7 User").is_none());
    harness.run_steps(8);
    harness.get_by_label_contains("7 User");
}
