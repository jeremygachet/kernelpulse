//! Robustness of `settings.json`: one bad field does not reset the others, the file is never
//! left half written, and the retention policy read from it is clamped (CR45, CR52).

use std::path::PathBuf;
use std::time::Duration;

use kernelpulse_core::config::{
    AiHistorySettings, DEFAULT_HISTORY_ROUNDS, MAX_MEMORY_WINDOW_SECS, MAX_PERSIST_EVERY_SECS,
    MAX_PERSIST_PROCESS_SECS, MAX_PERSIST_TOP_N, MAX_TEXT_SCALE, MIN_MEMORY_WINDOW_SECS,
    MIN_PERSIST_EVERY_SECS, MIN_PERSIST_PROCESS_SECS, MIN_PERSIST_TOP_N, MIN_TEXT_SCALE, Settings,
    SettingsFault, SettingsFileReadable, SettingsRead, read_with_retries,
};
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

// F12: the numeric settings are bounded on load, like the retention policy and the refresh
// interval, so that a hand-edited file cannot break the write budget or the memory budget.

fn load_json(json: &str) -> Settings {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    std::fs::write(&path, json).unwrap();
    Settings::load_from(&path)
}

#[test]
fn numeric_settings_below_their_range_are_raised() {
    let s = load_json(
        r#"{"memory_window_secs": 0, "persist_every_secs": -3.0, "persist_process_secs": 0,
            "persist_top_n": 0, "text_scale": 0.0}"#,
    );
    assert_eq!(s.memory_window_secs, MIN_MEMORY_WINDOW_SECS);
    // Zero or negative would write at every cycle and break the write budget.
    assert_eq!(s.persist_every_secs, MIN_PERSIST_EVERY_SECS);
    assert_eq!(s.persist_process_secs, MIN_PERSIST_PROCESS_SECS);
    assert_eq!(s.persist_top_n, MIN_PERSIST_TOP_N);
    assert_eq!(s.text_scale, MIN_TEXT_SCALE);
}

#[test]
fn numeric_settings_above_their_range_are_lowered() {
    let s = load_json(
        r#"{"memory_window_secs": 1e9, "persist_every_secs": 1e12, "persist_process_secs": 999999999,
            "persist_top_n": 100000000, "text_scale": 1e9}"#,
    );
    assert_eq!(s.memory_window_secs, MAX_MEMORY_WINDOW_SECS);
    assert_eq!(s.persist_every_secs, MAX_PERSIST_EVERY_SECS);
    assert_eq!(s.persist_process_secs, MAX_PERSIST_PROCESS_SECS);
    assert_eq!(s.persist_top_n, MAX_PERSIST_TOP_N);
    assert_eq!(s.text_scale, MAX_TEXT_SCALE);
}

#[test]
fn non_finite_numeric_settings_fall_back_to_their_default() {
    let d = Settings::default();
    let s = Settings {
        memory_window_secs: f64::NAN,
        persist_every_secs: f64::INFINITY,
        text_scale: f32::NAN,
        ..Settings::default()
    }
    .clamped();
    assert_eq!(s.memory_window_secs, d.memory_window_secs);
    assert_eq!(s.persist_every_secs, d.persist_every_secs);
    assert_eq!(s.text_scale, d.text_scale);
    let s = Settings {
        text_scale: f32::NEG_INFINITY,
        ..Settings::default()
    }
    .clamped();
    assert_eq!(s.text_scale, d.text_scale);
}

#[test]
fn values_inside_their_range_and_the_defaults_are_kept() {
    let d = Settings::default();
    assert_eq!(d.clone().clamped(), d);
    let s = load_json(
        r#"{"memory_window_secs": 900.5, "persist_every_secs": 2.5, "persist_process_secs": 45,
            "persist_top_n": 50, "text_scale": 1.25}"#,
    );
    assert_eq!(s.memory_window_secs, 900.5);
    assert_eq!(s.persist_every_secs, 2.5);
    assert_eq!(s.persist_process_secs, 45);
    assert_eq!(s.persist_top_n, 50);
    assert_eq!(s.text_scale, 1.25);
}

// ---------------------------------------------------------------------------------------------
// Notification settings (N5)

