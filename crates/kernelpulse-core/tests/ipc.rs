//! Tests of the local IPC between the collector and the interface: framing, protocol
//! negotiation, cadence control, limits, maintenance requests, socket protection and the
//! authentication of the server by the client (R6).

use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::config::{AutostartRecord, Settings};
use kernelpulse_core::ipc::client::{
    ExpectedPeer, IpcClient, IpcMaintenance, PeerInspector, PeerPolicy, SystemInspector,
    sha256_file,
};
use kernelpulse_core::ipc::server::{IpcServer, MAX_CLIENTS, MaintenanceLog, ServerConfig};
use kernelpulse_core::ipc::transport::{
    Endpoint, FrameReader, IpcError, MAX_FRAME_BYTES, Stream, connect_stream, read_frame,
    write_frame,
};
use kernelpulse_core::ipc::{
    CollectorStatus, LiveState, MaintenanceReport, MaintenanceRunner, PROTO_VERSION, Request,
    Response,
};
use kernelpulse_core::jobs::JobAction;
use kernelpulse_core::model::{
    ProcEvent, ProcEventKind, ProcInfo, ProcState, Snapshot, SystemStats,
};
use kernelpulse_core::retention::{Preset, RetentionPolicy};
use proptest::prelude::*;

// ------------------------------------------------------------------------------- fixtures

fn process(pid: u32, cmd_len: usize) -> ProcInfo {
    ProcInfo {
        pid,
        ppid: Some(1),
        name: format!("worker-{pid}"),
        exe: Some(format!("/usr/bin/worker-{pid}")),
        cmd: vec!["worker".into(), "x".repeat(cmd_len)],
        user: Some("alice".into()),
        state: ProcState::Running,
        cpu: 1.5,
        mem: 1 << 20,
        vmem: 1 << 22,
        threads: Some(2),
        read_bps: 1.0,
        write_bps: 2.0,
        start_time: 1_700_000_000,
        run_time: 10,
        nice: None,
    }
}

fn snapshot(ts: f64, processes: usize, cmd_len: usize) -> Snapshot {
    Snapshot {
        extras: Default::default(),
        system: SystemStats {
            ts,
            ..SystemStats::default()
        },
        processes: (0..processes as u32).map(|p| process(p, cmd_len)).collect(),
    }
}

fn anomaly() -> Anomaly {
    Anomaly {
        pid: 7,
        name: "rustc".into(),
        kind: AnomalyKind::SustainedCpu,
        severity: Severity::Critical,
        message: "250 % of one core".into(),
        since: 1_699_999_000.0,
    }
}

fn event() -> ProcEvent {
    ProcEvent {
        ts: 1_700_000_001.0,
        pid: 7,
        name: "rustc".into(),
        kind: ProcEventKind::Started,
        lifetime: 0.0,
        cmd: "rustc --crate-name x".into(),
        parent: String::new(),
    }
}

/// The policy of a genuine collector: the server is this very test process.
fn genuine() -> PeerPolicy {
    PeerPolicy::path_only([std::env::current_exe().unwrap()])
}

fn wait_until(limit: Duration, mut cond: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if cond() {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    cond()
}

/// A server on a private endpoint, with handles on everything the collector shares with it.
struct Rig {
    // Field order is drop order: the server goes first, its folder last.
    server: IpcServer,
    _dir: tempfile::TempDir,
    endpoint: Endpoint,
    live: Arc<RwLock<LiveState>>,
    cadence: Arc<AtomicU32>,
    settings: Arc<RwLock<Settings>>,
    maintenance_now: Arc<AtomicBool>,
    log: Arc<MaintenanceLog>,
}

fn rig() -> Rig {
    rig_with(|_| {})
}

fn rig_with(tweak: impl FnOnce(&mut ServerConfig)) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let name = format!(
        "kernelpulse-test-{}",
        dir.path().file_name().unwrap().to_string_lossy()
    );
    let endpoint = Endpoint::in_dir(dir.path(), &name);
    let settings = Settings::default();
    let cadence = Arc::new(AtomicU32::new(settings.background_interval_ms as u32));
    let live = Arc::new(RwLock::new(LiveState::default()));
    let settings = Arc::new(RwLock::new(settings));
    let maintenance_now = Arc::new(AtomicBool::new(false));
    let log = Arc::new(MaintenanceLog::default());
    let mut config = ServerConfig::new(
        live.clone(),
        cadence.clone(),
        settings.clone(),
        maintenance_now.clone(),
    );
    config.endpoint = endpoint.clone();
    config.maintenance_log = log.clone();
    tweak(&mut config);
    let server = IpcServer::start(config).expect("the server starts");
    Rig {
        _dir: dir,
        endpoint,
        live,
        cadence,
        settings,
        maintenance_now,
        log,
        server,
    }
}

impl Rig {
    fn connect(&self) -> IpcClient {
        IpcClient::connect(&self.endpoint, &genuine()).expect("a genuine client connects")
    }
}

// ------------------------------------------------------------------------------- framing

