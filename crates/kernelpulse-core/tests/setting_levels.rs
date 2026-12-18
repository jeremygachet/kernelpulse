//! The simple choices of the settings screen: "Responsiveness" and "Sensitivity".

use kernelpulse_core::config::{
    Responsiveness, Sensitivity, Settings, Thresholds, threshold_range as range,
};

const MIB: f64 = 1024.0 * 1024.0;

#[test]
fn responsiveness_levels_have_their_values() {
    for (level, refresh_ms, persist_every, window) in [
        (Responsiveness::Economy, 3000, 30.0, 300.0),
        (Responsiveness::Balanced, 1000, 10.0, 600.0),
        (Responsiveness::Responsive, 500, 5.0, 1200.0),
    ] {
        let mut s = Settings::default();
        level.apply_to(&mut s);
        assert_eq!(
            (s.refresh_ms, s.persist_every_secs, s.memory_window_secs),
            (refresh_ms, persist_every, window),
            "{level:?}"
        );
        assert_eq!(Responsiveness::of(&s), level);
        // Nothing else changes, and the file accepts the values as they are.
        assert_eq!(s.persist_top_n, Settings::default().persist_top_n);
        assert_eq!(s.clone().clamped(), s, "{level:?}");
    }
    assert_eq!(
        Responsiveness::of(&Settings::default()),
        Responsiveness::Balanced
    );
}

#[test]
fn any_other_responsiveness_is_custom_and_custom_changes_nothing() {
    let mut s = Settings {
        refresh_ms: 2000,
        ..Settings::default()
    };
    assert_eq!(Responsiveness::of(&s), Responsiveness::Custom);
    let before = s.clone();
    Responsiveness::Custom.apply_to(&mut s);
    assert_eq!(s, before);
}

#[test]
fn normal_sensitivity_is_the_default_thresholds() {
    assert_eq!(
        Sensitivity::Normal.thresholds(),
        Some(Thresholds::default())
    );
    assert_eq!(Sensitivity::Custom.thresholds(), None);
}

#[test]
fn sensitivity_levels_have_their_values() {
    assert_eq!(
        Sensitivity::Low.thresholds().unwrap(),
        Thresholds {
            cpu_sustained_pct: 135.0,
            cpu_sustained_secs: 60.0,
            mem_share_warn: 0.35,
            mem_share_crit: 0.60,
            leak_window_secs: 600.0,
            leak_min_bytes_per_min: 3.0 * MIB,
            io_bps: 75.0 * MIB,
            io_sustained_secs: 60.0,
            stuck_secs: 30.0,
            crash_loop_count: 8,
            crash_loop_window_secs: 120.0,
            max_children: 300,
        }
    );
    assert_eq!(
        Sensitivity::High.thresholds().unwrap(),
        Thresholds {
            cpu_sustained_pct: 63.0,
            cpu_sustained_secs: 15.0,
            mem_share_warn: 0.15,
            mem_share_crit: 0.40,
            leak_window_secs: 150.0,
            leak_min_bytes_per_min: (1.4 * MIB).round(),
            io_bps: (35.0 * MIB).round(),
            io_sustained_secs: 15.0,
            stuck_secs: 7.5,
            crash_loop_count: 4,
            crash_loop_window_secs: 120.0,
            max_children: 140,
        }
    );
}

/// A lower sensitivity never reports what a higher one lets through: every threshold grows from
/// High to Low, and the window that counts the crashes does not.
#[test]
fn a_lower_sensitivity_never_reports_more() {
    let levels = [Sensitivity::High, Sensitivity::Normal, Sensitivity::Low]
        .map(|level| level.thresholds().unwrap());
    for pair in levels.windows(2) {
        let (more, less) = (&pair[0], &pair[1]);
        assert!(more.cpu_sustained_pct < less.cpu_sustained_pct);
        assert!(more.cpu_sustained_secs < less.cpu_sustained_secs);
        assert!(more.mem_share_warn < less.mem_share_warn);
        assert!(more.mem_share_crit < less.mem_share_crit);
        assert!(more.leak_window_secs < less.leak_window_secs);
        assert!(more.leak_min_bytes_per_min < less.leak_min_bytes_per_min);
        assert!(more.io_bps < less.io_bps);
        assert!(more.io_sustained_secs < less.io_sustained_secs);
        assert!(more.stuck_secs < less.stuck_secs);
        assert!(more.crash_loop_count < less.crash_loop_count);
        assert!(more.crash_loop_window_secs >= less.crash_loop_window_secs);
        assert!(more.max_children < less.max_children);
    }
}

#[test]
fn sensitivity_levels_stay_in_the_ranges_of_the_screen() {
    for level in [Sensitivity::Low, Sensitivity::Normal, Sensitivity::High] {
        let t = level.thresholds().unwrap();
        assert!(range::CPU_PCT.contains(&t.cpu_sustained_pct), "{t:?}");
        assert!(
            range::SUSTAINED_SECS.contains(&t.cpu_sustained_secs),
            "{t:?}"
        );
        assert!(range::MEM_SHARE_WARN.contains(&t.mem_share_warn), "{t:?}");
        assert!(range::MEM_SHARE_CRIT.contains(&t.mem_share_crit), "{t:?}");
        assert!(
            range::LEAK_WINDOW_SECS.contains(&t.leak_window_secs),
            "{t:?}"
        );
        assert!(
            range::LEAK_BYTES_PER_MIN.contains(&t.leak_min_bytes_per_min),
            "{t:?}"
        );
        assert!(range::IO_BPS.contains(&t.io_bps), "{t:?}");
        assert!(
            range::SUSTAINED_SECS.contains(&t.io_sustained_secs),
            "{t:?}"
        );
        assert!(range::STUCK_SECS.contains(&t.stuck_secs), "{t:?}");
        assert!(
            range::CRASH_LOOP_COUNT.contains(&t.crash_loop_count),
            "{t:?}"
        );
        assert!(
            range::CRASH_LOOP_WINDOW_SECS.contains(&t.crash_loop_window_secs),
            "{t:?}"
        );
        assert!(range::MAX_CHILDREN.contains(&t.max_children), "{t:?}");
    }
}

/// The level is recognised after a restart: the values survive the settings file exactly.
#[test]
fn sensitivity_survives_the_settings_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    for level in [Sensitivity::Low, Sensitivity::Normal, Sensitivity::High] {
        let s = Settings {
            thresholds: level.thresholds().unwrap(),
            ..Settings::default()
        };
        s.save_to(&path).unwrap();
        let loaded = Settings::load_from(&path);
        assert_eq!(Sensitivity::of(&loaded.thresholds), level);
    }
    let custom = Thresholds {
        stuck_secs: 16.0,
        ..Thresholds::default()
    };
    assert_eq!(Sensitivity::of(&custom), Sensitivity::Custom);
}
