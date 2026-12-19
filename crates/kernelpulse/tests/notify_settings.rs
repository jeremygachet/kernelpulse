//! Notification settings (N5): the level presets, the per-kind toggles, the snooze, the master
//! switch and its warning, the permanent helper and the help topic of the section.
//!
//! What the collector does with these settings (which anomaly notifies, how the snooze expires,
//! how a reload applies) is tested in `kernelpulse-collector` (`notify.rs`): this crate has no
//! dependency on the collector.

mod common;

use std::sync::Mutex;

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use egui_kittest::{Harness, SnapshotOptions};
use kernelpulse::i18n;
use kernelpulse::ui::help::{HelpTopic, SettingsTopic};
use kernelpulse::ui::{App, Tab};
use kernelpulse_core::analyzer::AnomalyKind;
use kernelpulse_core::config::{
    MAX_SNOOZE_SECS, NotificationPolicy, NotifyPreset, Settings, ThemePref, UiMode,
};
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::now_ts;

/// Every snapshot builds its own wgpu device: the rendering is serialised (see `ui_snapshots`).
static RENDER_LOCK: Mutex<()> = Mutex::new(());

fn app_with(settings: Settings) -> App {
    let mut app = App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path());
    app.tab = Tab::Settings;
    app
}

fn settings(lang: Lang, mode: UiMode) -> Settings {
    let mut s = common::test_settings(None);
    s.language = Some(lang);
    s.ui_mode = Some(mode);
    s
}

fn title(lang: Lang) -> &'static str {
    if lang == Lang::Fr {
        "Notifications de bureau"
    } else {
        "Desktop notifications"
    }
}

/// The Settings tab scrolled to the notifications section.
fn open(app: App, lang: Lang) -> Harness<'static, App> {
    let mut harness = common::harness(app);
    harness.run();
    harness.get_by_label(title(lang)).scroll_to_me();
    harness.run();
    harness
}

fn text(lang: Lang, key: &str) -> &'static str {
    i18n::lookup(lang, key).unwrap_or_else(|| panic!("{lang:?}: missing catalog key {key}"))
}

fn draft(h: &Harness<'static, App>) -> Settings {
    h.state().settings_draft.clone()
}

#[test]
fn equilibre_preset_is_the_default() {
    let s = Settings::default();
    assert_eq!(s.notification_policy.preset, NotifyPreset::Balanced);
    assert!(s.notification_policy.muted_kinds.is_empty());
    assert!(s.notifications);
    assert_eq!(s.notifications_snoozed_until, None);
    // And the screen offers the three levels, the balanced one being the one in the draft.
    let mut h = open(app_with(settings(Lang::En, UiMode::Simple)), Lang::En);
    for label in ["Silent level", "Balanced level", "Detailed level"] {
        h.get_by_label(label);
    }
    assert_eq!(draft(&h).notification_policy.preset, NotifyPreset::Balanced);
    h.get_by_label("Silent level").click();
    h.run();
    assert_eq!(draft(&h).notification_policy.preset, NotifyPreset::Silent);
    h.get_by_label("Detailed level").click();
    h.run();
    assert_eq!(draft(&h).notification_policy.preset, NotifyPreset::Detailed);
}

#[test]
fn per_kind_toggle_disables_a_kind() {
    let mut h = open(app_with(settings(Lang::En, UiMode::Advanced)), Lang::En);
    let label = text(Lang::En, AnomalyKind::MemoryLeak.label_key());
    h.get_by_role_and_label(Role::CheckBox, label).click();
    h.run();
    assert_eq!(
        draft(&h).notification_policy.muted_kinds,
        vec![AnomalyKind::MemoryLeak]
    );
    // A second click turns it back on.
    h.get_by_role_and_label(Role::CheckBox, label).click();
    h.run();
    assert!(draft(&h).notification_policy.muted_kinds.is_empty());
    // An impersonation cannot be switched off: it has no toggle.
    let impersonation = text(Lang::En, AnomalyKind::Impersonation.label_key());
    assert!(
        h.query_by_role_and_label(Role::CheckBox, impersonation)
            .is_none()
    );
}