#[test]
fn frame_roundtrip() {
    let request = Request::Subscribe { interval_ms: 1000 };
    let response = Response::Live {
        snapshot: snapshot(1_700_000_000.0, 3, 10),
        anomalies: vec![anomaly()],
        events: vec![event()],
    };
    let mut wire = Vec::new();
    write_frame(&mut wire, &request).unwrap();
    write_frame(&mut wire, &response).unwrap();

    // Little-endian u32 length prefix, then the postcard payload.
    let first_len = u32::from_le_bytes(wire[..4].try_into().unwrap()) as usize;
    assert_eq!(first_len, postcard::to_stdvec(&request).unwrap().len());

    let mut cursor = Cursor::new(wire);
    let got_request: Request = read_frame(&mut cursor).unwrap();
    let got_response: Response = read_frame(&mut cursor).unwrap();
    assert_eq!(got_request, request);
    assert_eq!(got_response, response);
}

#[test]
fn frame_reader_reassembles_split_frames() {
    let mut wire = Vec::new();
    write_frame(&mut wire, &Request::Status).unwrap();
    write_frame(&mut wire, &Request::Unsubscribe).unwrap();

    /// Hands out one byte per `read`, then reports a timeout, like a slow peer.
    struct Trickle {
        data: Vec<u8>,
        pos: usize,
        stall: bool,
    }
    impl Read for Trickle {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.stall = !self.stall;
            if self.stall {
                return Err(std::io::ErrorKind::WouldBlock.into());
            }
            if self.pos >= self.data.len() {
                return Ok(0);
            }
            buf[0] = self.data[self.pos];
            self.pos += 1;
            Ok(1)
        }
    }

    let mut source = Trickle {
        data: wire,
        pos: 0,
        stall: false,
    };
    let mut reader = FrameReader::default();
    let mut got: Vec<Request> = Vec::new();
    for _ in 0..200 {
        match reader.next::<Request, _>(&mut source) {
            Ok(Some(r)) => got.push(r),
            Ok(None) => {}
            Err(IpcError::Closed) => break,
            Err(e) => panic!("unexpected error: {e}"),
        }
    }
    assert_eq!(got, vec![Request::Status, Request::Unsubscribe]);
}

#[test]
fn frame_reader_times_out_a_peer_that_trickles_bytes() {
    /// One byte every few milliseconds, never a timeout: the header of a frame of 1000 bytes
    /// followed by zeros that never complete it. Gives up (as a closed peer) after 3 s, so that
    /// a reader without a deadline fails the test instead of hanging it.
    struct Dribble {
        sent: usize,
        started: Instant,
    }
    impl Read for Dribble {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.started.elapsed() > Duration::from_secs(3) {
                return Ok(0);
            }
            thread::sleep(Duration::from_millis(10));
            buf[0] = [0xE8, 0x03, 0, 0].get(self.sent).copied().unwrap_or(0);
            self.sent += 1;
            Ok(1)
        }
    }

    let mut source = Dribble {
        sent: 0,
        started: Instant::now(),
    };
    let mut reader = FrameReader::with_stall_limit(Duration::from_millis(300));
    let started = Instant::now();
    let got = reader.next::<Request, _>(&mut source);
    assert!(
        matches!(got, Err(IpcError::Timeout)),
        "expected a timeout, got {got:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(2));
}

proptest! {
    #[test]
    fn decode_garbage_never_panics(bytes in proptest::collection::vec(any::<u8>(), 0..2048)) {
        // Whatever arrives on the wire, decoding returns a value or an error, never panics.
        let _ = read_frame::<_, Request>(&mut Cursor::new(bytes.clone()));
        let _ = read_frame::<_, Response>(&mut Cursor::new(bytes.clone()));
        let mut reader = FrameReader::default();
        let mut source = Cursor::new(bytes);
        for _ in 0..8 {
            if reader.next::<Request, _>(&mut source).is_err() {
                break;
            }
        }
    }
}

#[test]
fn oversized_frame_rejected() {
    // A header announcing more than the maximum is refused before anything is allocated or read.
    let header = (MAX_FRAME_BYTES as u32 + 1).to_le_bytes().to_vec();
    let err = read_frame::<_, Request>(&mut Cursor::new(header.clone())).unwrap_err();
    assert!(matches!(err, IpcError::TooLarge { .. }), "got {err:?}");
    let mut reader = FrameReader::default();
    let err = reader
        .next::<Request, _>(&mut Cursor::new(header))
        .unwrap_err();
    assert!(matches!(err, IpcError::TooLarge { .. }), "got {err:?}");

    // The writer refuses to produce such a frame too.
    let huge = Response::Error("x".repeat(MAX_FRAME_BYTES + 1));
    let mut sink = Vec::new();
    let err = write_frame(&mut sink, &huge).unwrap_err();
    assert!(matches!(err, IpcError::TooLarge { .. }), "got {err:?}");
    assert!(sink.is_empty(), "nothing is written for a refused frame");
}

// ------------------------------------------------------------------------------- protocol

#[test]
fn protocol_mismatch_is_refused() {
    let rig = rig();
    let mut stream = connect_stream(&rig.endpoint).unwrap();
    write_frame(
        &mut stream,
        &Request::Hello {
            proto: PROTO_VERSION + 41,
        },
    )
    .unwrap();
    let reply: Response = read_frame(&mut stream).unwrap();
    assert!(
        matches!(reply, Response::Refused { .. }),
        "an unknown version is refused, got {reply:?}"
    );
    // The connection is then closed.
    let after = read_frame::<_, Response>(&mut stream);
    assert!(
        matches!(after, Err(IpcError::Closed)),
        "closed after Refused, got {after:?}"
    );
}