#[test]
fn old_settings_with_only_the_notifications_bool_load() {
    use kernelpulse_core::config::{NotificationPolicy, NotifyPreset};
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    std::fs::write(&path, r#"{"notifications": false}"#).unwrap();
    let s = Settings::load_from(&path);
    assert!(!s.notifications, "the old boolean is the master switch");
    assert_eq!(s.notification_policy, NotificationPolicy::default());
    assert_eq!(s.notification_policy.preset, NotifyPreset::Balanced);
    assert_eq!(s.notifications_snoozed_until, None);
    assert!(
        !dir.path().join("settings.json.bak").exists(),
        "an old file is not a damaged one"
    );
}

#[test]
fn notification_policy_and_snooze_round_trip() {
    use kernelpulse_core::analyzer::AnomalyKind;
    use kernelpulse_core::config::{NotificationPolicy, NotifyPreset};
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    let s = Settings {
        notification_policy: NotificationPolicy {
            preset: NotifyPreset::Detailed,
            muted_kinds: vec![AnomalyKind::MemoryLeak, AnomalyKind::Zombie],
        },
        notifications_snoozed_until: Some(1_700_003_600.0),
        ..Settings::default()
    };
    s.save_to(&path).unwrap();
    assert_eq!(Settings::load_from(&path), s);
}

#[test]
fn a_damaged_notification_policy_falls_back_without_losing_other_fields() {
    use kernelpulse_core::analyzer::AnomalyKind;
    use kernelpulse_core::config::NotifyPreset;
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    // Unknown preset, a kind that is not a kind, a duplicate, and the impersonation kind: an
    // impersonation alert can never be muted by the file.
    std::fs::write(
        &path,
        r#"{"refresh_ms": 600, "notification_policy": {"preset": "loud",
            "muted_kinds": ["Zombie", "nonsense", "Zombie", "Impersonation", 7]}}"#,
    )
    .unwrap();
    let s = Settings::load_from(&path);
    assert_eq!(s.refresh_ms, 600);
    assert_eq!(s.notification_policy.preset, NotifyPreset::Balanced);
    assert_eq!(s.notification_policy.muted_kinds, vec![AnomalyKind::Zombie]);
    // A policy that is not even an object is dropped, the rest stays.
    std::fs::write(&path, r#"{"refresh_ms": 650, "notification_policy": 3}"#).unwrap();
    let s = Settings::load_from(&path);
    assert_eq!(s.refresh_ms, 650);
    assert_eq!(s.notification_policy, Default::default());
}

#[test]
fn a_snooze_that_is_not_a_finite_number_is_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    std::fs::write(
        &path,
        r#"{"notifications_snoozed_until": "tomorrow", "refresh_ms": 700}"#,
    )
    .unwrap();
    let s = Settings::load_from(&path);
    assert_eq!(s.notifications_snoozed_until, None);
    assert_eq!(s.refresh_ms, 700);
    let s = Settings {
        notifications_snoozed_until: Some(f64::NAN),
        ..Settings::default()
    }
    .clamped();
    assert_eq!(s.notifications_snoozed_until, None);
}

// ---------------------------------------------------------------------------------------------
// A settings file that exists but cannot be trusted is a fault, not the defaults: the retention
// read from it decides what the collector deletes.

fn fault_of(bytes: &[u8]) -> (SettingsRead, PathBuf, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    std::fs::write(&path, bytes).unwrap();
    (Settings::read_from(&path), path, dir)
}

#[test]
fn a_file_that_is_not_json_is_a_fault_that_hides_the_retention() {
    let (read, path, _dir) = fault_of(b"{ this is not json");
    assert_eq!(read.settings, Settings::default());
    let fault = read.fault.expect("the damaged file is reported");
    assert!(fault.retention_unknown());
    assert!(!fault.to_string().is_empty());
    assert_eq!(std::fs::read(path).unwrap(), b"{ this is not json");
}

#[test]
fn a_file_with_invalid_text_is_a_fault_that_hides_the_retention() {
    let bytes = b"{\"refresh_ms\": 500, \"language\": \"\xff\xfe\"}";
    let (read, path, _dir) = fault_of(bytes);
    assert!(read.fault.is_some_and(|f| f.retention_unknown()));
    assert_eq!(std::fs::read(path).unwrap(), bytes);
}