#[test]
fn per_kind_toggles_are_advanced_only() {
    let h = open(app_with(settings(Lang::En, UiMode::Simple)), Lang::En);
    let label = text(Lang::En, AnomalyKind::MemoryLeak.label_key());
    assert!(h.query_by_role_and_label(Role::CheckBox, label).is_none());
    // They are folded, not missing.
    h.get_by_label("Advanced settings: Desktop notifications");
}

#[test]
fn snooze_one_hour_sets_a_deadline() {
    let mut h = open(app_with(settings(Lang::En, UiMode::Simple)), Lang::En);
    let before = now_ts();
    h.get_by_label_contains("Snooze for 1 hour").click();
    h.run();
    let after = now_ts();
    let until = draft(&h)
        .notifications_snoozed_until
        .expect("a deadline in the draft");
    assert!(
        (before + 3600.0..=after + 3600.0).contains(&until),
        "{until} is not one hour from now"
    );
    // A snooze takes effect at once: the live settings carry it.
    let live = h.state().settings.read().unwrap().clone();
    assert_eq!(live.notifications_snoozed_until, Some(until));
    // The screen says until when, and offers to resume.
    h.get_by_label_contains("Snoozed until");
    h.get_by_label_contains("Resume notifications").click();
    h.run();
    assert_eq!(draft(&h).notifications_snoozed_until, None);
    assert_eq!(
        h.state()
            .settings
            .read()
            .unwrap()
            .notifications_snoozed_until,
        None
    );
}

#[test]
fn snooze_until_tomorrow_is_within_a_day_and_a_bit() {
    let mut h = open(app_with(settings(Lang::En, UiMode::Simple)), Lang::En);
    let before = now_ts();
    h.get_by_label_contains("Snooze until tomorrow").click();
    h.run();
    let until = draft(&h).notifications_snoozed_until.expect("a deadline");
    // The next local midnight: more than a moment away, at most a day and an hour (a day with a
    // clock change is 25 hours long), and never beyond the cap the collector applies.
    assert!(until > before + 1.0, "{until}");
    assert!(until <= before + 25.0 * 3600.0 + 5.0, "{until}");
    assert!(until - before <= MAX_SNOOZE_SECS);
}

#[test]
fn old_settings_with_only_the_notifications_bool_load() {
    // The screen of a file that holds only the old boolean.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    std::fs::write(&path, r#"{"notifications": true, "language": "En"}"#).unwrap();
    let mut s = Settings::load_from(&path);
    s.ui_mode = Some(UiMode::Simple);
    s.not_antivirus_notice_seen = true;
    let h = open(app_with(s), Lang::En);
    h.get_by_role_and_label(Role::CheckBox, "Show desktop notifications");
    assert_eq!(draft(&h).notification_policy.preset, NotifyPreset::Balanced);
}

#[test]
fn master_off_warns_that_impersonation_alerts_stop() {
    for lang in [Lang::En, Lang::Fr] {
        let warning = text(lang, "settings.notify_off_warning");
        assert!(
            warning.to_lowercase().contains(if lang == Lang::Fr {
                "usurpation"
            } else {
                "impersonation"
            }),
            "{lang:?}: {warning}"
        );
        let mut s = settings(lang, UiMode::Simple);
        s.notifications = true;
        let mut h = open(app_with(s), lang);
        assert_eq!(
            h.query_all_by_label_contains(warning).count(),
            0,
            "{lang:?}: no warning while the switch is on"
        );
        let switch = text(lang, "settings.notify_master");
        h.get_by_role_and_label(Role::CheckBox, switch).click();
        h.run();
        assert!(!draft(&h).notifications);
        assert_eq!(
            h.query_all_by_label_contains(warning).count(),
            1,
            "{lang:?}: the warning shows once the switch is off"
        );
    }
}

#[test]
fn helper_text_is_permanent_fr_en() {
    for lang in [Lang::En, Lang::Fr] {
        let helper = text(lang, SettingsTopic::Notifications.helper_key());
        assert!(!helper.trim().is_empty());
        let h = open(app_with(settings(lang, UiMode::Simple)), lang);
        assert!(
            h.query_all_by_label_contains(helper).count() >= 1,
            "{lang:?}: the helper is not shown under its section"
        );
        // The preset descriptions and the snooze note are permanent too.
        for key in [
            "settings.notify_snooze_note",
            "settings.notify_preset.balanced.desc",
        ] {
            let t = text(lang, key);
            assert!(
                h.query_all_by_label_contains(t).count() >= 1,
                "{lang:?}: {key}"
            );
        }
    }
    assert_ne!(
        text(Lang::En, SettingsTopic::Notifications.helper_key()),
        text(Lang::Fr, SettingsTopic::Notifications.helper_key())
    );
}