#[test]
fn hello_is_answered_with_the_collector_version() {
    let rig = rig();
    let client = rig.connect();
    assert!(!client.collector_version().is_empty());
}

/// Until the task host exists (lot 3, P6) the collector says it has no task and refuses to drive
/// one, so that an interface of this version never waits for an answer that cannot come.
#[test]
fn jobs_are_answered_empty_and_their_control_is_refused_for_now() {
    let rig = rig();
    let mut client = rig.connect();
    assert_eq!(
        client.request(&Request::Jobs).unwrap(),
        Response::Jobs(vec![])
    );
    let reply = client
        .request(&Request::JobControl {
            id: 1,
            action: JobAction::Cancel,
        })
        .unwrap();
    assert!(matches!(reply, Response::Error(_)), "got {reply:?}");
    // The connection stays usable.
    assert!(matches!(
        client.request(&Request::Status).unwrap(),
        Response::Status(_)
    ));
}

#[test]
fn first_message_must_be_hello() {
    let rig = rig();
    let mut stream = connect_stream(&rig.endpoint).unwrap();
    write_frame(&mut stream, &Request::Status).unwrap();
    let reply: Response = read_frame(&mut stream).unwrap();
    assert!(matches!(reply, Response::Refused { .. }), "got {reply:?}");
}

// ------------------------------------------------------------------------------- cadence

#[test]
fn subscribe_switches_to_fast_cadence() {
    let rig = rig();
    assert_eq!(rig.cadence.load(Ordering::SeqCst), 5000);
    let mut client = rig.connect();
    client
        .send(&Request::Subscribe { interval_ms: 1000 })
        .unwrap();
    assert!(
        wait_until(Duration::from_secs(2), || rig
            .cadence
            .load(Ordering::SeqCst)
            == 1000),
        "cadence is {} ms",
        rig.cadence.load(Ordering::SeqCst)
    );
}

#[test]
fn disconnect_restores_slow_cadence() {
    let rig = rig();
    let mut client = rig.connect();
    client
        .send(&Request::Subscribe { interval_ms: 1000 })
        .unwrap();
    assert!(wait_until(Duration::from_secs(2), || rig
        .cadence
        .load(Ordering::SeqCst)
        == 1000));
    drop(client);
    let background = rig.settings.read().unwrap().background_interval_ms as u32;
    assert!(
        wait_until(Duration::from_secs(2), || rig
            .cadence
            .load(Ordering::SeqCst)
            == background),
        "cadence stays at {} ms",
        rig.cadence.load(Ordering::SeqCst)
    );
}

#[test]
fn unsubscribe_restores_slow_cadence() {
    let rig = rig();
    let mut client = rig.connect();
    client
        .send(&Request::Subscribe { interval_ms: 1000 })
        .unwrap();
    assert!(wait_until(Duration::from_secs(2), || rig
        .cadence
        .load(Ordering::SeqCst)
        == 1000));
    client.send(&Request::Unsubscribe).unwrap();
    assert!(wait_until(Duration::from_secs(2), || rig
        .cadence
        .load(Ordering::SeqCst)
        == 5000));
}

#[test]
fn two_clients_keep_fast_until_last_leaves() {
    let rig = rig();
    let mut first = rig.connect();
    let mut second = rig.connect();
    first
        .send(&Request::Subscribe { interval_ms: 1000 })
        .unwrap();
    second
        .send(&Request::Subscribe { interval_ms: 2000 })
        .unwrap();
    assert!(wait_until(Duration::from_secs(2), || rig
        .cadence
        .load(Ordering::SeqCst)
        == 1000));

    drop(first);
    assert!(
        wait_until(Duration::from_secs(2), || rig
            .cadence
            .load(Ordering::SeqCst)
            == 2000),
        "the remaining client keeps the fast cadence, got {}",
        rig.cadence.load(Ordering::SeqCst)
    );
    // It stays fast for as long as that client is there.
    thread::sleep(Duration::from_millis(400));
    assert_eq!(rig.cadence.load(Ordering::SeqCst), 2000);

    drop(second);
    assert!(wait_until(Duration::from_secs(2), || rig
        .cadence
        .load(Ordering::SeqCst)
        == 5000));
}

#[test]
fn subscribed_client_receives_live_frames() {
    let rig = rig();
    rig.live.write().unwrap().snapshot = snapshot(100.0, 2, 4);
    let mut client = rig.connect();
    client
        .send(&Request::Subscribe { interval_ms: 1000 })
        .unwrap();
    let first = wait_live(&mut client);
    assert_eq!(first.0.system.ts, 100.0);
    // A new sample is pushed without being asked for.
    rig.live.write().unwrap().snapshot = snapshot(101.0, 2, 4);
    let next = wait_live(&mut client);
    assert_eq!(next.0.system.ts, 101.0);
}

fn wait_live(client: &mut IpcClient) -> (Snapshot, Vec<Anomaly>, Vec<ProcEvent>) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        if let Some(Response::Live {
            snapshot,
            anomalies,
            events,
        }) = client.recv(Duration::from_millis(200)).unwrap()
        {
            return (snapshot, anomalies, events);
        }
    }
    panic!("no live frame within 5 s");
}

