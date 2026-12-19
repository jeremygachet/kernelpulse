//! Batched history writes: the shared write buffer, what decides a write, and what a failed
//! write does.
//!
//! The collector no longer writes at each cycle. Its rows (system samples, per-process windows,
//! process events, anomalies) wait in a [`WriteBuffer`] and are written in one transaction when
//! one of six triggers comes (the collector loop, in `run.rs`, applies them):
//!
//! 1. the write interval (`flush_interval_secs`, read again at every cycle) has elapsed since
//!    the last write;
//! 2. the buffer reaches 80 % of its cap (`flush_max_rows` rows or [`MAX_BUFFER_BYTES`]);
//! 3. the collector stops cleanly ([`crate::Collector::finish`]);
//! 4. a maintenance is about to run: asked for explicitly, or the first one after the start
//!    (the periodic one follows a write instead of forcing one);
//! 5. "Write now" is asked for over IPC ([`FlushHandle::flush_now_within`]);
//! 6. the clock jumped (the machine slept): what was gathered before is written first.
//!
//! Failure policy: a transient failure (busy database, full disk) keeps the rows and tries again
//! at most every [`RETRY_EVERY_SECS`], except for explicit requests and the final write; a
//! permanent one (an invalid row) splits the batch in halves until the bad row is isolated
//! ([`write_bisecting`]), which is dropped, counted and reported while the rest is written.
//! A full buffer drops its oldest rows, counted and reported. The collector never blocks.
//! A crash loses at most one write interval.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use kernelpulse_core::config::Settings;
use kernelpulse_core::history::buffer::{Batch, PendingRow, WriteBuffer};
use kernelpulse_core::history::store::Store;
use kernelpulse_core::history::store::persist::{ErrorClass, ProcessRow};
use kernelpulse_core::ipc::{FlushReport, PendingInfo, WriteControl};
use kernelpulse_core::model::SystemStats;
use kernelpulse_core::redact::redact_for_storage;

/// Byte cap of the write buffer (approximate size in memory). Sized so that at the 15 min
/// preset the write comes from the delay, not from the cap, at twice the rate W6 measured on a
/// busy machine (2.65 kB/s, mostly process events with long command lines): 2 x 900 s x 2.65 kB/s
/// = 4.8 MB, under 80 % of 6 MiB. That is also the most the buffer holds (about 0.8 MB at the
/// 5 min default and that rate); a quiet machine holds far less.
pub const MAX_BUFFER_BYTES: usize = 6 << 20;
/// A failed write is tried again at most this often (s), by the collector's own triggers.
pub const RETRY_EVERY_SECS: f64 = 10.0;
/// Longest wait of a "Write now" request asked over IPC: the loop serves it at its next cycle.
pub const FLUSH_WAIT: Duration = Duration::from_secs(30);

/// Why a write happens; given in the log line of each write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlushReason {
    /// The write interval has elapsed.
    Interval,
    /// The buffer is nearly full.
    Cap,
    /// The collector stops.
    Shutdown,
    /// The first maintenance after the start is about to run.
    Maintenance,
    /// A maintenance was asked for ("Maintenance now").
    MaintenanceNow,
    /// "Write now" was asked for.
    Request,
    /// The clock jumped: the machine slept.
    TimeGap,
    /// A failed write is tried again.
    Retry,
}

impl FlushReason {
    fn as_str(self) -> &'static str {
        match self {
            Self::Interval => "interval",
            Self::Cap => "buffer cap",
            Self::Shutdown => "shutdown",
            Self::Maintenance => "maintenance",
            Self::MaintenanceNow => "maintenance requested",
            Self::Request => "write requested",
            Self::TimeGap => "time gap",
            Self::Retry => "retry",
        }
    }

    /// Explicit requests and the final write are not held back by the retry delay: the person
    /// who asked is waiting, and there is no later try for the final one.
    fn bypasses_retry_delay(self) -> bool {
        matches!(self, Self::Shutdown | Self::MaintenanceNow | Self::Request)
    }
}

