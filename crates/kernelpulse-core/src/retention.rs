//! Retention policy of the persistent history: how long raw samples, minute and hour roll-ups,
//! events and anomalies are kept, and the size ceiling of the database.
//!
//! System measures and per-process measures have separate durations.

use serde::{Deserialize, Serialize};

/// Durations of the three storage tiers of one kind of measure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tiers {
    /// Raw samples are kept this long (hours).
    pub raw_hours: u32,
    /// Per-minute roll-ups are kept this long (days).
    pub minute_days: u32,
    /// Per-hour roll-ups are kept this long (days).
    pub hour_days: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    Light,
    Standard,
    LongTerm,
    /// Values chosen by the user.
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RetentionPolicy {
    pub system: Tiers,
    pub process: Tiers,
    pub events_days: u32,
    pub anomalies_days: u32,
    /// Ceiling of the database file (MB); the oldest data goes first.
    pub max_db_mb: u32,
}

impl RetentionPolicy {
    /// Values of a preset.
    ///
    /// Provisional: Light, LongTerm and Custom return the Standard values until T06 gives them
    /// their own.
    pub fn preset(preset: Preset) -> Self {
        match preset {
            Preset::Standard | Preset::Light | Preset::LongTerm | Preset::Custom => Self {
                system: Tiers {
                    raw_hours: 24,
                    minute_days: 30,
                    hour_days: 365,
                },
                process: Tiers {
                    raw_hours: 6,
                    minute_days: 14,
                    hour_days: 90,
                },
                events_days: 30,
                anomalies_days: 90,
                max_db_mb: 300,
            },
        }
    }
}

impl Default for RetentionPolicy {
    fn default() -> Self {
        Self::preset(Preset::Standard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(raw_hours: u32, minute_days: u32, hour_days: u32) -> Tiers {
        Tiers {
            raw_hours,
            minute_days,
            hour_days,
        }
    }

    #[test]
    fn presets_have_exact_values() {
        let light = RetentionPolicy::preset(Preset::Light);
        assert_eq!(light.system, t(6, 7, 30));
        assert_eq!(light.process, t(2, 3, 14));
        assert_eq!(
            (light.events_days, light.anomalies_days, light.max_db_mb),
            (14, 30, 100)
        );
        let std = RetentionPolicy::preset(Preset::Standard);
        assert_eq!(std.system, t(24, 30, 365));
        assert_eq!(std.process, t(6, 14, 90));
        assert_eq!(
            (std.events_days, std.anomalies_days, std.max_db_mb),
            (30, 90, 300)
        );
        let long = RetentionPolicy::preset(Preset::LongTerm);
        assert_eq!(long.system, t(48, 90, 730));
        assert_eq!(long.process, t(24, 30, 365));
        assert_eq!(
            (long.events_days, long.anomalies_days, long.max_db_mb),
            (90, 365, 1000)
        );
    }

    #[test]
    fn estimate_is_monotonic() {
        let base = RetentionPolicy::preset(Preset::Standard);
        let e0 = estimate_db_bytes(&base, 10.0, 30.0, 30);
        let bumps: [fn(&mut RetentionPolicy); 10] = [
            |p| p.system.raw_hours += 1,
            |p| p.system.minute_days += 1,
            |p| p.system.hour_days += 1,
            |p| p.process.raw_hours += 1,
            |p| p.process.minute_days += 1,
            |p| p.process.hour_days += 1,
            |p| p.events_days += 1,
            |p| p.anomalies_days += 1,
            |p| p.system.raw_hours += 100,
            |p| p.process.hour_days += 100,
        ];
        for bump in bumps {
            let mut p = base.clone();
            bump(&mut p);
            assert!(estimate_db_bytes(&p, 10.0, 30.0, 30) >= e0);
        }
    }

    #[test]
    fn estimate_standard_order_of_magnitude() {
        let p = RetentionPolicy::preset(Preset::Standard);
        let b = estimate_db_bytes(&p, 10.0, 30.0, 30);
        assert!((20_000_000..=300_000_000).contains(&b), "{b}");
    }

    #[test]
    fn custom_preset_returns_current_values() {
        assert_eq!(
            RetentionPolicy::preset(Preset::Custom),
            RetentionPolicy::default()
        );
    }
}