#[test]
fn live_response_carries_anomalies_and_events() {
    let rig = rig();
    {
        let mut live = rig.live.write().unwrap();
        live.snapshot = snapshot(200.0, 1, 4);
        live.anomalies = vec![anomaly()];
        live.events = vec![event()];
    }
    let mut client = rig.connect();
    client
        .send(&Request::Subscribe { interval_ms: 1000 })
        .unwrap();
    let (snap, anomalies, events) = wait_live(&mut client);
    assert_eq!(snap.processes.len(), 1);
    assert_eq!(anomalies, vec![anomaly()]);
    assert_eq!(events, vec![event()]);
}

fn numbered_event(pid: u32, ts: f64) -> ProcEvent {
    ProcEvent {
        ts,
        pid,
        name: format!("worker-{pid}"),
        kind: ProcEventKind::Started,
        lifetime: 0.0,
        cmd: String::new(),
        parent: String::new(),
    }
}

/// Publishes one sample the way the collector does: the snapshot, and the events of that cycle
/// only.
fn publish(rig: &Rig, ts: f64, events: Vec<ProcEvent>) {
    let mut live = rig.live.write().unwrap();
    live.snapshot = snapshot(ts, 1, 4);
    live.events = events;
}

#[test]
fn events_of_skipped_samples_still_reach_a_slow_client() {
    let rig = rig();
    publish(&rig, 100.0, vec![numbered_event(1, 100.0)]);
    let mut client = rig.connect();
    // The client wants a sample every 2 s; the collector samples every 0.5 s.
    client
        .send(&Request::Subscribe { interval_ms: 2000 })
        .unwrap();
    let (first, _, events) = wait_live(&mut client);
    assert_eq!(first.system.ts, 100.0);
    assert_eq!(events, vec![numbered_event(1, 100.0)]);

    // Three samples that are not due yet, then the one that is. The server looks for a new
    // sample every 150 ms, so each one is given time to be seen.
    for (ts, pid) in [(100.5, 2), (101.0, 3), (101.5, 4), (102.0, 5)] {
        publish(&rig, ts, vec![numbered_event(pid, ts)]);
        thread::sleep(Duration::from_millis(450));
    }
    let (snap, _, events) = wait_live(&mut client);
    assert_eq!(snap.system.ts, 102.0);
    let pids: Vec<u32> = events.iter().map(|e| e.pid).collect();
    assert_eq!(pids, vec![2, 3, 4, 5], "every event since the last frame");

    // They are sent once: the next frame does not repeat them.
    publish(&rig, 104.0, vec![numbered_event(6, 104.0)]);
    let (_, _, events) = wait_live(&mut client);
    assert_eq!(events.iter().map(|e| e.pid).collect::<Vec<_>>(), vec![6]);
}

#[test]
fn status_request_returns_the_collector_status() {
    let rig = rig();
    rig.live.write().unwrap().status = CollectorStatus {
        pid: 4242,
        interval_ms: 5000,
        warnings: vec!["autostart_hash_changed".into()],
        ..CollectorStatus::default()
    };
    let mut client = rig.connect();
    match client.request(&Request::Status).unwrap() {
        Response::Status(status) => {
            assert_eq!(status.pid, 4242);
            assert_eq!(status.warnings, vec!["autostart_hash_changed".to_string()]);
        }
        other => panic!("unexpected reply {other:?}"),
    }
}

// ------------------------------------------------------------------------------- limits

#[test]
fn slow_client_does_not_block_collector() {
    // 6000 processes: one frame is far larger than the socket buffers.
    let rig = rig_with(|c| c.write_timeout = Duration::from_millis(300));
    rig.live.write().unwrap().snapshot = snapshot(1.0, 6000, 200);

    // The sampling loop of the collector, simulated: it publishes a new state every 20 ms and
    // notes the longest pause between two publications.
    let stop = Arc::new(AtomicBool::new(false));
    let worst_gap_ms = Arc::new(AtomicU64::new(0));
    let publisher = {
        let (live, stop, worst) = (rig.live.clone(), stop.clone(), worst_gap_ms.clone());
        thread::spawn(move || {
            let mut last = Instant::now();
            let mut ts = 2.0;
            while !stop.load(Ordering::SeqCst) {
                live.write().unwrap().snapshot.system.ts = ts;
                ts += 1.0;
                let now = Instant::now();
                worst.fetch_max((now - last).as_millis() as u64, Ordering::SeqCst);
                last = now;
                thread::sleep(Duration::from_millis(20));
            }
        })
    };

    // A client that subscribes and never reads.
    let mut stuck = rig.connect();
    stuck
        .send(&Request::Subscribe { interval_ms: 1000 })
        .unwrap();
    assert!(
        wait_until(Duration::from_secs(10), || rig.server.client_count() == 0),
        "the client that never reads is disconnected"
    );
    stop.store(true, Ordering::SeqCst);
    publisher.join().unwrap();
    assert!(
        worst_gap_ms.load(Ordering::SeqCst) < 250,
        "the sampling loop was delayed by {} ms",
        worst_gap_ms.load(Ordering::SeqCst)
    );
    // Its subscription no longer holds the cadence down.
    assert_eq!(rig.cadence.load(Ordering::SeqCst), 5000);
}