#[test]
fn an_invalid_retention_is_a_fault_that_hides_the_retention() {
    let (read, _path, _dir) =
        fault_of(br#"{"refresh_ms": 500, "retention": {"system": "forever"}}"#);
    assert_eq!(read.settings.refresh_ms, 500, "the other fields are kept");
    assert!(read.fault.is_some_and(|f| f.retention_unknown()));
}

#[test]
fn another_invalid_field_is_a_fault_that_leaves_the_retention_known() {
    let (read, _path, _dir) = fault_of(br#"{"refresh_ms": 500, "theme": "Blue"}"#);
    let fault = read.fault.expect("the invalid field is reported");
    assert!(!fault.retention_unknown());
    assert!(fault.to_string().contains("theme"), "{fault}");
}

#[test]
fn a_missing_or_valid_file_is_no_fault() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    assert_eq!(Settings::read_from(&path).fault, None);
    Settings {
        refresh_ms: 750,
        ..Settings::default()
    }
    .save_to(&path)
    .unwrap();
    let read = Settings::read_from(&path);
    assert_eq!(read.fault, None);
    assert_eq!(read.settings.refresh_ms, 750);
}

/// A file another program holds open without sharing (an antivirus at logon) cannot be read:
/// that is not an absent file.
#[cfg(windows)]
#[test]
fn a_file_locked_by_another_program_is_a_fault() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    Settings::default().save_to(&path).unwrap();
    let _held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    let read = Settings::read_from(&path);
    assert!(read.fault.is_some_and(|f| f.retention_unknown()));
}

#[test]
fn reading_is_tried_again_while_the_retention_is_unknown() {
    let calls = std::cell::Cell::new(0);
    let pauses = std::cell::RefCell::new(Vec::new());
    let read = read_with_retries(
        &|| {
            calls.set(calls.get() + 1);
            if calls.get() < 3 {
                SettingsRead {
                    settings: Settings::default(),
                    fault: Some(SettingsFault::Unreadable("locked".into())),
                }
            } else {
                SettingsRead::default()
            }
        },
        5,
        Duration::from_millis(700),
        &|d| pauses.borrow_mut().push(d),
    );
    assert_eq!(read.fault, None);
    assert_eq!(calls.get(), 3);
    assert_eq!(*pauses.borrow(), vec![Duration::from_millis(700); 2]);
}

#[test]
fn reading_gives_up_after_the_attempts_and_says_why() {
    let calls = std::cell::Cell::new(0);
    let read = read_with_retries(
        &|| {
            calls.set(calls.get() + 1);
            SettingsRead {
                settings: Settings::default(),
                fault: Some(SettingsFault::Damaged("bad".into())),
            }
        },
        4,
        Duration::ZERO,
        &|_| {},
    );
    assert_eq!(calls.get(), 4);
    assert!(read.fault.is_some_and(|f| f.retention_unknown()));
}

#[test]
fn a_fault_that_leaves_the_retention_known_is_not_tried_again() {
    let calls = std::cell::Cell::new(0);
    let read = read_with_retries(
        &|| {
            calls.set(calls.get() + 1);
            SettingsRead {
                settings: Settings::default(),
                fault: Some(SettingsFault::Fields(vec!["theme".into()])),
            }
        },
        4,
        Duration::ZERO,
        &|_| {},
    );
    assert_eq!(calls.get(), 1);
    assert!(read.fault.is_some());
}

#[test]
fn saving_over_a_damaged_file_keeps_it_as_bad() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    let damaged = br#"{"refresh_ms": 500, "retention": {"system": "forever"}}"#;
    std::fs::write(&path, damaged).unwrap();
    Settings::default().save_to(&path).unwrap();
    assert_eq!(
        std::fs::read(dir.path().join("settings.json.bad")).unwrap(),
        damaged
    );
    assert_eq!(Settings::read_from(&path).fault, None);
}

