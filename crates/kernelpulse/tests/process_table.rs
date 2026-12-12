//! Process table: configurable columns and the state remembered between launches.

mod common;

use std::collections::HashMap;

use eframe::Storage as _;
use egui_kittest::kittest::Queryable;
use kernelpulse::ui::columns::{ColumnConfig, ColumnId};
use kernelpulse::ui::{SortKey, Tab};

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