#[test]
fn ninth_client_is_refused() {
    let rig = rig();
    let clients: Vec<IpcClient> = (0..MAX_CLIENTS).map(|_| rig.connect()).collect();
    assert_eq!(MAX_CLIENTS, 8);
    assert!(wait_until(Duration::from_secs(2), || rig
        .server
        .client_count()
        == MAX_CLIENTS));
    match IpcClient::connect(&rig.endpoint, &genuine()) {
        Err(IpcError::Refused(_)) => {}
        Ok(_) => panic!("the ninth client must be refused"),
        Err(e) => panic!("unexpected error {e}"),
    }
    // A place frees up: a new client is accepted again.
    drop(clients);
    assert!(
        wait_until(Duration::from_secs(3), || IpcClient::connect(
            &rig.endpoint,
            &genuine()
        )
        .is_ok()),
        "a client is accepted once others left"
    );
}

#[test]
fn garbage_from_a_client_drops_only_that_client() {
    let rig = rig();
    let mut good = rig.connect();
    let mut stream = connect_stream(&rig.endpoint).unwrap();
    stream.write_all(&[0xff; 64]).unwrap();
    assert!(wait_until(Duration::from_secs(2), || rig
        .server
        .client_count()
        == 1));
    assert!(matches!(
        good.request(&Request::Status).unwrap(),
        Response::Status(_)
    ));
}

// ------------------------------------------------------------------------------- requests

#[test]
fn maintenance_now_runs_once() {
    let rig = rig();
    // The collector loop, simulated: it consumes the flag and records the outcome.
    let runs = Arc::new(AtomicU32::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let worker = {
        let (flag, log, runs, stop) = (
            rig.maintenance_now.clone(),
            rig.log.clone(),
            runs.clone(),
            stop.clone(),
        );
        thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                if flag.swap(false, Ordering::SeqCst) {
                    runs.fetch_add(1, Ordering::SeqCst);
                    log.record(Ok(MaintenanceReport {
                        purged_rows: 12,
                        size_bytes: 3456,
                    }));
                }
                thread::sleep(Duration::from_millis(5));
            }
        })
    };
    let mut client = rig.connect();
    match client.request(&Request::MaintenanceNow).unwrap() {
        Response::MaintenanceDone(report) => {
            assert_eq!(report.purged_rows, 12);
            assert_eq!(report.size_bytes, 3456);
        }
        other => panic!("unexpected reply {other:?}"),
    }
    thread::sleep(Duration::from_millis(200));
    stop.store(true, Ordering::SeqCst);
    worker.join().unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 1, "exactly one maintenance");
    assert!(!rig.maintenance_now.load(Ordering::SeqCst));
}

#[test]
fn maintenance_failure_is_reported_to_the_client() {
    let rig = rig();
    let worker = {
        let (flag, log) = (rig.maintenance_now.clone(), rig.log.clone());
        thread::spawn(move || {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(5) {
                if flag.swap(false, Ordering::SeqCst) {
                    log.record(Err("history database is not available".into()));
                    return;
                }
                thread::sleep(Duration::from_millis(5));
            }
        })
    };
    let mut client = rig.connect();
    match client.request(&Request::MaintenanceNow).unwrap() {
        Response::Error(message) => assert!(message.contains("not available"), "{message}"),
        other => panic!("unexpected reply {other:?}"),
    }
    worker.join().unwrap();
}

#[test]
fn ipc_maintenance_runner_forwards_both_requests() {
    let reloads = Arc::new(AtomicU32::new(0));
    let rig = rig_with(|c| {
        let reloads = reloads.clone();
        c.reload_settings = Arc::new(move || {
            reloads.fetch_add(1, Ordering::SeqCst);
            Settings::default()
        });
    });
    let worker = {
        let (flag, log) = (rig.maintenance_now.clone(), rig.log.clone());
        thread::spawn(move || {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(5) {
                if flag.swap(false, Ordering::SeqCst) {
                    log.record(Ok(MaintenanceReport {
                        purged_rows: 1,
                        size_bytes: 2,
                    }));
                    return;
                }
                thread::sleep(Duration::from_millis(5));
            }
        })
    };
    let runner = IpcMaintenance::new(rig.endpoint.clone(), genuine());
    let report = runner.run_now().unwrap();
    assert_eq!(report.purged_rows, 1);
    runner.reload_settings().unwrap();
    assert_eq!(reloads.load(Ordering::SeqCst), 1);
    worker.join().unwrap();
}

#[test]
fn reload_settings_changes_retention() {
    let light = RetentionPolicy::preset(Preset::Light);
    let long_term = RetentionPolicy::preset(Preset::LongTerm);
    assert_ne!(light, long_term);
    let on_disk = Arc::new(RwLock::new(Settings {
        retention: light.clone(),
        ..Settings::default()
    }));
    let rig = {
        let on_disk = on_disk.clone();
        rig_with(move |c| {
            c.reload_settings = Arc::new(move || on_disk.read().unwrap().clone());
        })
    };
    rig.settings.write().unwrap().retention = light.clone();

    on_disk.write().unwrap().retention = long_term.clone();
    on_disk.write().unwrap().background_interval_ms = 7000;
    let mut client = rig.connect();
    let reply = client.request(&Request::ReloadSettings).unwrap();
    assert!(matches!(reply, Response::Status(_)), "got {reply:?}");
    assert_eq!(rig.settings.read().unwrap().retention, long_term);
    // The slow cadence follows the new background interval.
    assert!(wait_until(Duration::from_secs(2), || rig
        .cadence
        .load(Ordering::SeqCst)
        == 7000));
}

