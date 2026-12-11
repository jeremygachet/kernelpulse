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
