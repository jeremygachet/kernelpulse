//! Robustness of `settings.json`: one bad field does not reset the others, the file is never
//! left half written, and the retention policy read from it is clamped (CR45, CR52).

use std::path::PathBuf;

use kernelpulse_core::config::Settings;
use kernelpulse_core::retention::{RetentionPolicy, estimate_db_bytes};

fn settings_path(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().join("settings.json")
}

#[test]
fn one_invalid_field_keeps_the_other_fields() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    std::fs::write(
        &path,
        r#"{"refresh_ms": 500, "notifications": false, "theme": "Blue", "persist_top_n": 12}"#,
    )
    .unwrap();
    let s = Settings::load_from(&path);
    let d = Settings::default();
    assert_eq!(s.refresh_ms, 500);
    assert!(!s.notifications);
    assert_eq!(s.persist_top_n, 12);
    assert_eq!(s.theme, d.theme, "the invalid field alone falls back");
}

#[test]
fn a_partial_retention_object_does_not_reset_everything() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    std::fs::write(
        &path,
        r#"{"refresh_ms": 750, "retention": {"system": {"raw_hours": 3}}}"#,
    )
    .unwrap();
    assert_eq!(Settings::load_from(&path).refresh_ms, 750);
}

#[test]
fn an_unreadable_file_is_kept_as_a_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    std::fs::write(&path, "{ this is not json").unwrap();
    assert_eq!(Settings::load_from(&path), Settings::default());
    let backup = dir.path().join("settings.json.bak");
    assert_eq!(
        std::fs::read_to_string(backup).unwrap(),
        "{ this is not json"
    );
}

#[test]
fn a_dropped_field_leaves_a_backup_of_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    let text = r#"{"refresh_ms": 500, "theme": "Blue"}"#;
    std::fs::write(&path, text).unwrap();
    let _ = Settings::load_from(&path);
    let backup = dir.path().join("settings.json.bak");
    assert_eq!(std::fs::read_to_string(backup).unwrap(), text);
}

#[test]
fn a_missing_file_gives_the_defaults_without_a_backup() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        Settings::load_from(&settings_path(&dir)),
        Settings::default()
    );
    assert!(!dir.path().join("settings.json.bak").exists());
}

#[test]
fn save_then_load_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    let s = Settings {
        refresh_ms: 1234,
        notifications: false,
        ..Settings::default()
    };
    s.save_to(&path).unwrap();
    assert_eq!(Settings::load_from(&path), s);
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(leftovers.len(), 1, "no temporary file stays: {leftovers:?}");
}

#[cfg(unix)]
#[test]
fn save_replaces_the_file_instead_of_truncating_it() {
    // A hard link keeps pointing at the old content only if the file is replaced by a rename:
    // a truncating write would show the new content (or an empty file after a crash).
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    Settings::default().save_to(&path).unwrap();
    let old = std::fs::read_to_string(&path).unwrap();
    let link = dir.path().join("link.json");
    std::fs::hard_link(&path, &link).unwrap();
    let s = Settings {
        refresh_ms: 4321,
        ..Settings::default()
    };
    s.save_to(&path).unwrap();
    assert_eq!(std::fs::read_to_string(&link).unwrap(), old);
    assert_eq!(Settings::load_from(&path).refresh_ms, 4321);
}

#[test]
fn zero_retention_values_are_raised_to_their_minimum() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    std::fs::write(
        &path,
        r#"{"retention": {"max_db_mb": 0, "events_days": 0, "anomalies_days": 0}}"#,
    )
    .unwrap();
    let r = Settings::load_from(&path).retention;
    assert!(r.max_db_mb >= 10, "a zero ceiling would wipe the history");
    assert!(r.events_days >= 1 && r.anomalies_days >= 1);
}

#[test]
fn huge_retention_values_are_capped_and_cannot_overflow() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    std::fs::write(
        &path,
        format!(
            r#"{{"retention": {{"events_days": {m}, "anomalies_days": {m}, "max_db_mb": {m},
                 "system": {{"raw_hours": {m}, "minute_days": {m}, "hour_days": {m}}},
                 "process": {{"raw_hours": {m}, "minute_days": {m}, "hour_days": {m}}}}}}}"#,
            m = u32::MAX
        ),
    )
    .unwrap();
    let r = Settings::load_from(&path).retention;
    assert!(r.events_days <= 3650 && r.anomalies_days <= 3650);
    assert!(r.max_db_mb <= 100_000);
    assert!(r.system.hour_days <= 3650 && r.process.raw_hours <= 3650);
    let _ = estimate_db_bytes(&r, 10.0, 30.0, 30);
}

#[test]
fn estimate_does_not_overflow_on_an_unclamped_policy() {
    let p = RetentionPolicy {
        events_days: u32::MAX,
        anomalies_days: u32::MAX,
        ..RetentionPolicy::default()
    };
    let _ = estimate_db_bytes(&p, 10.0, 30.0, 30);
}

#[test]
fn clamped_leaves_the_presets_untouched() {
    for preset in [
        kernelpulse_core::retention::Preset::Light,
        kernelpulse_core::retention::Preset::Standard,
        kernelpulse_core::retention::Preset::LongTerm,
    ] {
        let p = RetentionPolicy::preset(preset);
        assert_eq!(p.clone().clamped(), p);
    }
}