// ------------------------------------------------------------------------------- socket

#[cfg(unix)]
#[test]
fn stale_socket_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let endpoint = Endpoint::in_dir(dir.path(), "kernelpulse-stale");
    let path = endpoint.socket_path().unwrap().to_path_buf();
    // A crashed collector leaves its socket file behind: bind, then drop without unlinking.
    {
        let _listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    }
    assert!(path.exists(), "the stale socket is on disk");

    let settings = Settings::default();
    let mut config = ServerConfig::new(
        Arc::new(RwLock::new(LiveState::default())),
        Arc::new(AtomicU32::new(5000)),
        Arc::new(RwLock::new(settings)),
        Arc::new(AtomicBool::new(false)),
    );
    config.endpoint = endpoint.clone();
    let _server = IpcServer::start(config).expect("a stale socket does not block the start");
    IpcClient::connect(&endpoint, &genuine()).expect("the new server answers");
}

#[cfg(unix)]
#[test]
fn a_live_socket_is_not_taken_over() {
    let rig = rig();
    let mut config = ServerConfig::new(
        Arc::new(RwLock::new(LiveState::default())),
        Arc::new(AtomicU32::new(5000)),
        Arc::new(RwLock::new(Settings::default())),
        Arc::new(AtomicBool::new(false)),
    );
    config.endpoint = rig.endpoint.clone();
    assert!(
        IpcServer::start(config).is_err(),
        "a second server must not steal the socket of a running one"
    );
    // The first one still works.
    rig.connect();
}

#[cfg(unix)]
#[test]
fn socket_permissions_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;

    // Without a runtime directory: a private fallback directory (0700) holds the socket (0600).
    let tmp = tempfile::tempdir().unwrap();
    let tmp_path = tmp.path().to_string_lossy().to_string();
    let env = |key: &str| (key == "TMPDIR").then(|| tmp_path.clone());
    let endpoint = Endpoint::for_user(&env);
    let path = endpoint.socket_path().unwrap().to_path_buf();
    assert!(path.starts_with(tmp.path()), "{}", path.display());
    let mut config = ServerConfig::new(
        Arc::new(RwLock::new(LiveState::default())),
        Arc::new(AtomicU32::new(5000)),
        Arc::new(RwLock::new(Settings::default())),
        Arc::new(AtomicBool::new(false)),
    );
    config.endpoint = endpoint.clone();
    let _server = IpcServer::start(config).unwrap();
    assert_eq!(mode(&path), 0o600, "socket file");
    assert_eq!(mode(path.parent().unwrap()), 0o700, "fallback directory");

    // With a runtime directory, the socket goes straight into it.
    let runtime = tempfile::tempdir().unwrap();
    let runtime_path = runtime.path().to_string_lossy().to_string();
    let env = |key: &str| (key == "XDG_RUNTIME_DIR").then(|| runtime_path.clone());
    let endpoint = Endpoint::for_user(&env);
    let path = endpoint.socket_path().unwrap().to_path_buf();
    assert_eq!(path.parent().unwrap(), runtime.path());
    let mut config = ServerConfig::new(
        Arc::new(RwLock::new(LiveState::default())),
        Arc::new(AtomicU32::new(5000)),
        Arc::new(RwLock::new(Settings::default())),
        Arc::new(AtomicBool::new(false)),
    );
    config.endpoint = endpoint;
    let _second = IpcServer::start(config).unwrap();
    assert_eq!(mode(&path), 0o600);
}

#[test]
fn endpoint_name_embeds_the_user_key() {
    let endpoint = Endpoint::for_user(&|_| None);
    let key = kernelpulse_core::platform::user::current_user_key();
    assert_eq!(endpoint.name(), format!("kernelpulse-{key}"));
}

#[cfg(unix)]
#[test]
fn relative_tmpdir_is_not_used_for_the_socket() {
    // A relative folder would be resolved against the working directory of each process, so the
    // collector and the interface would look for different sockets.
    let env = |key: &str| (key == "TMPDIR").then(|| "relative/tmp".to_string());
    let endpoint = Endpoint::for_user(&env);
    let path = endpoint.socket_path().unwrap();
    assert!(path.is_absolute(), "{} is not absolute", path.display());
    assert!(
        path.starts_with("/tmp"),
        "{} is not in /tmp",
        path.display()
    );

    // A relative runtime folder is ignored as well.
    let env = |key: &str| (key == "XDG_RUNTIME_DIR").then(|| "run".to_string());
    let path = Endpoint::for_user(&env)
        .socket_path()
        .unwrap()
        .to_path_buf();
    assert!(path.is_absolute(), "{} is not absolute", path.display());

    // An absolute temporary folder is honoured.
    let env = |key: &str| (key == "TMPDIR").then(|| "/var/tmp".to_string());
    let path = Endpoint::for_user(&env)
        .socket_path()
        .unwrap()
        .to_path_buf();
    assert!(path.starts_with("/var/tmp"), "{}", path.display());
}

// ------------------------------------------------------------------------------- R6

#[test]
fn client_accepts_genuine_collector() {
    let rig = rig();
    // The server runs in this process, and the policy expects this very executable.
    let client = IpcClient::connect(&rig.endpoint, &genuine()).expect("accepted");
    assert!(
        !client.collector_version().is_empty(),
        "Hello was exchanged"
    );
}

