//! In-memory write buffer for the collector: rows wait here until the next batched write.
//!
//! Pure data structure: no clock (time is injected as Unix seconds), no file, no I/O. The caps
//! are in internal rows (a per-process row set counts one row per process) and in approximate
//! bytes; past 100 % of a cap the oldest rows are dropped and counted, never silently.
//!
//! Interval origin: `push` carries no clock, so the origin of the interval is the timestamp
//! of the oldest pending row (for an anomaly, its first-detection time).

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::analyzer::Anomaly;
use crate::history::store::persist::ProcessRow;
use crate::model::{ProcEvent, SystemStats};

/// Shortest allowed write interval (s).
pub const MIN_INTERVAL_SECS: f64 = 30.0;
/// Longest allowed write interval (s).
pub const MAX_INTERVAL_SECS: f64 = 3_600.0;

/// One row waiting to be written. Also sent to the interface over IPC (`Response::Pending`):
/// postcard-compatible, so no `skip_serializing_if`, `flatten` or `untagged`.
// The size gap is accepted: rows are short-lived and bounded, and boxing would change the
// constructor the other tasks (W2, W4) build against.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PendingRow {
    System(SystemStats),
    Processes { ts: f64, rows: Vec<ProcessRow> },
    Event(ProcEvent),
    Anomaly(Anomaly),
}

impl PendingRow {
    /// Internal rows this entry stands for (the unit of the row cap).
    pub fn row_count(&self) -> usize {
        match self {
            Self::Processes { rows, .. } => rows.len(),
            _ => 1,
        }
    }

    /// Timestamp of the row (for an anomaly, its first-detection time).
    pub fn ts(&self) -> f64 {
        match self {
            Self::System(s) => s.ts,
            Self::Processes { ts, .. } => *ts,
            Self::Event(e) => e.ts,
            Self::Anomaly(a) => a.since,
        }
    }

    /// False when a value SQLite would bind as NULL (NaN, infinity) is present.
    fn is_finite(&self) -> bool {
        match self {
            Self::System(s) => {
                s.ts.is_finite() && s.cpu_total.is_finite() && s.load.iter().all(|v| v.is_finite())
            }
            Self::Processes { ts, rows } => ts.is_finite() && rows.iter().all(process_row_finite),
            Self::Event(e) => e.ts.is_finite() && e.lifetime.is_finite(),
            Self::Anomaly(a) => a.since.is_finite(),
        }
    }

    fn approx_bytes(&self) -> usize {
        const OVERHEAD: usize = std::mem::size_of::<PendingRow>();
        match self {
            Self::System(s) => {
                OVERHEAD
                    + s.host_name.len()
                    + s.os_name.len()
                    + s.per_core.len() * std::mem::size_of::<f32>()
                    + s.net.len() * 64
                    + s.disks.len() * 64
            }
            Self::Processes { rows, .. } => {
                OVERHEAD + rows.iter().map(process_row_bytes).sum::<usize>()
            }
            Self::Event(e) => OVERHEAD + e.name.len() + e.cmd.len() + e.parent.len(),
            Self::Anomaly(a) => OVERHEAD + a.name.len() + a.message.len(),
        }
    }
}

fn process_row_finite(r: &ProcessRow) -> bool {
    r.cpu.is_finite() && r.read_bps.is_finite() && r.write_bps.is_finite()
}

fn process_row_bytes(r: &ProcessRow) -> usize {
    std::mem::size_of::<ProcessRow>() + r.name.len()
}

/// Rows taken out of the buffer, oldest first, to hand to one write.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Batch {
    pub rows: Vec<PendingRow>,
}

impl Batch {
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Internal rows in the batch (same unit as the buffer cap).
    pub fn row_count(&self) -> usize {
        self.rows.iter().map(PendingRow::row_count).sum()
    }
}

/// What `push` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushOutcome {
    Accepted,
    /// A cap was exceeded: this many internal rows, the oldest, were dropped.
    DroppedOldest(usize),
    /// The row holds a non-finite value (NaN or infinity); it was not stored.
    Rejected,
}

/// Exposed state of the buffer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BufferStatus {
    pub rows: usize,
    pub bytes: usize,
    /// Origin of the current interval: timestamp of the oldest pending row.
    pub since_ts: Option<f64>,
    /// When the next write is due (never earlier than `now_ts`); `None` when empty.
    pub next_flush_ts: Option<f64>,
    pub dropped_total: u64,
}

#[derive(Debug)]
pub struct WriteBuffer {
    queue: VecDeque<PendingRow>,
    interval_secs: f64,
    max_rows: usize,
    max_bytes: usize,
    rows: usize,
    bytes: usize,
    dropped_total: u64,
}

