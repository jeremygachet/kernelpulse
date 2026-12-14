//! Retention policy of the persistent history: how long raw samples, minute and hour roll-ups,
//! events and anomalies are kept, and the size ceiling of the database.
//!
//! System measures and per-process measures have separate durations.

use serde::{Deserialize, Serialize};

/// Shortest and longest duration (hours or days) of any tier, the range of the interface.
const MIN_DURATION: u32 = 1;
const MAX_DURATION: u32 = 3650;
/// Range of the size ceiling (MB), the range of the interface.
const MIN_DB_MB: u32 = 10;
const MAX_DB_MB: u32 = 100_000;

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
    /// The policy with every value brought back into the range the interface allows, so that a
    /// hand-edited or damaged `settings.json` cannot make the maintenance wipe the history
    /// (zero days, zero ceiling) or overflow a computation.
    pub fn clamped(self) -> Self {
        let tiers = |t: Tiers| Tiers {
            raw_hours: t.raw_hours.clamp(MIN_DURATION, MAX_DURATION),
            minute_days: t.minute_days.clamp(MIN_DURATION, MAX_DURATION),
            hour_days: t.hour_days.clamp(MIN_DURATION, MAX_DURATION),
        };
        Self {
            system: tiers(self.system),
            process: tiers(self.process),
            events_days: self.events_days.clamp(MIN_DURATION, MAX_DURATION),
            anomalies_days: self.anomalies_days.clamp(MIN_DURATION, MAX_DURATION),
            max_db_mb: self.max_db_mb.clamp(MIN_DB_MB, MAX_DB_MB),
        }
    }

    /// Values of a preset. `Custom` has no values of its own: it returns the Standard values as a
    /// starting point for the user to edit.
    pub fn preset(preset: Preset) -> Self {
        let tiers = |raw_hours, minute_days, hour_days| Tiers {
            raw_hours,
            minute_days,
            hour_days,
        };
        match preset {
            Preset::Light => Self {
                system: tiers(6, 7, 30),
                process: tiers(2, 3, 14),
                events_days: 14,
                anomalies_days: 30,
                max_db_mb: 100,
            },
            Preset::Standard | Preset::Custom => Self {
                system: tiers(24, 30, 365),
                process: tiers(6, 14, 90),
                events_days: 30,
                anomalies_days: 90,
                max_db_mb: 300,
            },
            Preset::LongTerm => Self {
                system: tiers(48, 90, 730),
                process: tiers(24, 30, 365),
                events_days: 90,
                anomalies_days: 365,
                max_db_mb: 1000,
            },
        }
    }
}

/// Average on-disk size of one system sample row (bytes).
const SYSTEM_ROW_BYTES: f64 = 120.0;
/// Average on-disk size of one per-process row (bytes).
const PROCESS_ROW_BYTES: f64 = 60.0;
/// Average on-disk size of one event or anomaly row (bytes).
const EVENT_ROW_BYTES: f64 = 300.0;
/// Assumed events (and anomalies) recorded per day.
const EVENTS_PER_DAY: f64 = 100.0;

/// Rough size of the database once every tier of `p` is full: average row size times the number
/// of rows of each tier. The result never decreases when a duration grows.
pub fn estimate_db_bytes(
    p: &RetentionPolicy,
    system_interval_s: f64,
    process_interval_s: f64,
    top_n: usize,
) -> u64 {
    let rows = |t: &Tiers, interval_s: f64| {
        let raw = f64::from(t.raw_hours) * 3600.0 / interval_s.max(1.0);
        let minute = f64::from(t.minute_days) * 1440.0;
        let hour = f64::from(t.hour_days) * 24.0;
        raw + minute + hour
    };
    let system = rows(&p.system, system_interval_s) * SYSTEM_ROW_BYTES;
    let process = rows(&p.process, process_interval_s) * top_n as f64 * PROCESS_ROW_BYTES;
    let events =
        (f64::from(p.events_days) + f64::from(p.anomalies_days)) * EVENTS_PER_DAY * EVENT_ROW_BYTES;
    (system + process + events) as u64
}