#[test]
fn client_rejects_server_with_unexpected_executable() {
    let rig = rig();
    let policy = PeerPolicy::path_only([PathBuf::from("/definitely/not/the/collector")]);
    let err = IpcClient::connect(&rig.endpoint, &policy).expect_err("refused");
    assert!(matches!(err, IpcError::UntrustedPeer { .. }), "got {err:?}");
    // Not a single byte was sent to the unknown program (no Hello).
    thread::sleep(Duration::from_millis(300));
    assert_eq!(rig.server.bytes_received(), 0);
}

/// Asks the system who the server is, but answers for the hash itself: hashing the whole test
/// binary (hundreds of MiB once instrumented) would make the tests crawl.
struct KnownHash(String);

impl PeerInspector for KnownHash {
    fn server_pid(&self, stream: &Stream) -> Option<u32> {
        SystemInspector.server_pid(stream)
    }

    fn exe_path(&self, pid: u32) -> Option<PathBuf> {
        SystemInspector.exe_path(pid)
    }

    fn sha256_of(&self, _exe: &Path) -> std::io::Result<String> {
        Ok(self.0.clone())
    }
}

#[test]
fn client_rejects_peer_with_wrong_hash() {
    let rig = rig();
    let policy = PeerPolicy {
        expected: vec![ExpectedPeer {
            exe: std::env::current_exe().unwrap(),
            sha256: Some("0".repeat(64)),
        }],
    };
    let hash = "a1".repeat(32);
    let err =
        IpcClient::connect_with(&rig.endpoint, &policy, &KnownHash(hash)).expect_err("refused");
    assert!(matches!(err, IpcError::UntrustedPeer { .. }), "got {err:?}");
    thread::sleep(Duration::from_millis(300));
    assert_eq!(rig.server.bytes_received(), 0);
}

#[test]
fn client_accepts_peer_with_matching_hash() {
    let rig = rig();
    let policy = PeerPolicy {
        expected: vec![ExpectedPeer {
            exe: std::env::current_exe().unwrap(),
            sha256: Some("A1".repeat(32)),
        }],
    };
    // The comparison ignores the case of the hex digits.
    let hash = "a1".repeat(32);
    IpcClient::connect_with(&rig.endpoint, &policy, &KnownHash(hash)).expect("the hash matches");
}

/// The interface sits in `dir`, so the neighbour collector is `dir/kernelpulse-collector`; the
/// autostart record registers this very test executable (where the server runs) elsewhere.
fn registered_elsewhere(dir: &Path, sha256: &str) -> PeerPolicy {
    PeerPolicy::for_gui_at(
        &dir.join("kernelpulse"),
        Some(AutostartRecord {
            exe: std::env::current_exe().unwrap(),
            sha256: sha256.to_string(),
        }),
    )
}

#[test]
fn client_rejects_registered_collector_with_wrong_hash_at_other_path() {
    let rig = rig();
    let dir = tempfile::tempdir().unwrap();
    // The registered collector is not the neighbour, but its recorded hash still applies to it.
    let policy = registered_elsewhere(dir.path(), &"0".repeat(64));
    let hash = "a1".repeat(32);
    let err =
        IpcClient::connect_with(&rig.endpoint, &policy, &KnownHash(hash)).expect_err("refused");
    assert!(matches!(err, IpcError::UntrustedPeer { .. }), "got {err:?}");
    thread::sleep(Duration::from_millis(300));
    assert_eq!(rig.server.bytes_received(), 0);
}

#[test]
fn client_accepts_registered_collector_with_matching_hash_at_other_path() {
    let rig = rig();
    let dir = tempfile::tempdir().unwrap();
    let policy = registered_elsewhere(dir.path(), &"A1".repeat(32));
    let hash = "a1".repeat(32);
    IpcClient::connect_with(&rig.endpoint, &policy, &KnownHash(hash))
        .expect("the hash of the registered collector matches");
}

