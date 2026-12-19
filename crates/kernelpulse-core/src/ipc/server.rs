//! Collector side of the IPC.
//!
//! One accept thread and one thread per client (at most [`MAX_CLIENTS`]). The sampling loop of
//! the collector never talks to a client: it publishes its state in a shared [`LiveState`] and
//! the client threads copy it out, so that a slow, stuck or hostile client can delay nobody but
//! itself (reads and writes have a time limit; a client that cannot keep up is disconnected).
//!
//! The sampling cadence follows the subscriptions: while at least one interface is subscribed,
//! the collector samples at the fastest requested interval; when the last one leaves, at the
//! background interval of the settings.
//!
//! The server does not identify its clients: its protection is the endpoint itself, reserved to
//! the user (socket `0o600` in a `0o700` folder, pipe restricted to its owner). The interface
//! checks the server before it sends anything (see `client`). A client of the same user asking
//! for the waiting rows (`Request::Pending`) gets a bounded answer ([`MAX_PENDING_ROWS`],
//! [`MAX_PENDING_BYTES`]), masked, and at most one every [`PENDING_SPACING`] for all clients
//! together.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::config::Settings;
use crate::history::buffer::PendingRow;
use crate::ipc::transport::{self, Endpoint, FrameReader, IpcError, Stream, write_frame};
use crate::ipc::{
    LiveState, MAX_PENDING_BYTES, MAX_PENDING_ROWS, MaintenanceReport, PROTO_VERSION, Request,
    Response, WriteControl,
};
use crate::jobs::{JobAction, JobInfo};
use crate::model::ProcEvent;
use crate::redact::redact_for_storage;

/// Number of interfaces served at the same time.
pub const MAX_CLIENTS: usize = 8;
/// Simultaneous threads that only tell a surplus client to go away.
const MAX_REFUSERS: usize = 4;
/// A connection that has not greeted within this time is dropped. Generous: before greeting, an
/// interface looks at who it is talking to, which may mean hashing the collector's executable.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// How often a subscribed client's thread looks for a new sample.
const TICK_SUBSCRIBED: Duration = Duration::from_millis(150);
/// How often an idle client's thread looks at the shutdown flag.
const TICK_IDLE: Duration = Duration::from_secs(1);
/// Bounds of the interval a client may ask for (ms).
const MIN_INTERVAL_MS: u32 = 500;
const MAX_INTERVAL_MS: u32 = 3_600_000;
/// Process events held for a client between two frames. Bounded so that a client with a very
/// slow rate cannot make the frame grow past the transport limit: the oldest are dropped.
const MAX_PENDING_EVENTS: usize = 512;
/// How long a maintenance request waits for the collector loop to run it.
const MAINTENANCE_TIMEOUT: Duration = Duration::from_secs(120);
/// Shortest time between two answers to `Request::Pending`, all clients together: copying the
/// waiting rows holds the buffer of the collector loop for a moment.
pub const PENDING_SPACING: Duration = Duration::from_millis(250);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

type MaintenanceOutcome = Result<MaintenanceReport, String>;

#[derive(Default)]
struct LogState {
    seq: u64,
    last: Option<MaintenanceOutcome>,
}

/// Outcomes of the maintenance runs the collector performs because a client asked for one: the
/// collector loop records each run, the server waits for it before answering the client.
#[derive(Default)]
pub struct MaintenanceLog {
    state: Mutex<LogState>,
    changed: Condvar,
}

impl MaintenanceLog {
    /// Records the outcome of a maintenance run (called by the collector loop).
    pub fn record(&self, outcome: MaintenanceOutcome) {
        let mut state = lock(&self.state);
        state.seq += 1;
        state.last = Some(outcome);
        self.changed.notify_all();
    }

    fn seq(&self) -> u64 {
        lock(&self.state).seq
    }

