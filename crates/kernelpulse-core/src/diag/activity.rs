//! Owned by T07 (T30 adds its own helpers later).
//!
//! System activity rates (network, disk, swap, context switches), derived from cumulative
//! counters. Working from totals rather than from per-refresh deltas keeps the rates right when
//! a refresh is skipped or delayed.

use std::collections::HashMap;

use crate::model::{DiskRate, NetRate};

/// Cumulative traffic of one network interface (bytes since the counter started).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetCounter {
    pub name: String,
    pub rx_total: u64,
    pub tx_total: u64,
}

/// Cumulative counters read at one instant. The `Option` ones have no source on every platform.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counters {
    pub net: Vec<NetCounter>,
    /// Bytes read from the physical disks.
    pub disk_read_total: u64,
    /// Bytes written to the physical disks.
    pub disk_write_total: u64,
    /// Bytes swapped in.
    pub swap_in_total: Option<u64>,
    /// Bytes swapped out.
    pub swap_out_total: Option<u64>,
    pub ctx_switches_total: Option<u64>,
}

/// Rates between two readings.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Activity {
    pub net: Vec<NetRate>,
    pub disk_io: DiskRate,
    pub swap_in_ps: Option<f64>,
    pub swap_out_ps: Option<f64>,
    pub ctx_switches_ps: Option<f64>,
}

/// Turns successive [`Counters`] into rates. The first reading has nothing to compare with: every
/// rate is then zero (never a bogus spike), and `None` stays `None`.
#[derive(Debug, Default)]
pub struct ActivityTracker {
    prev: Option<(Counters, f64)>,
}

/// Rate of a counter between two readings; a counter that went backwards (reset, wrap) is 0.
fn rate(prev: u64, cur: u64, dt: f64) -> f64 {
    if dt > 0.0 {
        cur.saturating_sub(prev) as f64 / dt
    } else {
        0.0
    }
}

fn opt_rate(prev: Option<u64>, cur: Option<u64>, dt: f64) -> Option<f64> {
    Some(rate(prev.unwrap_or(cur?), cur?, dt))
}

impl ActivityTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a reading taken at `now_mono` (monotonic seconds) and returns the rates since the
    /// previous one.
    pub fn update(&mut self, cur: Counters, now_mono: f64) -> Activity {
        let activity = match &self.prev {
            Some((prev, prev_mono)) => compute(prev, &cur, now_mono - prev_mono),
            // First reading: same shape as a later one, with no elapsed time.
            None => compute(&cur, &cur, 0.0),
        };
        self.prev = Some((cur, now_mono));
        activity
    }
}

fn compute(prev: &Counters, cur: &Counters, dt: f64) -> Activity {
    let before: HashMap<&str, &NetCounter> =
        prev.net.iter().map(|n| (n.name.as_str(), n)).collect();
    let net = cur
        .net
        .iter()
        .map(|n| {
            // An interface that just appeared has no previous value: rate 0.
            let p = before.get(n.name.as_str());
            NetRate {
                name: n.name.clone(),
                rx_bps: rate(p.map_or(n.rx_total, |p| p.rx_total), n.rx_total, dt),
                tx_bps: rate(p.map_or(n.tx_total, |p| p.tx_total), n.tx_total, dt),
            }
        })
        .collect();
    Activity {
        net,
        disk_io: DiskRate {
            read_bps: rate(prev.disk_read_total, cur.disk_read_total, dt),
            write_bps: rate(prev.disk_write_total, cur.disk_write_total, dt),
        },
        swap_in_ps: opt_rate(prev.swap_in_total, cur.swap_in_total, dt),
        swap_out_ps: opt_rate(prev.swap_out_total, cur.swap_out_total, dt),
        ctx_switches_ps: opt_rate(prev.ctx_switches_total, cur.ctx_switches_total, dt),
    }
}