/// Outcome of a "Write now" served by the loop.
type FlushOutcome = Result<FlushReport, String>;

#[derive(Default)]
struct FlushLog {
    seq: u64,
    last: Option<FlushOutcome>,
}

/// What the loop publishes for [`FlushHandle::pending_info`] at the end of each cycle.
#[derive(Default)]
struct Published {
    next_flush_ts: Option<f64>,
    last_error: Option<String>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The write buffer and its controls, shared between the collector loop and the IPC server
/// (which runs on its own thread). Every lock is short: no write to the database happens while
/// one is held.
pub struct FlushHandle {
    buffer: Mutex<WriteBuffer>,
    /// Set to ask for a write at the next cycle ("Write now").
    requested: AtomicBool,
    /// Outcome of the requested writes, for the requester that waits.
    log: Mutex<FlushLog>,
    log_changed: Condvar,
    published: Mutex<Published>,
    /// Transactions tried on the database.
    write_attempts: AtomicU64,
    /// Rows dropped outside the buffer's own cap: refused by the database, or process rows
    /// holding a non-finite value.
    refused_rows: AtomicU64,
}

impl FlushHandle {
    /// A handle whose buffer follows `settings` (interval and row cap).
    pub fn new(settings: &Settings) -> Self {
        Self {
            buffer: Mutex::new(WriteBuffer::new(
                f64::from(settings.flush_interval_secs),
                settings.flush_max_rows as usize,
                MAX_BUFFER_BYTES,
            )),
            requested: AtomicBool::new(false),
            log: Mutex::new(FlushLog::default()),
            log_changed: Condvar::new(),
            published: Mutex::new(Published::default()),
            write_attempts: AtomicU64::new(0),
            refused_rows: AtomicU64::new(0),
        }
    }

    /// The buffer, locked. Keep the guard briefly: the collector loop waits for it.
    pub fn buffer(&self) -> MutexGuard<'_, WriteBuffer> {
        lock(&self.buffer)
    }

    /// Transactions tried on the database since the start (each write of a batch is one).
    pub fn write_attempts(&self) -> u64 {
        self.write_attempts.load(Ordering::Relaxed)
    }

    /// Rows dropped since the start: by the buffer cap, for a non-finite value, or refused by
    /// the database.
    pub fn dropped_total(&self) -> u64 {
        self.buffer().dropped_total() + self.refused_rows.load(Ordering::Relaxed)
    }

    /// What waits to be written. Bounded work: two short locks, no row is copied.
    pub fn pending_info(&self) -> PendingInfo {
        let (status, buffer_dropped) = {
            let buffer = self.buffer();
            (buffer.status(0.0), buffer.dropped_total())
        };
        let published = lock(&self.published);
        PendingInfo {
            rows: status.rows as u64,
            bytes: status.bytes as u64,
            since_ts: status.since_ts.unwrap_or(0.0),
            next_flush_ts: published.next_flush_ts.unwrap_or(0.0),
            dropped_total: buffer_dropped + self.refused_rows.load(Ordering::Relaxed),
            last_error: published.last_error.clone(),
        }
    }