#[test]
fn sha256_file_matches_the_known_vector() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("abc.bin");
    std::fs::write(&file, b"abc").unwrap();
    assert_eq!(
        sha256_file(&file).unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn peer_policy_lists_the_neighbour_collector_and_the_registered_one() {
    let dir = tempfile::tempdir().unwrap();
    let gui = dir.path().join("kernelpulse");
    let collector_name = if cfg!(windows) {
        "kernelpulse-collector.exe"
    } else {
        "kernelpulse-collector"
    };
    let neighbour = dir.path().join(collector_name);
    let registered = PathBuf::from("/opt/kernelpulse/other-collector");

    // No registration: only the neighbour, no hash.
    let policy = PeerPolicy::for_gui_at(&gui, None);
    assert_eq!(policy.expected, vec![ExpectedPeer::path_only(&neighbour)]);

    // A registration elsewhere: both paths; the recorded hash belongs to the registered file
    // alone, the neighbour has none.
    let record = AutostartRecord {
        exe: registered.clone(),
        sha256: "AB".repeat(32),
    };
    let policy = PeerPolicy::for_gui_at(&gui, Some(record));
    assert_eq!(
        policy.expected,
        vec![
            ExpectedPeer::path_only(&neighbour),
            ExpectedPeer {
                exe: registered,
                sha256: Some("ab".repeat(32)),
            },
        ]
    );

    // A registration of the neighbour itself: its hash is expected.
    let record = AutostartRecord {
        exe: neighbour.clone(),
        sha256: "cd".repeat(32),
    };
    let policy = PeerPolicy::for_gui_at(&gui, Some(record));
    assert_eq!(
        policy.expected,
        vec![ExpectedPeer {
            exe: neighbour,
            sha256: Some("cd".repeat(32)),
        }]
    );
}

#[cfg(target_os = "linux")]
#[test]
fn exe_path_of_current_process_is_current_exe() {
    let found = kernelpulse_core::platform::peer_cred::exe_path_of(std::process::id()).unwrap();
    assert_eq!(
        found.canonicalize().unwrap(),
        std::env::current_exe().unwrap().canonicalize().unwrap()
    );
}

// ---------------------------------------------------------------------- I/O deadlines
//
// Named pipes (Windows) have no read/write timeouts: the transport bounds every operation with
// a watchdog that cancels the pending I/O at the deadline. The watchdog is plain code, tested
// here with a stand-in for the cancellation of the pipe.

mod io_deadlines {
    use std::io;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use kernelpulse_core::ipc::transport::watchdog::{Cancel, Watchdog};

    /// Cancels by sending a message to the channel the "blocked read" waits on; the first
    /// `ignored` calls do nothing (a cancellation that lands before the operation started).
    struct ChannelCancel {
        tx: Mutex<mpsc::Sender<()>>,
        calls: Arc<AtomicUsize>,
        ignored: usize,
    }

    impl Cancel for ChannelCancel {
        fn cancel(&self) {
            let n = self.calls.fetch_add(1, Ordering::SeqCst);
            if n >= self.ignored {
                let _ = self.tx.lock().unwrap().send(());
            }
        }
    }

    fn rig(ignored: usize) -> (Watchdog, mpsc::Receiver<()>, Arc<AtomicUsize>) {
        let (tx, rx) = mpsc::channel();
        let calls = Arc::new(AtomicUsize::new(0));
        let watchdog = Watchdog::spawn(ChannelCancel {
            tx: Mutex::new(tx),
            calls: calls.clone(),
            ignored,
        })
        .unwrap();
        (watchdog, rx, calls)
    }

    #[test]
    fn watchdog_cancels_a_blocked_operation_at_the_deadline() {
        let (watchdog, rx, _) = rig(0);
        let started = Instant::now();
        let armed = watchdog.arm(Duration::from_millis(80));
        // The "read": blocks until the cancellation arrives.
        rx.recv_timeout(Duration::from_secs(5))
            .expect("the watchdog cancelled the operation");
        let elapsed = started.elapsed();
        assert!(armed.fired());
        assert!(
            elapsed >= Duration::from_millis(70),
            "not before the deadline: {elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_secs(2),
            "soon after it: {elapsed:?}"
        );
    }

    #[test]
    fn watchdog_stays_quiet_when_the_operation_finishes_in_time() {
        let (watchdog, _rx, calls) = rig(0);
        let armed = watchdog.arm(Duration::from_millis(100));
        assert!(!armed.fired());
        let result = armed.finish(Ok(7usize));
        assert_eq!(result.unwrap(), 7);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            0,
            "a disarmed deadline never fires"
        );
    }

    #[test]
    fn watchdog_repeats_a_cancellation_that_landed_before_the_operation() {
        let (watchdog, rx, calls) = rig(2);
        let _armed = watchdog.arm(Duration::from_millis(30));
        rx.recv_timeout(Duration::from_secs(5))
            .expect("the cancellation is repeated until the operation ends");
        assert!(calls.load(Ordering::SeqCst) >= 3);
    }

    #[test]
    fn watchdog_rearms_for_every_operation() {
        let (watchdog, rx, calls) = rig(0);
        let first = watchdog.arm(Duration::from_millis(40));
        assert_eq!(first.finish(Ok(())).ok(), Some(()));
        // A second, longer operation is not hit by the first deadline.
        let second = watchdog.arm(Duration::from_millis(400));
        assert!(rx.recv_timeout(Duration::from_millis(150)).is_err());
        assert!(!second.fired());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn finish_reports_a_cancelled_operation_as_timed_out() {
        let (watchdog, rx, _) = rig(0);
        let armed = watchdog.arm(Duration::from_millis(20));
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        // Whatever error the system gives for a cancelled operation, the caller sees a timeout.
        let err = armed
            .finish::<usize>(Err(io::Error::from_raw_os_error(995)))
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn finish_keeps_a_result_that_completed_despite_the_cancellation() {
        let (watchdog, rx, _) = rig(0);
        let armed = watchdog.arm(Duration::from_millis(20));
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(armed.finish(Ok(3usize)).unwrap(), 3);
    }

    #[test]
    fn finish_keeps_the_errors_of_an_operation_that_was_not_cancelled() {
        let (watchdog, _rx, _) = rig(0);
        let armed = watchdog.arm(Duration::from_secs(5));
        let err = armed
            .finish::<usize>(Err(io::ErrorKind::BrokenPipe.into()))
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
    }

    #[test]
    fn dropping_the_watchdog_ends_its_thread_promptly() {
        let (watchdog, _rx, calls) = rig(0);
        let armed = watchdog.arm(Duration::from_millis(50));
        drop(armed);
        let started = Instant::now();
        drop(watchdog);
        assert!(started.elapsed() < Duration::from_secs(1));
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }
}