#[test]
fn saving_is_refused_when_the_damaged_file_cannot_be_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    std::fs::write(&path, b"{ this is not json").unwrap();
    // A folder where the copy must go: it cannot be written.
    std::fs::create_dir(dir.path().join("settings.json.bad")).unwrap();
    assert!(Settings::default().save_to(&path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"{ this is not json");
}

#[test]
fn saving_over_a_good_file_leaves_no_bad_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    Settings::default().save_to(&path).unwrap();
    Settings::default().save_to(&path).unwrap();
    assert!(!dir.path().join("settings.json.bad").exists());
}

// A file saved by Notepad or `Set-Content -Encoding UTF8` starts with a byte order mark.

#[test]
fn a_utf8_byte_order_mark_is_not_a_fault() {
    let mut bytes = b"\xEF\xBB\xBF".to_vec();
    bytes.extend_from_slice(br#"{"refresh_ms": 640}"#);
    let (read, path, dir) = fault_of(&bytes);
    assert_eq!(read.fault, None);
    assert_eq!(read.settings.refresh_ms, 640);
    // It is an intact file: saving over it keeps no copy.
    Settings::default().save_to(&path).unwrap();
    assert!(!dir.path().join("settings.json.bad").exists());
}

#[test]
fn a_utf16_file_is_a_fault_that_says_so() {
    type Units = fn(u16) -> [u8; 2];
    let encodings: [([u8; 2], Units); 2] = [
        ([0xFF, 0xFE], u16::to_le_bytes),
        ([0xFE, 0xFF], u16::to_be_bytes),
    ];
    for (mark, units) in encodings {
        let mut bytes = mark.to_vec();
        for unit in r#"{"refresh_ms": 640}"#.encode_utf16() {
            bytes.extend_from_slice(&units(unit));
        }
        let (read, _path, _dir) = fault_of(&bytes);
        let fault = read.fault.expect("a UTF-16 file is not read");
        assert!(fault.retention_unknown());
        assert!(fault.to_string().contains("UTF-16"), "{fault}");
    }
}

/// The settings in memory come from a read that failed (they are the defaults): when the file
/// turned readable before the write, it is the user's, and it is not replaced.
#[test]
fn saving_unread_settings_over_a_file_that_became_readable_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    let mine = Settings {
        refresh_ms: 2_345,
        ..Settings::default()
    };
    mine.save_to(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let error = Settings::default()
        .save_to_replacing_unread(&path)
        .unwrap_err();
    assert!(error.downcast_ref::<SettingsFileReadable>().is_some());
    assert!(
        std::fs::read(&path).unwrap() == bytes,
        "the file is untouched"
    );
    assert!(!dir.path().join("settings.json.bad").exists());
}

#[test]
fn saving_unread_settings_over_a_file_that_is_still_unusable_keeps_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    std::fs::write(&path, b"{ this is not json").unwrap();
    Settings::default().save_to_replacing_unread(&path).unwrap();
    assert_eq!(
        std::fs::read(dir.path().join("settings.json.bad")).unwrap(),
        b"{ this is not json"
    );
    assert_eq!(Settings::read_from(&path).fault, None);
}

#[test]
fn saving_unread_settings_with_no_file_just_writes() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    Settings::default().save_to_replacing_unread(&path).unwrap();
    assert!(path.exists());
    assert!(!dir.path().join("settings.json.bad").exists());
}

/// The first copy is the original damaged file: a later one never takes its place.
#[test]
fn a_kept_copy_is_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    let copy = |name: &str| std::fs::read(dir.path().join(name)).unwrap();
    for n in 0..4 {
        std::fs::write(&path, format!("{{ damaged {n}")).unwrap();
        Settings::default().save_to(&path).unwrap();
    }
    assert_eq!(copy("settings.json.bad"), b"{ damaged 0");
    assert_eq!(copy("settings.json.bad.1"), b"{ damaged 1");
    assert_eq!(copy("settings.json.bad.2"), b"{ damaged 2");
    assert_eq!(copy("settings.json.bad.3"), b"{ damaged 3");
}

#[test]
fn the_same_damaged_content_is_not_kept_twice() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    for _ in 0..3 {
        std::fs::write(&path, b"{ damaged").unwrap();
        Settings::default().save_to(&path).unwrap();
    }
    assert!(dir.path().join("settings.json.bad").exists());
    assert!(!dir.path().join("settings.json.bad.1").exists());
}