/// Database pages one write of the buffer touches whatever its size: leaf pages of the tables and
/// of their indexes, free list, schema counters, each in the WAL and again at the checkpoint.
/// Measured by W6 (after W7): about 600 KB per write on a populated database.
const PAGES_PER_FLUSH: f64 = 150.0;
/// SQLite page size (bytes).
const PAGE_BYTES: f64 = 4096.0;
/// Bytes written per buffered row (the row, its index entries, the WAL and the checkpoint),
/// measured by W6 (after W7).
const WRITTEN_BYTES_PER_ROW: f64 = 400.0;
/// Rows written per process window for each of the `top_n` slots (top by CPU and by memory
/// overlap only partly), measured by W6.
const PROCESS_ROWS_PER_TOP_N: f64 = 1.43;
/// Event and anomaly rows buffered per day in the session the estimate and the write budget are
/// based on: an event-rich one (about 830 rows per 5 minutes, measured by W6). A calm machine
/// has about a sixth of it.
const WRITE_EVENT_ROWS_PER_DAY: f64 = 239_000.0;
/// Bytes one periodic maintenance writes (roll-up, purge, free pages), measured by W6 on the
/// first hourly run of a populated database.
const MAINTENANCE_BYTES: f64 = 3_500_000.0;
/// The periodic maintenance runs at most once an hour (`max(1 h, write delay)`).
const MAINTENANCE_MIN_EVERY_SECS: f64 = 3_600.0;

/// Rough bytes written to disk per day by the collector, as measured by W6 on an event-rich
/// session: a fixed cost per write of the buffer, a cost per buffered row, and the hourly
/// maintenance. The longer the delay between two writes, the fewer writes (and maintenance
/// runs) per day: the result never increases when `flush_secs` grows. Calibrated on
/// `docs/perf/2026-lot1b-writes.md`; a calm machine writes about half as much. The model does
/// not depend on the tiers, hence the unused policy.
pub fn estimate_write_bytes_per_day(
    _policy: &RetentionPolicy,
    flush_secs: u32,
    system_interval_s: f64,
    process_interval_s: f64,
    top_n: usize,
) -> u64 {
    const DAY_S: f64 = 86_400.0;
    let delay = f64::from(flush_secs.max(1));
    let rows = DAY_S / system_interval_s.max(1.0)
        + DAY_S / process_interval_s.max(1.0) * top_n as f64 * PROCESS_ROWS_PER_TOP_N
        + WRITE_EVENT_ROWS_PER_DAY;
    let flushes = DAY_S / delay;
    let maintenance = DAY_S / delay.max(MAINTENANCE_MIN_EVERY_SECS);
    (rows * WRITTEN_BYTES_PER_ROW
        + flushes * PAGES_PER_FLUSH * PAGE_BYTES
        + maintenance * MAINTENANCE_BYTES) as u64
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
    /// Written bytes per day measured by W6 (after W7) on the event-rich session at each write
    /// delay, steady state: flushes plus the hourly maintenance plus the rest. See
    /// `docs/perf/2026-lot1b-writes.md`, "Results, event-rich session".
    const MEASURED_MB_PER_DAY: [(u32, f64); 3] = [(30, 1_985.0), (300, 410.0), (900, 358.0)];

    #[test]
    fn estimate_matches_measurement_within_30_percent() {
        let p = RetentionPolicy::default();
        for (flush_secs, measured_mb) in MEASURED_MB_PER_DAY {
            let estimate_mb =
                estimate_write_bytes_per_day(&p, flush_secs, 10.0, 30.0, 30) as f64 / 1e6;
            let ratio = estimate_mb / measured_mb;
            assert!(
                (0.7..=1.3).contains(&ratio),
                "{flush_secs} s: estimated {estimate_mb:.0} MB/day against {measured_mb:.0} measured (ratio {ratio:.2})"
            );
        }
    }
}