    /// Waits for a run recorded after `seq`. `None` on timeout or when `cancel` is set.
    fn wait_after(
        &self,
        seq: u64,
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Option<MaintenanceOutcome> {
        let deadline = Instant::now() + timeout;
        let mut state = lock(&self.state);
        loop {
            if state.seq > seq {
                return state.last.clone();
            }
            let left = deadline.checked_duration_since(Instant::now())?;
            if cancel.load(Ordering::Acquire) {
                return None;
            }
            let slice = left.min(Duration::from_millis(200));
            state = self
                .changed
                .wait_timeout(state, slice)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

/// The write buffer of the collector, as the server sees it: what waits (`pending`), the rows
/// themselves, and "Write now" (`flush_now`, which waits for the collector loop).
pub trait PendingSource: WriteControl {
    /// Calls `visit` with each waiting row, oldest first, while the buffer is held: keep it
    /// short. Stops when `visit` returns false.
    fn visit_rows(&self, visit: &mut dyn FnMut(&PendingRow) -> bool);
}

/// The background tasks of the collector, as the server sees them. Both calls are short: the
/// tasks run on the collector loop, which never holds this list while it works.
pub trait JobsAccess: Send + Sync {
    /// Every task, the finished ones included while they are kept.
    fn list(&self) -> Vec<JobInfo>;
    /// Suspends, resumes or cancels one task. An error says why not (no such task, already over).
    fn control(&self, id: u64, action: JobAction) -> Result<(), String>;
}

/// Everything the server shares with the collector, plus its own knobs.
pub struct ServerConfig {
    pub live: Arc<RwLock<LiveState>>,
    /// Current sampling interval of the collector (ms); written by the server.
    pub cadence: Arc<AtomicU32>,
    pub settings: Arc<RwLock<Settings>>,
    /// Set to ask the collector loop for a maintenance run.
    pub maintenance_now: Arc<AtomicBool>,
    /// Filled by the collector loop when it ran a requested maintenance.
    pub maintenance_log: Arc<MaintenanceLog>,
    pub endpoint: Endpoint,
    /// Reads the settings again on `Request::ReloadSettings` (the file `settings.json`).
    pub reload_settings: Arc<dyn Fn() -> Settings + Send + Sync>,
    /// Time a client has to accept what the server sends before it is disconnected.
    pub write_timeout: Duration,
    /// The write buffer of the collector (`Pending`, `FlushNow`); `None` answers an error.
    pub write_buffer: Option<Arc<dyn PendingSource>>,
    /// The background tasks (`Jobs`, `JobControl`); `None` answers no task and an error.
    pub jobs: Option<Arc<dyn JobsAccess>>,
}

impl ServerConfig {
    /// A configuration for the endpoint of the current user and the real `settings.json`.
    pub fn new(
        live: Arc<RwLock<LiveState>>,
        cadence: Arc<AtomicU32>,
        settings: Arc<RwLock<Settings>>,
        maintenance_now: Arc<AtomicBool>,
    ) -> Self {
        Self {
            live,
            cadence,
            settings,
            maintenance_now,
            maintenance_log: Arc::new(MaintenanceLog::default()),
            endpoint: Endpoint::for_user(&|k| std::env::var(k).ok()),
            reload_settings: Arc::new(Settings::load),
            write_timeout: Duration::from_secs(2),
            write_buffer: None,
            jobs: None,
        }
    }
}

/// Subscriptions of the connected clients: client id -> interval asked (ms), if subscribed.
#[derive(Default)]
struct Registry {
    clients: HashMap<u64, Option<u32>>,
    next_id: u64,
}

struct Shared {
    config: ServerConfig,
    registry: Mutex<Registry>,
    shutdown: AtomicBool,
    refusers: AtomicUsize,
    bytes_received: AtomicU64,
    /// Earliest time the next `Pending` may be answered.
    next_pending: Mutex<Instant>,
}

impl Shared {
    /// Waits for the turn of a `Pending` answer: at most one every [`PENDING_SPACING`], whoever
    /// asks. Only the thread of the asking client waits.
    fn wait_pending_turn(&self) {
        let wait = {
            let mut next = lock(&self.next_pending);
            let now = Instant::now();
            let at = (*next).max(now);
            *next = at + PENDING_SPACING;
            at - now
        };
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
    }

    /// Registers a new client, unless [`MAX_CLIENTS`] are already there.
    fn register(&self) -> Option<u64> {
        let mut reg = lock(&self.registry);
        if reg.clients.len() >= MAX_CLIENTS {
            return None;
        }
        reg.next_id += 1;
        let id = reg.next_id;
        reg.clients.insert(id, None);
        Some(id)
    }

    fn unregister(&self, id: u64) {
        lock(&self.registry).clients.remove(&id);
        self.refresh_cadence();
    }

    fn subscribe(&self, id: u64, interval: Option<u32>) {
        if let Some(slot) = lock(&self.registry).clients.get_mut(&id) {
            *slot = interval;
        }
        self.refresh_cadence();
    }

    /// Sets the cadence of the collector: the fastest interval asked for, never slower than the
    /// background interval; the background interval when nobody is subscribed.
    fn refresh_cadence(&self) {
        let background = {
            let s = self
                .config
                .settings
                .read()
                .unwrap_or_else(PoisonError::into_inner);
            u32::try_from(s.background_interval_ms)
                .unwrap_or(MAX_INTERVAL_MS)
                .clamp(MIN_INTERVAL_MS, MAX_INTERVAL_MS)
        };
        let reg = lock(&self.registry);
        let fastest = reg.clients.values().flatten().copied().min();
        let cadence = fastest.map_or(background, |i| i.min(background));
        self.config.cadence.store(cadence, Ordering::Relaxed);
    }
}

/// The IPC server of the collector. Dropping it stops it and removes the socket.
pub struct IpcServer {
    shared: Arc<Shared>,
    accept: Option<JoinHandle<()>>,
}

impl IpcServer {
    /// Starts the server on the endpoint of the current user.
    pub fn spawn(
        live: Arc<RwLock<LiveState>>,
        cadence: Arc<AtomicU32>,
        settings: Arc<RwLock<Settings>>,
        maintenance_now: Arc<AtomicBool>,
    ) -> io::Result<Self> {
        Self::start(ServerConfig::new(live, cadence, settings, maintenance_now))
    }

    /// Starts the server with an explicit configuration. Fails when the socket cannot be created
    /// or when another collector is already serving it.
    pub fn start(config: ServerConfig) -> io::Result<Self> {
        let listener = transport::bind(&config.endpoint)?;
        let shared = Arc::new(Shared {
            config,
            registry: Mutex::new(Registry::default()),
            shutdown: AtomicBool::new(false),
            refusers: AtomicUsize::new(0),
            bytes_received: AtomicU64::new(0),
            next_pending: Mutex::new(Instant::now()),
        });
        let accept = {
            let shared = shared.clone();
            std::thread::Builder::new()
                .name("ipc-accept".into())
                .spawn(move || accept_loop(&shared, &listener))?
        };
        Ok(Self {
            shared,
            accept: Some(accept),
        })
    }

    /// Number of clients connected right now.
    pub fn client_count(&self) -> usize {
        lock(&self.shared.registry).clients.len()
    }

    /// Bytes received from clients since the start (tests check that a refused peer got none).
    pub fn bytes_received(&self) -> u64 {
        self.shared.bytes_received.load(Ordering::Relaxed)
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.shared.config.endpoint
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::Release);
        // The accept thread blocks in `accept`: a connection wakes it up. When the socket is
        // already gone (its folder was removed) nothing can wake it: it is left to end with the
        // process rather than waited for.
        let woken = transport::connect_stream(&self.shared.config.endpoint).is_ok();
        if let Some(handle) = self.accept.take()
            && woken
        {
            let _ = handle.join();
        }
    }
}

fn accept_loop(shared: &Arc<Shared>, listener: &interprocess::local_socket::Listener) {
    while !shared.shutdown.load(Ordering::Acquire) {
        let stream = match transport::accept(listener) {
            Ok(stream) => stream,
            Err(e) => {
                if shared.shutdown.load(Ordering::Acquire) {
                    break;
                }
                log::warn!("IPC accept failed: {e}");
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }
        };
        if shared.shutdown.load(Ordering::Acquire) {
            break;
        }
        match shared.register() {
            Some(id) => {
                let shared = shared.clone();
                let spawned = std::thread::Builder::new()
                    .name("ipc-client".into())
                    .spawn({
                        let shared = shared.clone();
                        move || serve_client(&shared, id, stream)
                    });
                if let Err(e) = spawned {
                    log::warn!("cannot start an IPC client thread: {e}");
                    shared.unregister(id);
                }
            }
            None => refuse(shared, stream),
        }
    }
}

/// Tells a surplus client why it is not served, on a short-lived thread (the accept thread must
/// never wait for a client). When even those are exhausted the connection is just dropped.
fn refuse(shared: &Arc<Shared>, stream: Stream) {
    if shared.refusers.fetch_add(1, Ordering::AcqRel) >= MAX_REFUSERS {
        shared.refusers.fetch_sub(1, Ordering::AcqRel);
        return;
    }
    let shared = shared.clone();
    let spawned = std::thread::Builder::new()
        .name("ipc-refuse".into())
        .spawn({
            let shared = shared.clone();
            move || {
                let mut stream = stream;
                let _ = stream.set_recv_timeout(Some(Duration::from_secs(1)));
                let _ = stream.set_send_timeout(Some(Duration::from_secs(1)));
                // Wait for the greeting so that the answer reads as the answer to it.
                let mut reader = FrameReader::default();
                let _ = reader.next::<Request, _>(&mut stream);
                let _ = write_frame(
                    &mut stream,
                    &Response::Refused {
                        reason: format!("too many clients (at most {MAX_CLIENTS})"),
                    },
                );
                shared.refusers.fetch_sub(1, Ordering::AcqRel);
            }
        });
    if spawned.is_err() {
        shared.refusers.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Removes the client from the registry however its thread ends.
struct Registration<'a> {
    shared: &'a Shared,
    id: u64,
}

impl Drop for Registration<'_> {
    fn drop(&mut self) {
        self.shared.unregister(self.id);
    }
}

fn serve_client(shared: &Shared, id: u64, mut stream: Stream) {
    let _registration = Registration { shared, id };
    match run_client(shared, id, &mut stream) {
        Ok(()) | Err(IpcError::Closed) => {}
        Err(e) => log::debug!("IPC client {id} dropped: {e}"),
    }
}

/// Per-client state of the push loop.
struct Push {
    interval_ms: Option<u32>,
    /// Timestamp of the last sample sent.
    last_ts: f64,
    /// Timestamp of the last sample looked at (sent or not): its events are already collected.
    seen_ts: f64,
    /// Events of the samples looked at since the last frame, sent with the next one. The
    /// collector publishes the events of its latest cycle only, and a client whose interval is
    /// longer than the cadence is not sent every sample.
    pending_events: Vec<ProcEvent>,
}

impl Push {
    fn new() -> Self {
        Self {
            interval_ms: None,
            last_ts: f64::NEG_INFINITY,
            seen_ts: f64::NEG_INFINITY,
            pending_events: Vec::new(),
        }
    }

    /// Forgets everything: the client stopped receiving samples.
    fn reset(&mut self) {
        self.last_ts = f64::NEG_INFINITY;
        self.seen_ts = f64::NEG_INFINITY;
        self.pending_events.clear();
    }

    fn collect(&mut self, events: &[ProcEvent]) {
        self.pending_events.extend_from_slice(events);
        let excess = self.pending_events.len().saturating_sub(MAX_PENDING_EVENTS);
        self.pending_events.drain(..excess);
    }
}

fn run_client(shared: &Shared, id: u64, stream: &mut Stream) -> Result<(), IpcError> {
    let config = &shared.config;
    stream.set_send_timeout(Some(config.write_timeout))?;
    let mut reader = FrameReader::default();
    let mut counted = 0u64;
    let mut count = |reader: &FrameReader| {
        let read = reader.bytes_read();
        shared
            .bytes_received
            .fetch_add(read - counted, Ordering::Relaxed);
        counted = read;
    };

    // Greeting: the first message must be a `Hello` with the protocol version we speak.
    stream.set_recv_timeout(Some(Duration::from_millis(200)))?;
    let started = Instant::now();
    let hello = loop {
        let got = reader.next::<Request, _>(stream);
        count(&reader);
        match got? {
            Some(request) => break request,
            None if started.elapsed() > HANDSHAKE_TIMEOUT => return Err(IpcError::Timeout),
            None if shared.shutdown.load(Ordering::Acquire) => return Ok(()),
            None => {}
        }
    };
    match hello {
        Request::Hello { proto } if proto == PROTO_VERSION => write_frame(
            stream,
            &Response::Hello {
                proto: PROTO_VERSION,
                collector_version: env!("CARGO_PKG_VERSION").to_string(),
            },
        )?,
        Request::Hello { proto } => {
            return write_frame(
                stream,
                &Response::Refused {
                    reason: format!(
                        "unsupported protocol version {proto} (this collector speaks {PROTO_VERSION})"
                    ),
                },
            );
        }
        _ => {
            return write_frame(
                stream,
                &Response::Refused {
                    reason: "the first message must be Hello".into(),
                },
            );
        }
    }

    let mut push = Push::new();
    let mut tick = None;
    while !shared.shutdown.load(Ordering::Acquire) {
        let wanted = if push.interval_ms.is_some() {
            TICK_SUBSCRIBED
        } else {
            TICK_IDLE
        };
        if tick != Some(wanted) {
            stream.set_recv_timeout(Some(wanted))?;
            tick = Some(wanted);
        }
        let got = reader.next::<Request, _>(stream);
        count(&reader);
        if let Some(request) = got? {
            handle(shared, id, stream, &mut push, request)?;
        }
        if let Some(interval_ms) = push.interval_ms {
            push_live(shared, stream, &mut push, interval_ms)?;
        }
    }
    Ok(())
}

/// Sends the latest state if it is a new sample and at least about one interval after the last
/// one sent (a client asking for a slow rate is not flooded because another one asked for more).
fn push_live(
    shared: &Shared,
    stream: &mut Stream,
    push: &mut Push,
    interval_ms: u32,
) -> Result<(), IpcError> {
    let response = {
        let live = shared
            .config
            .live
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let ts = live.snapshot.system.ts;
        if ts != push.seen_ts {
            // Every sample brings the events of its cycle, whether or not it is sent.
            push.seen_ts = ts;
            push.collect(&live.events);
        }
        let due = ts < push.last_ts || ts - push.last_ts >= f64::from(interval_ms) / 1000.0 * 0.9;
        if ts == push.last_ts || !due {
            return Ok(());
        }
        push.last_ts = ts;
        Response::Live {
            snapshot: live.snapshot.clone(),
            anomalies: live.anomalies.clone(),
            events: std::mem::take(&mut push.pending_events),
        }
    };
    write_frame(stream, &response)
}

fn handle(
    shared: &Shared,
    id: u64,
    stream: &mut Stream,
    push: &mut Push,
    request: Request,
) -> Result<(), IpcError> {
    let config = &shared.config;
    let status = || {
        config
            .live
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .status
            .clone()
    };
    match request {
        Request::Hello { .. } => write_frame(
            stream,
            &Response::Error("the greeting was already exchanged".into()),
        ),
        Request::Subscribe { interval_ms } => {
            let interval_ms = interval_ms.clamp(MIN_INTERVAL_MS, MAX_INTERVAL_MS);
            push.interval_ms = Some(interval_ms);
            // The first state is sent at once, without waiting for the next sample (the events
            // already collected are kept: asking for another rate loses none).
            push.last_ts = f64::NEG_INFINITY;
            shared.subscribe(id, Some(interval_ms));
            Ok(())
        }
        Request::Unsubscribe => {
            push.interval_ms = None;
            push.reset();
            shared.subscribe(id, None);
            Ok(())
        }
        Request::Status => write_frame(stream, &Response::Status(status())),
        Request::ReloadSettings => {
            let fresh = (config.reload_settings)();
            *config
                .settings
                .write()
                .unwrap_or_else(PoisonError::into_inner) = fresh;
            shared.refresh_cadence();
            write_frame(stream, &Response::Status(status()))
        }
        Request::MaintenanceNow => {
            let seen = config.maintenance_log.seq();
            config.maintenance_now.store(true, Ordering::SeqCst);
            let outcome =
                config
                    .maintenance_log
                    .wait_after(seen, MAINTENANCE_TIMEOUT, &shared.shutdown);
            let response = match outcome {
                Some(Ok(report)) => Response::MaintenanceDone(report),
                Some(Err(message)) => Response::Error(message),
                None => {
                    // Nobody took the request: withdraw it so that it does not run later.
                    config.maintenance_now.store(false, Ordering::SeqCst);
                    Response::Error("the maintenance did not run in time".into())
                }
            };
            write_frame(stream, &response)
        }
        Request::Pending { since_ts } => {
            let response = match &config.write_buffer {
                Some(buffer) => {
                    shared.wait_pending_turn();
                    match buffer.pending() {
                        Ok(info) => {
                            let (rows, truncated) = waiting_rows(buffer.as_ref(), since_ts);
                            Response::Pending {
                                info,
                                rows,
                                truncated,
                            }
                        }
                        Err(e) => Response::Error(format!("{e:#}")),
                    }
                }
                None => Response::Error(NO_WRITE_BUFFER.into()),
            };
            write_frame(stream, &response)
        }
        Request::FlushNow => {
            let response = match &config.write_buffer {
                // Bounded wait: the collector loop serves the request at its next cycle.
                Some(buffer) => match buffer.flush_now() {
                    Ok(report) => Response::Flushed(report),
                    Err(e) => Response::Error(format!("{e:#}")),
                },
                None => Response::Error(NO_WRITE_BUFFER.into()),
            };
            write_frame(stream, &response)
        }
        Request::Jobs => {
            let list = config.jobs.as_ref().map(|jobs| jobs.list());
            write_frame(stream, &Response::Jobs(list.unwrap_or_default()))
        }
        Request::JobControl { id, action } => {
            let response = match &config.jobs {
                // The answer is the list as it is after the action.
                Some(jobs) => match jobs.control(id, action) {
                    Ok(()) => Response::Jobs(jobs.list()),
                    Err(reason) => Response::Error(reason),
                },
                None => Response::Error("the background tasks are not available".into()),
            };
            write_frame(stream, &response)
        }
    }
}

/// Bytes of `row` once encoded for the wire.
fn encoded_size(row: &PendingRow) -> usize {
    postcard::serialize_with_flavor(row, postcard::ser_flavors::Size::default())
        .unwrap_or(usize::MAX)
}

const NO_WRITE_BUFFER: &str = "the write buffer of the collector is not available";

/// Rows the curves of the History view read (the system and per-process samples): they go
/// first into the bounded answer, the events and anomalies (read from the database by the
/// interface) only in the room left.
fn is_curve_row(row: &PendingRow) -> bool {
    matches!(row, PendingRow::System(_) | PendingRow::Processes { .. })
}

/// Copies the waiting rows from `since_ts` on, in buffer order (oldest first), within
/// [`MAX_PENDING_ROWS`] internal rows and [`MAX_PENDING_BYTES`] encoded bytes; the second value
/// is true when some were left out.
///
/// The curve rows ([`is_curve_row`]) have the first claim on the bound, oldest first: a long
/// write delay on a busy machine fills the buffer with events far past the bound, and they must
/// not push the newest samples out of the curves. The events and anomalies fill the room they
/// leave, oldest first. One visit of the buffer, held only for the copy, which keeps at most the
/// bound of each kind. Command lines are masked again afterwards (the buffer already holds them
/// masked: masking twice changes nothing, and a row that reached the buffer unmasked still
/// leaves masked).
fn waiting_rows(buffer: &dyn PendingSource, since_ts: f64) -> (Vec<PendingRow>, bool) {
    // No row is asked for (only the counts): the buffer is not even held.
    if since_ts.is_nan() || since_ts == f64::INFINITY {
        return (Vec::new(), false);
    }
    // (position in the buffer, encoded size, row) of each kind, each within the bound.
    let mut curves: Vec<(usize, usize, PendingRow)> = Vec::new();
    let mut others: Vec<(usize, usize, PendingRow)> = Vec::new();
    let (mut curve_count, mut curve_bytes) = (0usize, 0usize);
    let (mut other_count, mut other_bytes) = (0usize, 0usize);
    let mut curves_full = false;
    let mut truncated = false;
    let mut position = 0usize;
    buffer.visit_rows(&mut |row| {
        position += 1;
        if row.ts() < since_ts {
            return true;
        }
        let size = encoded_size(row);
        let (count, bytes, list) = if is_curve_row(row) {
            // Once one does not fit, the later ones are left out too: the curve stays whole.
            if curves_full {
                truncated = true;
                return true;
            }
            (&mut curve_count, &mut curve_bytes, &mut curves)
        } else {
            (&mut other_count, &mut other_bytes, &mut others)
        };
        if *count + row.row_count() > MAX_PENDING_ROWS
            || bytes.saturating_add(size) > MAX_PENDING_BYTES
        {
            truncated = true;
            curves_full |= is_curve_row(row);
            return true;
        }
        *count += row.row_count();
        *bytes += size;
        list.push((position, size, row.clone()));
        true
    });
    // The events and anomalies in the room the curve rows leave, oldest first.
    let (mut count, mut bytes) = (curve_count, curve_bytes);
    let mut kept = others.len();
    for (i, (_, size, row)) in others.iter().enumerate() {
        if count + row.row_count() > MAX_PENDING_ROWS || bytes + size > MAX_PENDING_BYTES {
            kept = i;
            break;
        }
        count += row.row_count();
        bytes += size;
    }
    if kept < others.len() {
        others.truncate(kept);
        truncated = true;
    }
    let mut merged = curves;
    merged.append(&mut others);
    merged.sort_by_key(|(position, _, _)| *position);
    let mut rows: Vec<PendingRow> = merged.into_iter().map(|(_, _, row)| row).collect();
    let mut bytes = 0usize;
    for row in &mut rows {
        if let PendingRow::Event(e) = row {
            e.cmd = redact_for_storage(&e.cmd);
        }
        bytes = bytes.saturating_add(encoded_size(row));
    }
    // A mask can be longer than the secret it replaces: the byte cap is checked again, and the
    // newest events and anomalies go first.
    while bytes > MAX_PENDING_BYTES {
        let at = rows
            .iter()
            .rposition(|r| !is_curve_row(r))
            .unwrap_or(rows.len() - 1);
        bytes -= encoded_size(&rows.remove(at));
        truncated = true;
    }
    (rows, truncated)
}