#[test]
fn notification_section_has_help_topics() {
    assert!(SettingsTopic::ALL.contains(&SettingsTopic::Notifications));
    assert!(HelpTopic::all().contains(&HelpTopic::Settings(SettingsTopic::Notifications)));
    let keys = SettingsTopic::Notifications.keys();
    for lang in [Lang::En, Lang::Fr] {
        for key in [keys.title, keys.body] {
            assert!(!text(lang, key).trim().is_empty(), "{lang:?}: {key}");
        }
        let body = text(lang, keys.body).to_lowercase();
        // The help says the master switch also stops the security alerts, and that the snooze
        // does not hold them.
        assert!(
            body.contains(if lang == Lang::Fr {
                "usurpation"
            } else {
                "impersonation"
            }),
            "{lang:?}: {body}"
        );
        assert!(
            body.contains("antivirus"),
            "{lang:?}: it must remind that KernelPulse is not an antivirus"
        );
        // And its "?" icon is on the screen.
        let h = open(app_with(settings(lang, UiMode::Simple)), lang);
        let icon = format!(
            "{} {}",
            if lang == Lang::Fr { "Aide :" } else { "Help:" },
            text(lang, keys.title)
        );
        h.get_by_role_and_label(Role::Button, &icon);
    }
}

#[test]
fn restoring_another_part_keeps_the_notification_settings() {
    let mut s = settings(Lang::En, UiMode::Simple);
    s.notification_policy = NotificationPolicy {
        preset: NotifyPreset::Silent,
        muted_kinds: vec![AnomalyKind::Zombie],
    };
    s.notifications_snoozed_until = Some(now_ts() + 600.0);
    let expected = (s.notification_policy.clone(), s.notifications_snoozed_until);
    s.refresh_ms = 4_000;
    let mut h = common::harness(app_with(s));
    h.run();
    h.get_by_label("Restore the default values: Collection")
        .click();
    h.run();
    let live = h.state().settings.read().unwrap().clone();
    assert_eq!(live.refresh_ms, 1_000, "nothing was reset");
    assert_eq!(
        (live.notification_policy, live.notifications_snoozed_until),
        expected
    );
}

/// The level and the kinds go back to their defaults; a pause in progress is not a preference.
#[test]
fn restoring_the_notifications_keeps_the_pause() {
    let mut s = settings(Lang::En, UiMode::Simple);
    s.notifications = false;
    s.notification_policy = NotificationPolicy {
        preset: NotifyPreset::Silent,
        muted_kinds: vec![AnomalyKind::Zombie],
    };
    let until = Some(now_ts() + 600.0);
    s.notifications_snoozed_until = until;
    let mut h = open(app_with(s), Lang::En);
    let reset = "Restore the default values: Desktop notifications";
    h.get_by_label(reset).scroll_to_me();
    h.run();
    h.get_by_label(reset).click();
    h.run();
    let live = h.state().settings.read().unwrap().clone();
    assert!(live.notifications);
    assert_eq!(live.notification_policy, NotificationPolicy::default());
    assert_eq!(live.notifications_snoozed_until, until);
}

// ---------------------------------------------------------------------------------------------
// Reference captures

fn capture(name: &str, theme: ThemePref) {
    let _render = RENDER_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut s = settings(Lang::En, UiMode::Advanced);
    s.theme = theme;
    let mut harness = open(app_with(s), Lang::En);
    let options = SnapshotOptions::new().output_path(common::snapshot_dir());
    harness.snapshot_options(name, &options);
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn notify_settings_dark() {
    capture("notify_settings_dark", ThemePref::Dark);
}

#[test]
#[cfg_attr(windows, ignore = "Windows reference snapshots are recorded by T26")]
fn notify_settings_light() {
    capture("notify_settings_light", ThemePref::Light);
}