fn clamp_interval(secs: f64) -> f64 {
    if secs.is_nan() {
        MIN_INTERVAL_SECS
    } else {
        secs.clamp(MIN_INTERVAL_SECS, MAX_INTERVAL_SECS)
    }
}

impl WriteBuffer {
    pub fn new(interval_secs: f64, max_rows: usize, max_bytes: usize) -> Self {
        Self {
            queue: VecDeque::new(),
            interval_secs: clamp_interval(interval_secs),
            max_rows: max_rows.max(1),
            max_bytes: max_bytes.max(1),
            rows: 0,
            bytes: 0,
            dropped_total: 0,
        }
    }

    /// Sets the write interval, clamped to 30..=3600 s.
    pub fn set_interval(&mut self, secs: f64) {
        self.interval_secs = clamp_interval(secs);
    }

    pub fn interval_secs(&self) -> f64 {
        self.interval_secs
    }

    /// Sets the caps; a smaller cap drops the oldest rows at once (counted).
    pub fn set_caps(&mut self, max_rows: usize, max_bytes: usize) {
        self.max_rows = max_rows.max(1);
        self.max_bytes = max_bytes.max(1);
        self.enforce_caps();
    }

    pub fn push(&mut self, row: PendingRow) -> PushOutcome {
        if !row.is_finite() {
            self.dropped_total += 1;
            return PushOutcome::Rejected;
        }
        if row.row_count() == 0 {
            return PushOutcome::Accepted;
        }
        self.rows += row.row_count();
        self.bytes += row.approx_bytes();
        self.queue.push_back(row);
        match self.enforce_caps() {
            0 => PushOutcome::Accepted,
            n => PushOutcome::DroppedOldest(n),
        }
    }

    /// True when something is pending and the interval has elapsed since the oldest row.
    pub fn is_due(&self, now_ts: f64) -> bool {
        self.since_ts()
            .is_some_and(|since| now_ts - since >= self.interval_secs)
    }

    /// True from 80 % of either cap: the caller flushes before anything is dropped.
    pub fn is_full(&self) -> bool {
        self.rows.saturating_mul(5) >= self.max_rows.saturating_mul(4)
            || self.bytes.saturating_mul(5) >= self.max_bytes.saturating_mul(4)
    }

    /// Takes every pending row, oldest first; the buffer is empty afterwards.
    pub fn drain(&mut self) -> Batch {
        self.rows = 0;
        self.bytes = 0;
        Batch {
            rows: self.queue.drain(..).collect(),
        }
    }

    /// Puts a batch back in front of what is pending, order kept (failed write). If a cap is
    /// now exceeded, the oldest rows (the front) are dropped and counted.
    pub fn restore(&mut self, batch: Batch) {
        for row in batch.rows.into_iter().rev() {
            self.rows += row.row_count();
            self.bytes += row.approx_bytes();
            self.queue.push_front(row);
        }
        self.enforce_caps();
    }

    pub fn len(&self) -> usize {
        self.rows
    }

    pub fn is_empty(&self) -> bool {
        self.rows == 0
    }

    pub fn approx_bytes(&self) -> usize {
        self.bytes
    }

    pub fn dropped_total(&self) -> u64 {
        self.dropped_total
    }

    /// The pending rows, oldest first, without taking them.
    pub fn iter(&self) -> impl Iterator<Item = &PendingRow> {
        self.queue.iter()
    }

    pub fn status(&self, now_ts: f64) -> BufferStatus {
        let since_ts = self.since_ts();
        BufferStatus {
            rows: self.rows,
            bytes: self.bytes,
            since_ts,
            next_flush_ts: since_ts.map(|s| (s + self.interval_secs).max(now_ts)),
            dropped_total: self.dropped_total,
        }
    }

    fn since_ts(&self) -> Option<f64> {
        self.queue.front().map(PendingRow::ts)
    }

    fn over_cap(&self) -> bool {
        self.rows > self.max_rows || self.bytes > self.max_bytes
    }