    /// Asks the loop to write the buffer and waits for the outcome, `timeout` at most. The
    /// request stays posted after a timeout: the loop still serves it.
    pub fn flush_now_within(&self, timeout: Duration) -> anyhow::Result<FlushReport> {
        let deadline = Instant::now() + timeout;
        let mut log = lock(&self.log);
        let seq = log.seq;
        self.requested.store(true, Ordering::Release);
        loop {
            if log.seq > seq {
                return match log.last.clone() {
                    Some(Ok(report)) => Ok(report),
                    Some(Err(e)) => Err(anyhow::anyhow!(e)),
                    None => Err(anyhow::anyhow!("the write was not reported")),
                };
            }
            let left = deadline
                .checked_duration_since(Instant::now())
                .filter(|d| !d.is_zero());
            let Some(left) = left else {
                anyhow::bail!("the collector did not write within {} s", timeout.as_secs());
            };
            log = self
                .log_changed
                .wait_timeout(log, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Takes the pending "Write now" request, if any (collector loop).
    pub(crate) fn take_request(&self) -> bool {
        self.requested.swap(false, Ordering::AcqRel)
    }

    /// Answers the requesters waiting in [`FlushHandle::flush_now_within`].
    pub(crate) fn record_request(&self, outcome: FlushOutcome) {
        let mut log = lock(&self.log);
        log.seq += 1;
        log.last = Some(outcome);
        self.log_changed.notify_all();
    }
}

impl WriteControl for FlushHandle {
    fn pending(&self) -> anyhow::Result<PendingInfo> {
        Ok(self.pending_info())
    }

    fn flush_now(&self) -> anyhow::Result<FlushReport> {
        self.flush_now_within(FLUSH_WAIT)
    }
}

/// Something a batch can be written to: the history database, or a fake in tests.
pub trait BatchSink {
    /// Writes the whole batch in one transaction, or nothing; returns the rows written.
    fn write(&mut self, batch: &Batch) -> Result<usize, SinkError>;
}

/// A failed batch write: nothing of the batch was written.
#[derive(Debug, Clone)]
pub struct SinkError {
    pub class: ErrorClass,
    pub message: String,
}

impl BatchSink for Store {
    fn write(&mut self, batch: &Batch) -> Result<usize, SinkError> {
        self.write_batch(batch)
            .map(|report| report.rows_written)
            .map_err(|e| SinkError {
                class: e.class(),
                message: e.to_string(),
            })
    }
}

/// What [`write_bisecting`] did.
#[derive(Debug, Default)]
pub struct BisectOutcome {
    /// Internal rows written (a per-process window counts one row per process).
    pub rows_written: usize,
    /// Internal rows refused by the database (permanent failure), dropped.
    pub rows_dropped: usize,
    /// Transactions tried.
    pub writes: usize,
    /// The transient failure that stopped the write; the rows not written are in `kept`.
    pub error: Option<String>,
    /// Rows to keep for a later try, oldest first (empty unless `error` is set).
    pub kept: Batch,
    /// Why the last dropped row was refused.
    pub refused: Option<String>,
}

/// Writes `batch` to `sink`. A transient failure stops at once and keeps every row not yet
/// written. A permanent failure (an invalid row) splits the failing part in two halves, written
/// separately, down to the single row (one process of a per-process window), which is dropped:
/// one bad row costs at most about 2 ⌈log₂ n⌉ extra transactions and never blocks the others.
pub fn write_bisecting(sink: &mut dyn BatchSink, batch: Batch) -> BisectOutcome {
    let mut out = BisectOutcome::default();
    // Parts still to write; the next one is on top, so the order of the rows is kept.
    let mut todo: Vec<Vec<PendingRow>> = vec![batch.rows];
    while let Some(rows) = todo.pop() {
        if rows.is_empty() {
            continue;
        }
        let part = Batch { rows };
        out.writes += 1;
        match sink.write(&part) {
            Ok(n) => out.rows_written += n,
            Err(e) if e.class == ErrorClass::Transient => {
                out.error = Some(e.message);
                out.kept = part;
                while let Some(rest) = todo.pop() {
                    out.kept.rows.extend(rest);
                }
            }
            Err(e) => match halves(part) {
                Ok((left, right)) => {
                    todo.push(right);
                    todo.push(left);
                }
                Err(single) => {
                    out.rows_dropped += single.row_count();
                    out.refused = Some(e.message);
                }
            },
        }
    }
    out
}

/// Splits a part in two halves; a single per-process window is split between its processes.
/// `Err` gives back a part that cannot be split: one row.
fn halves(mut part: Batch) -> Result<(Vec<PendingRow>, Vec<PendingRow>), Batch> {
    if part.rows.len() > 1 {
        let right = part.rows.split_off(part.rows.len() / 2);
        return Ok((part.rows, right));
    }
    match part.rows.pop() {
        Some(PendingRow::Processes { ts, mut rows }) if rows.len() > 1 => {
            let right = rows.split_off(rows.len() / 2);
            Ok((
                vec![PendingRow::Processes { ts, rows }],
                vec![PendingRow::Processes { ts, rows: right }],
            ))
        }
        single => Err(Batch {
            rows: single.into_iter().collect(),
        }),
    }
}

/// What one call to [`Flusher::flush`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FlushStep {
    /// Not tried: no database, or a failed write waits for its retry delay.
    Skipped,
    /// The buffer was empty.
    Nothing,
    /// The buffer was written (`rows` internal rows; refused rows excluded).
    Done { rows: usize },
    /// The write failed; the rows are kept.
    Failed,
}

fn process_row_is_finite(r: &ProcessRow) -> bool {
    r.cpu.is_finite() && r.read_bps.is_finite() && r.write_bps.is_finite()
}

/// The collector side of the buffer: fills it, decides the writes and applies the failure
/// policy. Time is the timestamp of the snapshots, never the system clock.
pub(crate) struct Flusher {
    handle: Arc<FlushHandle>,
    /// Time of the last write (or of the first cycle): the write interval runs from there.
    origin: Option<f64>,
    last_cycle: Option<f64>,
    /// After a failed write: no automatic try before this time.
    retry_at: Option<f64>,
    /// Why the last write failed, while it keeps failing.
    error: Option<String>,
    /// Dropped rows already logged.
    dropped_logged: u64,
}

impl Flusher {
    pub(crate) fn new(handle: Arc<FlushHandle>) -> Self {
        Self {
            handle,
            origin: None,
            last_cycle: None,
            retry_at: None,
            error: None,
            dropped_logged: 0,
        }
    }

    /// Applies the current settings (read again at every cycle: no restart needed).
    pub(crate) fn configure(&self, interval_secs: u32, max_rows: u32) {
        let mut buffer = self.handle.buffer();
        buffer.set_interval(f64::from(interval_secs));
        buffer.set_caps(max_rows as usize, MAX_BUFFER_BYTES);
    }

    /// The write interval in force (s).
    pub(crate) fn interval_secs(&self) -> f64 {
        self.handle.buffer().interval_secs()
    }

    /// Puts rows in the buffer, in one short lock. What goes in is what may be written:
    /// command lines are masked and capped to 4 KiB here, system rows keep the written fields
    /// only, and a process row holding a non-finite value is dropped alone (counted) instead
    /// of taking its whole window with it.
    pub(crate) fn push(&self, rows: impl IntoIterator<Item = PendingRow>) {
        let mut refused = 0u64;
        let mut buffer = self.handle.buffer();
        for row in rows {
            let row = match row {
                PendingRow::Event(mut e) => {
                    e.cmd = redact_for_storage(&e.cmd);
                    PendingRow::Event(e)
                }
                PendingRow::System(s) => PendingRow::System(SystemStats {
                    ts: s.ts,
                    cpu_total: s.cpu_total,
                    mem_used: s.mem_used,
                    mem_total: s.mem_total,
                    swap_used: s.swap_used,
                    load: s.load,
                    ..SystemStats::default()
                }),
                PendingRow::Processes { ts, rows } => {
                    let total = rows.len();
                    let rows: Vec<ProcessRow> =
                        rows.into_iter().filter(process_row_is_finite).collect();
                    refused += (total - rows.len()) as u64;
                    PendingRow::Processes { ts, rows }
                }
                anomaly @ PendingRow::Anomaly(_) => anomaly,
            };
            // The outcome is reported by `publish`, once per cycle, from the counters.
            let _ = buffer.push(row);
        }
        drop(buffer);
        if refused > 0 {
            self.handle
                .refused_rows
                .fetch_add(refused, Ordering::Relaxed);
        }
    }

    /// Notes the cycle at `ts`; true when the clock jumped since the previous one (backwards,
    /// or by more than `max_step`: the machine slept). Same rule as the aggregator's
    /// `is_stale`, but it also holds right after a write, when the aggregator is empty.
    pub(crate) fn resumes_after_gap(&mut self, ts: f64, max_step: f64) -> bool {
        self.origin.get_or_insert(ts);
        self.last_cycle
            .replace(ts)
            .is_some_and(|last| !(0.0..=max_step).contains(&(ts - last)))
    }

    /// Timestamp of the last cycle, if any.
    pub(crate) fn last_cycle(&self) -> Option<f64> {
        self.last_cycle
    }

    /// True when the write interval has elapsed since the last write, give or take half a
    /// cycle (`cycle`, s), like the other cadences of the loop.
    pub(crate) fn interval_elapsed(&self, ts: f64, cycle: f64) -> bool {
        let every = self.interval_secs();
        self.origin
            .is_some_and(|origin| ts - origin >= every - cycle / 2.0)
    }

    /// True from 80 % of either cap of the buffer.
    pub(crate) fn is_full(&self) -> bool {
        self.handle.buffer().is_full()
    }

    /// True when a failed write waits to be tried again.
    pub(crate) fn retry_pending(&self) -> bool {
        self.error.is_some() && !self.handle.buffer().is_empty()
    }

    /// Why the last write failed, while it keeps failing.
    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The loss to report in the status, once a row was dropped: it stays until the collector
    /// restarts, since the rows are gone for good.
    pub(crate) fn drop_notice(&self) -> Option<String> {
        let dropped = self.handle.dropped_total();
        (dropped > 0).then(|| {
            format!(
                "{dropped} history rows were dropped since the collector started (write buffer \
                 full, invalid values or rows refused by the database)"
            )
        })
    }

    /// Writes the buffer to `store`. See the module documentation for the failure policy.
    pub(crate) fn flush(
        &mut self,
        store: Option<&mut Store>,
        ts: f64,
        reason: FlushReason,
    ) -> FlushStep {
        if !reason.bypasses_retry_delay() && self.retry_at.is_some_and(|at| ts < at) {
            return FlushStep::Skipped;
        }
        let Some(store) = store else {
            return FlushStep::Skipped;
        };
        self.origin = Some(ts);
        let batch = self.handle.buffer().drain();
        if batch.is_empty() {
            return FlushStep::Nothing;
        }
        let out = write_bisecting(store, batch);
        self.handle
            .write_attempts
            .fetch_add(out.writes as u64, Ordering::Relaxed);
        if out.rows_dropped > 0 {
            self.handle
                .refused_rows
                .fetch_add(out.rows_dropped as u64, Ordering::Relaxed);
            log::warn!(
                "history write: {} rows refused by the database and dropped: {}",
                out.rows_dropped,
                out.refused.as_deref().unwrap_or("unknown error")
            );
        }
        if out.rows_written > 0 {
            let unit = if out.writes == 1 {
                "transaction"
            } else {
                "transactions"
            };
            log::info!(
                "history write: {} rows in {} {unit} ({})",
                out.rows_written,
                out.writes,
                reason.as_str()
            );
        }
        match out.error {
            None => {
                self.error = None;
                self.retry_at = None;
                FlushStep::Done {
                    rows: out.rows_written,
                }
            }
            Some(e) => {
                let kept = out.kept.row_count();
                self.handle.buffer().restore(out.kept);
                log::warn!(
                    "history write failed ({}), {kept} rows kept for another try: {e}",
                    reason.as_str()
                );
                self.error = Some(e);
                self.retry_at = Some(ts + RETRY_EVERY_SECS);
                FlushStep::Failed
            }
        }
    }

    /// Answers a "Write now" request with the outcome of the write it caused.
    pub(crate) fn answer_request(&self, step: FlushStep, ts: f64, store_available: bool) {
        let outcome = match step {
            FlushStep::Done { rows } => Ok(FlushReport {
                rows_written: rows as u64,
                at_ts: ts,
            }),
            FlushStep::Nothing => Ok(FlushReport {
                rows_written: 0,
                at_ts: ts,
            }),
            FlushStep::Failed | FlushStep::Skipped => {
                Err(self.error.clone().unwrap_or_else(|| {
                    if store_available {
                        "the write was not done".to_string()
                    } else {
                        "the history database is not available".to_string()
                    }
                }))
            }
        };
        self.handle.record_request(outcome);
    }

    /// End of a cycle: publishes what [`FlushHandle::pending_info`] reports and logs the rows
    /// dropped since the previous cycle (one line per cycle at most).
    pub(crate) fn publish(&mut self, ts: f64) {
        let dropped = self.handle.dropped_total();
        if dropped > self.dropped_logged {
            log::warn!(
                "history: {} rows dropped ({dropped} since the start)",
                dropped - self.dropped_logged
            );
            self.dropped_logged = dropped;
        }
        let planned = match (self.error.is_some(), self.retry_at, self.origin) {
            (true, Some(at), _) => Some(at),
            (_, _, Some(origin)) => Some(origin + self.interval_secs()),
            _ => None,
        };
        let mut published = lock(&self.handle.published);
        published.next_flush_ts = planned.map(|at| at.max(ts));
        published.last_error = self.error.clone();
    }
}

#[cfg(test)]
mod tests {
    use kernelpulse_core::config::FlushPreset;
    use kernelpulse_core::model::{ProcEvent, ProcEventKind};

    use super::*;

    /// Buffer rate measured by W6 at the 15 min preset on a populated database (the run whose
    /// writes were all triggered by the old 1 MiB cap, so each one stands for 80 % of it): 10
    /// writes and 12 510 rows in 3 163 s.
    const MEASURED_ROWS_PER_SEC: f64 = 12_510.0 / 3_163.0;
    const MEASURED_BYTES_PER_SEC: f64 = 10.0 * 0.8 * 1_048_576.0 / 3_163.0;
    /// Head room over the measured rate.
    const MARGIN: f64 = 2.0;

    /// W7: at the 15 min preset the write must come from the delay, not from the cap, at twice
    /// the rate measured by W6 (both caps: rows and bytes).
    #[test]
    fn buffer_cap_fits_fifteen_minutes_at_measured_rate() {
        let handle = FlushHandle::new(&Settings::default());
        let secs = f64::from(FlushPreset::DiskSaver.secs().unwrap());
        let rows = (MARGIN * secs * MEASURED_ROWS_PER_SEC).ceil() as usize;
        // Rows of the measured mean size, as the buffer counts them.
        let row_bytes = (MEASURED_BYTES_PER_SEC / MEASURED_ROWS_PER_SEC).ceil() as usize;
        let cmd_len = row_bytes.saturating_sub(std::mem::size_of::<PendingRow>() + "tool".len());
        let mut buffer = handle.buffer();
        for i in 0..rows {
            let ts = i as f64 * secs / rows as f64;
            buffer.push(PendingRow::Event(ProcEvent {
                ts,
                pid: 1,
                name: "tool".into(),
                kind: ProcEventKind::Started,
                lifetime: 0.0,
                cmd: "x".repeat(cmd_len),
                parent: String::new(),
            }));
            assert!(
                !buffer.is_full(),
                "the cap triggers a write after {ts:.0} s of the 15 min delay ({} rows, {} bytes)",
                buffer.len(),
                buffer.approx_bytes()
            );
        }
        assert_eq!(buffer.dropped_total(), 0);
        assert!(
            buffer.approx_bytes() as f64 >= MARGIN * secs * MEASURED_BYTES_PER_SEC,
            "the fixture stands for twice the measured bytes"
        );
    }
}