#[test]
fn only_a_few_copies_are_kept_and_the_save_still_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    for n in 0..9 {
        std::fs::write(&path, format!("{{ damaged {n}")).unwrap();
        Settings::default().save_to(&path).unwrap();
        assert_eq!(Settings::read_from(&path).fault, None, "save {n}");
    }
    let kept = std::fs::read_dir(dir.path())
        .unwrap()
        .filter(|e| {
            let name = e.as_ref().unwrap().file_name();
            name.to_string_lossy().contains(".bad")
        })
        .count();
    assert_eq!(kept, 5);
}

// ------------------------------------------------------------------------------------ insights

#[test]
fn a_file_without_insights_keeps_them_on() {
    let s = load_json(r#"{"refresh_ms": 600}"#);
    assert_eq!(s.refresh_ms, 600);
    assert!(s.insights.enabled);
    assert!(s.insights.triage);
    assert_eq!(s.insights, Settings::default().insights);
}

#[test]
fn a_partial_insights_object_fills_the_missing_switch() {
    let s = load_json(r#"{"insights": {"triage": false}}"#);
    assert!(s.insights.enabled, "the missing switch keeps its default");
    assert!(!s.insights.triage);
    let s = load_json(r#"{"insights": {"enabled": false}}"#);
    assert!(!s.insights.enabled);
    assert!(s.insights.triage);
}

#[test]
fn insights_are_written_back_with_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    let mut s = Settings::default();
    s.insights.triage = false;
    s.save_to(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("\"insights\""), "{text}");
    assert_eq!(Settings::load_from(&path), s);
    assert!(!Settings::load_from(&path).insights.triage);
}

#[test]
fn both_insights_switches_off_survive_a_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    let mut s = Settings::default();
    s.insights.enabled = false;
    s.insights.triage = false;
    s.save_to(&path).unwrap();
    assert_eq!(Settings::load_from(&path).insights, s.insights);
}

#[test]
fn damaged_insights_fall_back_without_losing_other_fields() {
    let dir = tempfile::tempdir().unwrap();
    let path = settings_path(&dir);
    std::fs::write(&path, r#"{"refresh_ms": 700, "insights": 3}"#).unwrap();
    let read = Settings::read_from(&path);
    assert_eq!(read.settings.refresh_ms, 700);
    assert_eq!(read.settings.insights, Default::default());
    assert!(
        matches!(read.fault, Some(SettingsFault::Fields(ref f)) if f == &["insights".to_string()]),
        "{:?}",
        read.fault
    );
}

// ------------------------------------------------------------------------------- ai history

#[test]
fn a_file_without_ai_history_gets_the_defaults() {
    let s = load_json(r#"{"refresh_ms": 600}"#);
    assert_eq!(s.refresh_ms, 600);
    assert_eq!(s.ai_history, AiHistorySettings::default());
    assert!(s.ai_history.enabled);
    assert_eq!(s.ai_history.rounds(), DEFAULT_HISTORY_ROUNDS);
}

#[test]
fn the_rounds_of_the_history_are_brought_into_one_to_five() {
    let s = load_json(r#"{"ai_history": {"max_rounds": 0}}"#);
    assert_eq!(s.ai_history.rounds(), 1);
    let s = load_json(r#"{"ai_history": {"max_rounds": 99}}"#);
    assert_eq!(s.ai_history.rounds(), 5);
    let s = load_json(r#"{"ai_history": {"max_rounds": 4}}"#);
    assert_eq!(s.ai_history.rounds(), 4);
    let s = load_json(r#"{"ai_history": {"enabled": false}}"#);
    assert!(!s.ai_history.enabled);
    assert_eq!(s.ai_history.rounds(), DEFAULT_HISTORY_ROUNDS);
}

#[test]
fn a_rounds_value_set_by_hand_is_brought_into_range_too() {
    let mut history = AiHistorySettings {
        max_rounds: 99,
        ..Default::default()
    };
    assert_eq!(history.rounds(), 5);
    history.max_rounds = 0;
    assert_eq!(history.rounds(), 1);
}