    /// Drops the oldest rows until both caps hold; returns the internal rows dropped.
    fn enforce_caps(&mut self) -> usize {
        let mut dropped = 0;
        while self.over_cap() {
            if self.queue.len() > 1 {
                if let Some(old) = self.queue.pop_front() {
                    self.rows -= old.row_count();
                    self.bytes -= old.approx_bytes();
                    dropped += old.row_count();
                }
                continue;
            }
            // One entry is left and it alone exceeds a cap: trim its oldest process rows.
            if let Some(PendingRow::Processes { rows, .. }) = self.queue.front_mut() {
                let mut cut = 0;
                while cut < rows.len()
                    && (self.rows - cut > self.max_rows || self.bytes > self.max_bytes)
                {
                    self.bytes -= process_row_bytes(&rows[cut]);
                    cut += 1;
                }
                rows.drain(..cut);
                self.rows -= cut;
                dropped += cut;
                if rows.is_empty() {
                    self.queue.clear();
                    self.bytes = 0;
                }
            } else if let Some(old) = self.queue.pop_front() {
                self.rows -= old.row_count();
                self.bytes -= old.approx_bytes();
                dropped += old.row_count();
            }
            break;
        }
        self.dropped_total += dropped as u64;
        dropped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyzer::{AnomalyKind, Severity};
    use crate::model::ProcEventKind;
    use proptest::prelude::*;

    fn sys(ts: f64) -> PendingRow {
        PendingRow::System(SystemStats {
            ts,
            ..Default::default()
        })
    }

    fn prow(pid: u32) -> ProcessRow {
        ProcessRow {
            pid,
            name: format!("proc{pid}"),
            cpu: 1.0,
            mem: 1000,
            read_bps: 0.0,
            write_bps: 0.0,
        }
    }

    fn procs(ts: f64, n: u32) -> PendingRow {
        PendingRow::Processes {
            ts,
            rows: (0..n).map(prow).collect(),
        }
    }

    fn event(ts: f64, cmd: &str) -> PendingRow {
        PendingRow::Event(ProcEvent {
            ts,
            pid: 1,
            name: "p".into(),
            kind: ProcEventKind::Started,
            lifetime: 0.0,
            cmd: cmd.into(),
            parent: String::new(),
        })
    }

    fn anomaly(since: f64) -> PendingRow {
        PendingRow::Anomaly(Anomaly {
            pid: 1,
            name: "p".into(),
            kind: AnomalyKind::SustainedCpu,
            severity: Severity::Info,
            message: "m".into(),
            since,
        })
    }

    fn ts_list(b: &Batch) -> Vec<f64> {
        b.rows.iter().map(PendingRow::ts).collect()
    }

    #[test]
    fn empty_buffer_is_never_due() {
        let b = WriteBuffer::new(60.0, 100, 1 << 20);
        assert!(!b.is_due(0.0));
        assert!(!b.is_due(1e12));
        assert!(!b.is_full());
    }

    #[test]
    fn due_only_after_interval() {
        let mut b = WriteBuffer::new(60.0, 100, 1 << 20);
        b.push(sys(1000.0));
        assert!(!b.is_due(1000.0));
        assert!(!b.is_due(1059.9));
        assert!(b.is_due(1060.0));
    }

    #[test]
    fn drain_preserves_order() {
        let mut b = WriteBuffer::new(60.0, 100, 1 << 20);
        b.push(sys(1.0));
        b.push(event(2.0, "a"));
        b.push(procs(3.0, 2));
        b.push(anomaly(4.0));
        let batch = b.drain();
        assert_eq!(ts_list(&batch), vec![1.0, 2.0, 3.0, 4.0]);
        assert!(b.is_empty());
        assert_eq!(b.approx_bytes(), 0);
        assert_eq!(b.len(), 0);
    }

    #[test]
    fn restore_puts_batch_back_in_front_in_order() {
        let mut b = WriteBuffer::new(60.0, 100, 1 << 20);
        b.push(sys(1.0));
        b.push(sys(2.0));
        let batch = b.drain();
        b.push(sys(3.0));
        b.restore(batch);
        assert_eq!(ts_list(&b.drain()), vec![1.0, 2.0, 3.0]);
    }

    #[test]
    fn cap_drops_oldest_and_counts() {
        let mut b = WriteBuffer::new(60.0, 3, 1 << 20);
        for t in 1..=3 {
            assert_eq!(b.push(sys(f64::from(t))), PushOutcome::Accepted);
        }
        assert_eq!(b.push(sys(4.0)), PushOutcome::DroppedOldest(1));
        assert_eq!(b.dropped_total(), 1);
        assert_eq!(b.len(), 3);
        assert_eq!(ts_list(&b.drain()), vec![2.0, 3.0, 4.0]);
    }

    #[test]
    fn cap_by_bytes_drops_oldest() {
        let long = "x".repeat(4096);
        let mut b = WriteBuffer::new(60.0, 1_000_000, 10_000);
        let mut dropped = 0;
        for t in 0..10 {
            if let PushOutcome::DroppedOldest(n) = b.push(event(f64::from(t), &long)) {
                dropped += n;
            }
        }
        assert!(dropped > 0);
        assert!(b.approx_bytes() <= 10_000);
        assert_eq!(b.dropped_total(), dropped as u64);
        let batch = b.drain();
        // The newest event is still there.
        assert_eq!(*ts_list(&batch).last().unwrap(), 9.0);
    }

    #[test]
    fn restore_after_overflow_keeps_newest() {
        let mut b = WriteBuffer::new(60.0, 4, 1 << 20);
        for t in 1..=4 {
            b.push(sys(f64::from(t)));
        }
        let batch = b.drain();
        b.push(sys(5.0));
        b.push(sys(6.0));
        b.restore(batch);
        assert_eq!(b.len(), 4);
        assert_eq!(b.dropped_total(), 2);
        assert_eq!(ts_list(&b.drain()), vec![3.0, 4.0, 5.0, 6.0]);
    }

    proptest! {
        #[test]
        fn memory_stays_bounded_under_flood(
            max_rows in 1usize..200,
            max_bytes in 200usize..20_000,
            ops in proptest::collection::vec((0u8..4, 0u32..50, 0usize..2000), 0..300),
        ) {
            let mut b = WriteBuffer::new(60.0, max_rows, max_bytes);
            for (i, (kind, n, len)) in ops.into_iter().enumerate() {
                let ts = i as f64;
                let row = match kind {
                    0 => sys(ts),
                    1 => procs(ts, n),
                    2 => event(ts, &"c".repeat(len)),
                    _ => anomaly(ts),
                };
                b.push(row);
                prop_assert!(b.len() <= max_rows);
                prop_assert!(b.approx_bytes() <= max_bytes);
            }
        }
    }

    #[test]
    fn interval_is_clamped_30_to_3600() {
        assert_eq!(WriteBuffer::new(1.0, 10, 1000).interval_secs(), 30.0);
        assert_eq!(WriteBuffer::new(1e9, 10, 1000).interval_secs(), 3600.0);
        assert_eq!(WriteBuffer::new(120.0, 10, 1000).interval_secs(), 120.0);
        assert_eq!(WriteBuffer::new(f64::NAN, 10, 1000).interval_secs(), 30.0);
    }

    #[test]
    fn status_reports_rows_since_and_next_flush() {
        let mut b = WriteBuffer::new(60.0, 100, 1 << 20);
        let empty = b.status(10.0);
        assert_eq!(empty.rows, 0);
        assert_eq!(empty.since_ts, None);
        assert_eq!(empty.next_flush_ts, None);
        b.push(sys(100.0));
        b.push(procs(101.0, 3));
        let s = b.status(120.0);
        assert_eq!(s.rows, 4);
        assert_eq!(s.bytes, b.approx_bytes());
        assert_eq!(s.since_ts, Some(100.0));
        assert_eq!(s.next_flush_ts, Some(160.0));
        assert_eq!(s.dropped_total, 0);
        // Overdue: the next flush is now.
        assert_eq!(b.status(500.0).next_flush_ts, Some(500.0));
    }

    #[test]
    fn drain_resets_the_interval_origin() {
        let mut b = WriteBuffer::new(60.0, 100, 1 << 20);
        b.push(sys(100.0));
        assert!(b.is_due(160.0));
        b.drain();
        assert!(!b.is_due(160.0));
        b.push(sys(200.0));
        assert_eq!(b.status(200.0).since_ts, Some(200.0));
        assert!(!b.is_due(230.0));
        assert!(b.is_due(260.0));
    }

    #[test]
    fn five_minutes_of_default_rows_stay_under_100_kib() {
        // 5 min at the default cadence: ~60 system rows, ~6 process write windows of ~40
        // processes would be ~240 rows; use ~350 realistic rows in all.
        let mut b = WriteBuffer::new(300.0, 5_000, 1 << 20);
        for t in 0..60 {
            b.push(sys(f64::from(t)));
        }
        for t in 0..5 {
            b.push(procs(f64::from(t), 50));
        }
        for t in 0..40 {
            b.push(event(f64::from(t), "/usr/bin/some-program --flag value"));
        }
        assert!(b.len() >= 350);
        assert!(b.approx_bytes() < 100 * 1024, "{}", b.approx_bytes());
    }

    #[test]
    fn set_interval_applies_and_clamps() {
        let mut b = WriteBuffer::new(60.0, 100, 1 << 20);
        b.push(sys(0.0));
        b.set_interval(120.0);
        assert!(!b.is_due(119.0));
        assert!(b.is_due(120.0));
        b.set_interval(5.0);
        assert_eq!(b.interval_secs(), 30.0);
        b.set_interval(100_000.0);
        assert_eq!(b.interval_secs(), 3600.0);
    }

    #[test]
    fn set_caps_shrinks_by_dropping_oldest() {
        let mut b = WriteBuffer::new(60.0, 10, 1 << 20);
        for t in 1..=6 {
            b.push(sys(f64::from(t)));
        }
        b.set_caps(2, 1 << 20);
        assert_eq!(b.len(), 2);
        assert_eq!(b.dropped_total(), 4);
        assert_eq!(ts_list(&b.drain()), vec![5.0, 6.0]);
        // Growing the cap again drops nothing.
        b.set_caps(100, 1 << 20);
        assert_eq!(b.dropped_total(), 4);
    }

    #[test]
    fn is_full_at_80_percent_of_the_cap_and_drop_only_beyond_it() {
        let mut b = WriteBuffer::new(60.0, 10, 1 << 30);
        for t in 1..=7 {
            assert_eq!(b.push(sys(f64::from(t))), PushOutcome::Accepted);
        }
        assert!(!b.is_full());
        b.push(sys(8.0));
        assert!(b.is_full(), "8 of 10 rows is 80 %");
        assert_eq!(b.dropped_total(), 0);
        b.push(sys(9.0));
        b.push(sys(10.0));
        assert!(b.is_full());
        assert_eq!(b.dropped_total(), 0, "100 % still drops nothing");
        assert_eq!(b.push(sys(11.0)), PushOutcome::DroppedOldest(1));

        // Same threshold on bytes.
        let one = {
            let mut t = WriteBuffer::new(60.0, 100, 1 << 30);
            t.push(sys(0.0));
            t.approx_bytes()
        };
        let mut c = WriteBuffer::new(60.0, 1_000_000, one * 10);
        for t in 0..7 {
            c.push(sys(f64::from(t)));
        }
        assert!(!c.is_full());
        c.push(sys(7.0));
        assert!(c.is_full());
        assert_eq!(c.dropped_total(), 0);
    }

    #[test]
    fn len_counts_internal_rows_of_a_processes_row() {
        let mut b = WriteBuffer::new(60.0, 10, 1 << 20);
        b.push(procs(1.0, 4));
        b.push(sys(2.0));
        assert_eq!(b.len(), 5);
        // 4 + 1 + 8 = 13 > 10: the oldest entry (4 rows) goes, leaving 9.
        assert_eq!(b.push(procs(3.0, 8)), PushOutcome::DroppedOldest(4));
        assert_eq!(b.len(), 9);
        assert_eq!(b.dropped_total(), 4);
        // A single entry larger than the cap is trimmed to fit, oldest rows first.
        let mut c = WriteBuffer::new(60.0, 3, 1 << 20);
        assert_eq!(c.push(procs(1.0, 5)), PushOutcome::DroppedOldest(2));
        assert_eq!(c.len(), 3);
        let batch = c.drain();
        let PendingRow::Processes { rows, .. } = &batch.rows[0] else {
            panic!("expected processes row");
        };
        assert_eq!(
            rows.iter().map(|r| r.pid).collect::<Vec<_>>(),
            vec![2, 3, 4]
        );
    }

    #[test]
    fn non_finite_values_are_rejected_at_push() {
        let mut b = WriteBuffer::new(60.0, 100, 1 << 20);
        assert_eq!(b.push(sys(f64::NAN)), PushOutcome::Rejected);
        assert_eq!(b.push(sys(f64::INFINITY)), PushOutcome::Rejected);
        let s = SystemStats {
            cpu_total: f32::NAN,
            ..Default::default()
        };
        assert_eq!(b.push(PendingRow::System(s)), PushOutcome::Rejected);
        let mut bad = prow(1);
        bad.read_bps = f64::INFINITY;
        let row = PendingRow::Processes {
            ts: 1.0,
            rows: vec![prow(2), bad],
        };
        assert_eq!(b.push(row), PushOutcome::Rejected);
        let mut bad = prow(1);
        bad.cpu = f32::NAN;
        let row = PendingRow::Processes {
            ts: 1.0,
            rows: vec![bad],
        };
        assert_eq!(b.push(row), PushOutcome::Rejected);
        assert_eq!(b.push(anomaly(f64::NAN)), PushOutcome::Rejected);
        assert_eq!(b.dropped_total(), 6);
        assert!(b.is_empty());
        assert_eq!(b.push(sys(1.0)), PushOutcome::Accepted);
    }
}
