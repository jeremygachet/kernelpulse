//! The rows waiting in the write buffer of the collector, over IPC (W5): `Request::Pending`,
//! `Request::FlushNow`, protocol version 2, and the curves extended with the waiting rows.
//!
//! The collector side is a fake buffer (`FakeBuffer`): the real one is covered end to end by
//! `kernelpulse-collector/tests/ipc.rs`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use kernelpulse_core::analyzer::{Anomaly, AnomalyKind, Severity};
use kernelpulse_core::config::Settings;
use kernelpulse_core::history::buffer::PendingRow;
use kernelpulse_core::history::curve::{CurvePoint, Measure};
use kernelpulse_core::history::store::Store;
use kernelpulse_core::history::store::persist::ProcessRow;
use kernelpulse_core::ipc::client::{
    IpcClient, IpcWriteControl, PeerInspector, PeerPolicy, SystemInspector, is_replaced_collector,
    is_version_mismatch,
};
use kernelpulse_core::ipc::server::{IpcServer, PendingSource, ServerConfig};
use kernelpulse_core::ipc::transport::{
    self, Endpoint, FrameReader, IpcError, connect_stream, read_frame, write_frame,
};
use kernelpulse_core::ipc::{
    FlushReport, LiveState, MAX_PENDING_BYTES, MAX_PENDING_ROWS, PROTO_VERSION, PendingInfo,
    Request, Response, WriteControl,
};
use kernelpulse_core::model::{ProcEvent, ProcEventKind, SystemStats};

const T0: f64 = 1_700_000_000.0;

// ------------------------------------------------------------------------------- fixtures

fn system_row(ts: f64, cpu: f32, mem_used: u64) -> PendingRow {
    PendingRow::System(SystemStats {
        ts,
        cpu_total: cpu,
        mem_used,
        mem_total: 8 << 30,
        ..SystemStats::default()
    })
}

fn process_row(pid: u32, name: &str, cpu: f32, mem: u64) -> ProcessRow {
    ProcessRow {
        pid,
        name: name.to_string(),
        cpu,
        mem,
        read_bps: 0.0,
        write_bps: 0.0,
    }
}

fn event_row(ts: f64, cmd: &str) -> PendingRow {
    PendingRow::Event(ProcEvent {
        ts,
        pid: 4242,
        name: "worker".into(),
        kind: ProcEventKind::Started,
        lifetime: 0.0,
        cmd: cmd.into(),
    })
}

fn anomaly_row(since: f64) -> PendingRow {
    PendingRow::Anomaly(Anomaly {
        pid: 7,
        name: "rustc".into(),
        kind: AnomalyKind::SustainedCpu,
        severity: Severity::Warning,
        message: "250 % of one core".into(),
        since,
    })
}

fn info(rows: u64) -> PendingInfo {
    PendingInfo {
        rows,
        bytes: rows * 100,
        since_ts: T0,
        next_flush_ts: T0 + 300.0,
        dropped_total: 3,
        last_error: None,
    }
}

/// The write buffer of a collector, simulated: it counts what it is asked for.
struct FakeBuffer {
    rows: Mutex<Vec<PendingRow>>,
    info: Mutex<PendingInfo>,
    flush_result: Mutex<Result<FlushReport, String>>,
    info_calls: AtomicUsize,
    visits: AtomicUsize,
    flushes: AtomicUsize,
}

impl FakeBuffer {
    fn new(rows: Vec<PendingRow>) -> Arc<Self> {
        let n = rows.len() as u64;
        Arc::new(Self {
            rows: Mutex::new(rows),
            info: Mutex::new(info(n)),
            flush_result: Mutex::new(Ok(FlushReport {
                rows_written: n,
                at_ts: T0 + 30.0,
            })),
            info_calls: AtomicUsize::new(0),
            visits: AtomicUsize::new(0),
            flushes: AtomicUsize::new(0),
        })
    }

    fn requests(&self) -> usize {
        self.info_calls.load(Ordering::SeqCst)
            + self.visits.load(Ordering::SeqCst)
            + self.flushes.load(Ordering::SeqCst)
    }
}

impl WriteControl for FakeBuffer {
    fn pending(&self) -> anyhow::Result<PendingInfo> {
        self.info_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.info.lock().unwrap().clone())
    }

    fn flush_now(&self) -> anyhow::Result<FlushReport> {
        self.flushes.fetch_add(1, Ordering::SeqCst);
        self.flush_result
            .lock()
            .unwrap()
            .clone()
            .map_err(|e| anyhow::anyhow!(e))
    }
}

impl PendingSource for FakeBuffer {
    fn visit_rows(&self, visit: &mut dyn FnMut(&PendingRow) -> bool) {
        self.visits.fetch_add(1, Ordering::SeqCst);
        for row in self.rows.lock().unwrap().iter() {
            if !visit(row) {
                break;
            }
        }
    }
}

fn genuine() -> PeerPolicy {
    PeerPolicy::path_only([std::env::current_exe().unwrap()])
}

fn foreign() -> PeerPolicy {
    PeerPolicy::path_only([std::path::PathBuf::from("/definitely/not/the/collector")])
}

fn private_endpoint(dir: &Path) -> Endpoint {
    let name = format!(
        "kernelpulse-test-{}",
        dir.file_name().unwrap().to_string_lossy()
    );
    Endpoint::in_dir(dir, &name)
}

fn config_for(endpoint: &Endpoint, buffer: Option<Arc<FakeBuffer>>) -> ServerConfig {
    let mut config = ServerConfig::new(
        Arc::new(RwLock::new(LiveState::default())),
        Arc::new(AtomicU32::new(5000)),
        Arc::new(RwLock::new(Settings::default())),
        Arc::new(AtomicBool::new(false)),
    );
    config.endpoint = endpoint.clone();
    config.write_buffer = buffer.map(|b| b as Arc<dyn PendingSource>);
    config
}

/// A server whose write buffer is `buffer`.
struct Rig {
    // Field order is drop order: the server goes first, its folder last.
    server: IpcServer,
    _dir: tempfile::TempDir,
    endpoint: Endpoint,
    buffer: Arc<FakeBuffer>,
}

fn rig(rows: Vec<PendingRow>) -> Rig {
    rig_with(rows, |_| {})
}

fn rig_with(rows: Vec<PendingRow>, tweak: impl FnOnce(&mut ServerConfig)) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let endpoint = private_endpoint(dir.path());
    let buffer = FakeBuffer::new(rows);
    let mut config = config_for(&endpoint, Some(buffer.clone()));
    tweak(&mut config);
    let server = IpcServer::start(config).expect("the server starts");
    Rig {
        server,
        _dir: dir,
        endpoint,
        buffer,
    }
}

impl Rig {
    fn connect(&self) -> IpcClient {
        IpcClient::connect(&self.endpoint, &genuine()).expect("a genuine client connects")
    }

    fn control(&self) -> IpcWriteControl {
        IpcWriteControl::new(self.endpoint.clone(), genuine())
    }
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

/// A collector of an older version: it greets with `answer` whatever it is sent, then closes.
struct OldCollector {
    _dir: tempfile::TempDir,
    endpoint: Endpoint,
    greeted: Arc<AtomicUsize>,
}

fn old_collector(answer: Response) -> OldCollector {
    let dir = tempfile::tempdir().unwrap();
    let endpoint = private_endpoint(dir.path());
    let listener = transport::bind(&endpoint).unwrap();
    let greeted = Arc::new(AtomicUsize::new(0));
    {
        let greeted = greeted.clone();
        thread::spawn(move || {
            while let Ok(mut stream) = transport::accept(&listener) {
                let _ = stream.set_recv_timeout(Some(Duration::from_secs(2)));
                let mut reader = FrameReader::default();
                if let Ok(Some(Request::Hello { .. })) = reader.next::<Request, _>(&mut stream) {
                    greeted.fetch_add(1, Ordering::SeqCst);
                }
                let _ = write_frame(&mut stream, &answer);
            }
        });
    }
    OldCollector {
        _dir: dir,
        endpoint,
        greeted,
    }
}

/// What a collector speaking protocol 1 answers to the greeting of a version-2 interface.
fn refused_by_version_1() -> Response {
    Response::Refused {
        reason: format!("unsupported protocol version {PROTO_VERSION} (this collector speaks 1)"),
    }
}

fn ask_pending(client: &mut IpcClient, since_ts: f64) -> (PendingInfo, Vec<PendingRow>, bool) {
    match client.request(&Request::Pending { since_ts }).unwrap() {
        Response::Pending {
            info,
            rows,
            truncated,
        } => (info, rows, truncated),
        other => panic!("unexpected reply {other:?}"),
    }
}

// ------------------------------------------------------------------------------- Pending

#[test]
fn pending_returns_buffered_rows() {
    let rows = vec![
        system_row(T0, 10.0, 1 << 30),
        event_row(T0 + 1.0, "worker --serve"),
        PendingRow::Processes {
            ts: T0 + 5.0,
            rows: vec![process_row(1, "a", 1.0, 10), process_row(2, "b", 2.0, 20)],
        },
        anomaly_row(T0 + 6.0),
        system_row(T0 + 10.0, 20.0, 2 << 30),
    ];
    let rig = rig(rows.clone());
    let mut client = rig.connect();

    let (info, got, truncated) = ask_pending(&mut client, 0.0);
    assert_eq!(got, rows, "every waiting row, oldest first");
    assert!(!truncated);
    assert_eq!(info.rows, 5);
    assert_eq!(info.dropped_total, 3);

    // Only the rows from `since_ts` on.
    let (_, got, _) = ask_pending(&mut client, T0 + 5.0);
    assert_eq!(got, rows[2..].to_vec());

    // Through the write control of the interface.
    let control = rig.control();
    let pending = control.pending_rows(T0 + 6.0).unwrap();
    assert_eq!(pending.rows, rows[3..].to_vec());
    assert_eq!(pending.info.rows, 5);
    assert!(!pending.truncated);

    // The status line only needs the counts: no row travels for it.
    let info_only = control.pending().unwrap();
    assert_eq!(info_only.rows, 5);
    assert_eq!(info_only.next_flush_ts, T0 + 300.0);
}

#[test]
fn pending_without_a_write_buffer_is_an_error_not_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let endpoint = private_endpoint(dir.path());
    let _server = IpcServer::start(config_for(&endpoint, None)).unwrap();
    let mut client = IpcClient::connect(&endpoint, &genuine()).unwrap();
    let reply = client.request(&Request::Pending { since_ts: 0.0 }).unwrap();
    assert!(matches!(reply, Response::Error(_)), "got {reply:?}");
    let reply = client.request(&Request::FlushNow).unwrap();
    assert!(matches!(reply, Response::Error(_)), "got {reply:?}");
    // The connection still serves.
    assert!(matches!(
        client.request(&Request::Status).unwrap(),
        Response::Status(_)
    ));
}

#[test]
fn pending_response_is_size_capped() {
    // More internal rows than the cap: per-process windows of 400 processes.
    let windows: Vec<PendingRow> = (0..20)
        .map(|i| PendingRow::Processes {
            ts: T0 + f64::from(i),
            rows: (0..400)
                .map(|p| process_row(p, &format!("proc-{p}"), 1.0, 1 << 20))
                .collect(),
        })
        .collect();
    let by_rows = rig(windows.clone());
    let mut client = by_rows.connect();
    let (_, got, truncated) = ask_pending(&mut client, 0.0);
    let count: usize = got.iter().map(PendingRow::row_count).sum();
    assert!(truncated, "the answer says it was cut");
    assert!(count <= MAX_PENDING_ROWS, "{count} rows sent");
    assert!(count > 0);
    assert_eq!(got[..], windows[..got.len()], "the oldest rows, in order");

    // More bytes than the cap: long (already masked) command lines.
    let long: Vec<PendingRow> = (0..400)
        .map(|i| event_row(T0 + f64::from(i), &"x".repeat(4096)))
        .collect();
    let rig = rig(long);
    let mut client = rig.connect();
    let (_, got, truncated) = ask_pending(&mut client, 0.0);
    assert!(truncated);
    let bytes: usize = got
        .iter()
        .map(|r| postcard::to_stdvec(r).unwrap().len())
        .sum();
    assert!(bytes <= MAX_PENDING_BYTES, "{bytes} bytes sent");
    assert!(!got.is_empty());
}

/// W7: fifteen minutes of buffer at twice the rate W6 measured on a busy machine (one window of
/// 45 processes every 30 s, one system row every 10 s, and about 1 420 events with long command
/// lines every 5 min). The events alone are several times the byte cap; the curves of the
/// History view read only the system and process rows, which must reach the newest instant.
#[test]
fn pending_keeps_the_newest_curve_rows_at_fifteen_minutes() {
    let mut rows = Vec::new();
    for k in 0..90 {
        let ts = T0 + 10.0 * f64::from(k);
        rows.push(system_row(ts, 5.0, 1 << 30));
        if k % 3 == 2 {
            rows.push(PendingRow::Processes {
                ts,
                rows: (0..45)
                    .map(|p| process_row(1_000 + p, &format!("proc-{p}"), 1.0, 1 << 20))
                    .collect(),
            });
        }
        for e in 0..47 {
            rows.push(event_row(ts + f64::from(e) * 0.2, &"a".repeat(640)));
        }
    }
    let newest_system = rows
        .iter()
        .rev()
        .find(|r| matches!(r, PendingRow::System(_)))
        .cloned()
        .unwrap();
    let newest_window = rows
        .iter()
        .rev()
        .find(|r| matches!(r, PendingRow::Processes { .. }))
        .cloned()
        .unwrap();
    let curve_rows: Vec<PendingRow> = rows
        .iter()
        .filter(|r| matches!(r, PendingRow::System(_) | PendingRow::Processes { .. }))
        .cloned()
        .collect();
    let rig = rig(rows);
    let pending = rig.control().pending_rows(0.0).unwrap();

    // The bound of the answer still holds.
    assert!(pending.truncated, "the events do not all fit");
    let count: usize = pending.rows.iter().map(PendingRow::row_count).sum();
    let bytes: usize = pending
        .rows
        .iter()
        .map(|r| postcard::to_stdvec(r).unwrap().len())
        .sum();
    assert!(count <= MAX_PENDING_ROWS, "{count} rows sent");
    assert!(bytes <= MAX_PENDING_BYTES, "{bytes} bytes sent");
    // Every curve row is there, up to the newest one.
    assert!(pending.rows.contains(&newest_system), "newest system row");
    assert!(
        pending.rows.contains(&newest_window),
        "newest process window"
    );
    let sent_curve: Vec<&PendingRow> = pending
        .rows
        .iter()
        .filter(|r| matches!(r, PendingRow::System(_) | PendingRow::Processes { .. }))
        .collect();
    assert_eq!(sent_curve.len(), curve_rows.len(), "every curve row");
    // Still in buffer order.
    assert!(
        pending.rows.windows(2).all(|w| w[0].ts() <= w[1].ts()),
        "oldest first"
    );
}

#[test]
fn pending_rows_are_masked_by_the_server_too() {
    // The buffer holds rows already masked by the collector (end to end with the real buffer:
    // `pending_rows_are_redacted` in the collector's tests). A row that reached it unmasked (a
    // bug upstream) still leaves masked.
    let rig = rig(vec![event_row(
        T0,
        "tool --password=hunter2 --token=abcd1234 run",
    )]);
    let pending = rig.control().pending_rows(0.0).unwrap();
    match &pending.rows[..] {
        [PendingRow::Event(e)] => {
            assert!(!e.cmd.contains("hunter2"), "{}", e.cmd);
            assert!(!e.cmd.contains("abcd1234"), "{}", e.cmd);
        }
        other => panic!("unexpected rows {other:?}"),
    }
}

#[test]
fn pending_info_roundtrips_postcard() {
    let full = PendingInfo {
        rows: 312,
        bytes: 31_200,
        since_ts: T0 + 0.5,
        next_flush_ts: T0 + 120.25,
        dropped_total: 40,
        last_error: Some("database or disk is full".into()),
    };
    for value in [full, PendingInfo::default()] {
        let reply = Response::Pending {
            info: value.clone(),
            rows: vec![system_row(T0, 1.0, 2)],
            truncated: true,
        };
        let bytes = postcard::to_stdvec(&reply).unwrap();
        assert_eq!(postcard::from_bytes::<Response>(&bytes).unwrap(), reply);
    }
    // Every kind of row survives the trip.
    let rows = vec![
        system_row(T0, 12.5, 3 << 30),
        PendingRow::Processes {
            ts: T0,
            rows: vec![process_row(9, "nine", 9.5, 99)],
        },
        event_row(T0, "worker"),
        anomaly_row(T0),
    ];
    let bytes = postcard::to_stdvec(&rows).unwrap();
    assert_eq!(
        postcard::from_bytes::<Vec<PendingRow>>(&bytes).unwrap(),
        rows
    );
}

// ------------------------------------------------------------------------------- FlushNow

#[test]
fn flush_now_is_forwarded_and_reported() {
    let rig = rig(vec![system_row(T0, 1.0, 2)]);
    let report = rig.control().flush_now().unwrap();
    assert_eq!(report.rows_written, 1);
    assert_eq!(report.at_ts, T0 + 30.0);
    assert_eq!(rig.buffer.flushes.load(Ordering::SeqCst), 1);

    let mut client = rig.connect();
    match client.request(&Request::FlushNow).unwrap() {
        Response::Flushed(report) => assert_eq!(report.rows_written, 1),
        other => panic!("unexpected reply {other:?}"),
    }
}

#[test]
fn flush_now_error_is_reported_with_cause() {
    let rig = rig(vec![system_row(T0, 1.0, 2)]);
    *rig.buffer.flush_result.lock().unwrap() = Err("database or disk is full".into());
    let error = rig.control().flush_now().expect_err("the write failed");
    assert!(
        format!("{error:#}").contains("database or disk is full"),
        "the cause is kept: {error:#}"
    );
}

// ------------------------------------------------------------------------------- R12

#[test]
fn interface_sends_no_pending_or_flush_to_unverified_peer() {
    let rig = rig(vec![system_row(T0, 1.0, 2)]);
    let control = IpcWriteControl::new(rig.endpoint.clone(), foreign());
    let err = control.pending().expect_err("refused");
    assert!(
        format!("{err:#}").contains("not an expected collector"),
        "{err:#}"
    );
    assert!(control.pending_rows(0.0).is_err());
    assert!(control.flush_now().is_err());
    // Not a single byte reached the unknown program, and it was asked nothing.
    thread::sleep(Duration::from_millis(300));
    assert_eq!(rig.server.bytes_received(), 0);
    assert_eq!(rig.buffer.requests(), 0);
}

#[cfg(unix)]
#[test]
fn pending_socket_stays_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;

    // The server that serves the waiting rows is the same one, on the same private socket.
    let tmp = tempfile::tempdir().unwrap();
    let tmp_path = tmp.path().to_string_lossy().to_string();
    let env = |key: &str| (key == "TMPDIR").then(|| tmp_path.clone());
    let endpoint = Endpoint::for_user(&env);
    let path = endpoint.socket_path().unwrap().to_path_buf();
    let buffer = FakeBuffer::new(vec![system_row(T0, 1.0, 2)]);
    let _server = IpcServer::start(config_for(&endpoint, Some(buffer))).unwrap();
    assert_eq!(mode(&path), 0o600, "socket file");
    assert_eq!(mode(path.parent().unwrap()), 0o700, "private folder");
}

#[test]
fn pending_request_does_not_block_sampling() {
    // A buffer holding about 1 MiB of rows: one answer is far larger than the socket buffers.
    let rows: Vec<PendingRow> = (0..240)
        .map(|i| event_row(T0 + f64::from(i), &"y".repeat(4096)))
        .collect();
    let rig = rig_with(rows, |c| c.write_timeout = Duration::from_millis(300));

    // The collector loop, simulated: it pushes into the same buffer every 20 ms and notes the
    // longest pause between two pushes.
    let stop = Arc::new(AtomicBool::new(false));
    let worst_gap_ms = Arc::new(AtomicU64::new(0));
    let sampler = {
        let (buffer, stop, worst) = (rig.buffer.clone(), stop.clone(), worst_gap_ms.clone());
        thread::spawn(move || {
            let mut last = Instant::now();
            let mut ts = T0 + 1000.0;
            while !stop.load(Ordering::SeqCst) {
                {
                    let mut rows = buffer.rows.lock().unwrap();
                    rows.push(system_row(ts, 1.0, 2));
                    rows.remove(0);
                }
                ts += 1.0;
                let now = Instant::now();
                worst.fetch_max((now - last).as_millis() as u64, Ordering::SeqCst);
                last = now;
                thread::sleep(Duration::from_millis(20));
            }
        })
    };

    // A client that asks again and again and never reads the answers.
    let mut stuck = connect_stream(&rig.endpoint).unwrap();
    write_frame(
        &mut stuck,
        &Request::Hello {
            proto: PROTO_VERSION,
        },
    )
    .unwrap();
    let _: Response = read_frame(&mut stuck).unwrap();
    for _ in 0..4 {
        if write_frame(&mut stuck, &Request::Pending { since_ts: 0.0 }).is_err() {
            break;
        }
    }
    assert!(
        wait_until(Duration::from_secs(10), || rig.server.client_count() == 0),
        "the client that never reads is disconnected"
    );
    stop.store(true, Ordering::SeqCst);
    sampler.join().unwrap();
    assert!(
        worst_gap_ms.load(Ordering::SeqCst) < 250,
        "the collector loop was delayed by {} ms",
        worst_gap_ms.load(Ordering::SeqCst)
    );
}

// ------------------------------------------------------------------------------- R13

/// The next test greets with version 1: it must be one this collector no longer speaks.
#[test]
fn protocol_version_is_past_the_first() {
    assert!(PROTO_VERSION > 1, "{PROTO_VERSION}");
}

#[test]
fn old_client_against_new_collector_is_refused_cleanly() {
    let rig = rig(vec![system_row(T0, 1.0, 2)]);
    // An interface of the previous version greets with protocol 1.
    let mut stream = connect_stream(&rig.endpoint).unwrap();
    write_frame(&mut stream, &Request::Hello { proto: 1 }).unwrap();
    match read_frame::<_, Response>(&mut stream).unwrap() {
        Response::Refused { reason } => {
            assert!(reason.contains("protocol version 1"), "{reason}");
        }
        other => panic!("unexpected reply {other:?}"),
    }
    // Then the connection is closed.
    let after = read_frame::<_, Response>(&mut stream);
    assert!(matches!(after, Err(IpcError::Closed)), "got {after:?}");
    // The collector still serves the current interface, and gave nothing to the old one.
    let mut client = rig.connect();
    let (_, rows, _) = ask_pending(&mut client, 0.0);
    assert_eq!(rows.len(), 1);
    assert_eq!(rig.buffer.visits.load(Ordering::SeqCst), 1);
}

#[test]
fn protocol_mismatch_is_reported_not_fatal() {
    // An older collector refuses the greeting of this interface.
    let old = old_collector(refused_by_version_1());
    let err = IpcClient::connect(&old.endpoint, &genuine()).expect_err("refused");
    assert!(matches!(err, IpcError::Refused(_)), "got {err:?}");
    assert!(is_version_mismatch(&err), "{err:?}");
    assert_eq!(old.greeted.load(Ordering::SeqCst), 1);
    // Through the write control: an error, not a crash.
    let control = IpcWriteControl::new(old.endpoint.clone(), genuine());
    assert!(control.pending().is_err());
    assert!(control.flush_now().is_err());

    // A collector that greets back with another version.
    let other = old_collector(Response::Hello {
        proto: 1,
        collector_version: "0.1.0".into(),
    });
    let err = IpcClient::connect(&other.endpoint, &genuine()).expect_err("refused");
    assert!(matches!(err, IpcError::Protocol(_)), "got {err:?}");
    assert!(is_version_mismatch(&err), "{err:?}");

    // Other refusals are not a version problem.
    let busy = old_collector(Response::Refused {
        reason: "too many clients (at most 8)".into(),
    });
    let err = IpcClient::connect(&busy.endpoint, &genuine()).expect_err("refused");
    assert!(!is_version_mismatch(&err), "{err:?}");
}

/// Asks the system who the server is, but reports `exe` as its program: Linux reads
/// "<path> (deleted)" for a process whose executable was replaced while it runs.
struct RunsFrom(PathBuf);

impl PeerInspector for RunsFrom {
    fn server_pid(&self, stream: &transport::Stream) -> Option<u32> {
        SystemInspector.server_pid(stream)
    }

    fn exe_path(&self, _pid: u32) -> Option<PathBuf> {
        Some(self.0.clone())
    }

    fn sha256_of(&self, _exe: &Path) -> std::io::Result<String> {
        Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "a replaced program cannot be hashed",
        ))
    }
}

#[test]
fn replaced_collector_is_recognised_without_sending_anything() {
    // After an update in place, the collector that kept running reads "<expected> (deleted)":
    // the interface must say "restart the collector", not "unexpected program", and still send
    // it nothing (R6).
    let rig = rig(vec![system_row(T0, 1.0, 2)]);
    let installed = std::env::current_exe().unwrap();
    let mut replaced = installed.clone().into_os_string();
    replaced.push(" (deleted)");
    let err = IpcClient::connect_with(&rig.endpoint, &genuine(), &RunsFrom(replaced.into()))
        .expect_err("a replaced program is not trusted");
    assert!(matches!(err, IpcError::UntrustedPeer { .. }), "got {err:?}");
    assert!(is_replaced_collector(&err), "{err:?}");
    assert!(!is_version_mismatch(&err), "{err:?}");
    thread::sleep(Duration::from_millis(300));
    assert_eq!(rig.server.bytes_received(), 0);
    assert_eq!(rig.buffer.requests(), 0);

    // A replaced program that was never expected stays a foreign program.
    let err = IpcClient::connect_with(
        &rig.endpoint,
        &genuine(),
        &RunsFrom(PathBuf::from("/definitely/not/the/collector (deleted)")),
    )
    .expect_err("refused");
    assert!(!is_replaced_collector(&err), "{err:?}");
    // And so does a foreign program, or the expected one under another name.
    let err = IpcClient::connect(&rig.endpoint, &foreign()).expect_err("refused");
    assert!(!is_replaced_collector(&err), "{err:?}");
    let mut renamed = installed.into_os_string();
    renamed.push(".old");
    let err = IpcClient::connect_with(&rig.endpoint, &genuine(), &RunsFrom(renamed.into()))
        .expect_err("refused");
    assert!(!is_replaced_collector(&err), "{err:?}");
    // Other errors are not a replacement either.
    assert!(!is_replaced_collector(&IpcError::Timeout));
    thread::sleep(Duration::from_millis(300));
    assert_eq!(rig.server.bytes_received(), 0);
}

// ------------------------------------------------------------------------------- curves

/// The system curve as `(ts, cpu, memory)`.
fn system_curve(
    store: &Store,
    since: f64,
    until: f64,
    points: usize,
    pending: &[PendingRow],
) -> Vec<(f64, f64, f64)> {
    flat(store.curve(Measure::System, (since, until), points, pending, &[]))
}

/// The curve of the program "editor", up to now.
fn editor_curve(store: &Store, since: f64, pending: &[PendingRow]) -> Vec<(f64, f64, f64)> {
    let until = kernelpulse_core::model::now_ts();
    flat(store.curve(Measure::Program("editor"), (since, until), 12, pending, &[]))
}

fn flat(curve: anyhow::Result<Vec<CurvePoint>>) -> Vec<(f64, f64, f64)> {
    let point = |p: CurvePoint| (p.ts, p.values[0], p.values[1]);
    curve.unwrap().into_iter().map(point).collect()
}

/// A database with system samples every 10 s from `T0` to `T0 + 590`, CPU 10 %.
fn database_with_samples(dir: &Path) -> Store {
    let mut store = Store::open(&dir.join("history.sqlite3")).unwrap();
    for i in 0..60 {
        store
            .record_system(&SystemStats {
                ts: T0 + f64::from(i) * 10.0,
                cpu_total: 10.0,
                mem_used: 1 << 30,
                ..SystemStats::default()
            })
            .unwrap();
    }
    store
}

#[test]
fn pending_extends_curve_to_now() {
    let dir = tempfile::tempdir().unwrap();
    let store = database_with_samples(dir.path());
    // The last 10 minutes are still in the buffer, at 50 %.
    let pending: Vec<PendingRow> = (60..120)
        .map(|i| system_row(T0 + f64::from(i) * 10.0, 50.0, 2 << 30))
        .collect();
    let (since, until) = (T0, T0 + 1200.0);
    let base = system_curve(&store, since, until, 12, &[]);
    let merged = system_curve(&store, since, until, 12, &pending);
    let last_base = base.last().unwrap().0;
    let last_merged = merged.last().unwrap().0;
    assert!(last_base < T0 + 600.0, "the database stops at {last_base}");
    assert!(
        last_merged > T0 + 1100.0,
        "the curve reaches the newest waiting row: {last_merged}"
    );
    assert!((merged.last().unwrap().1 - 50.0).abs() < 1e-6);
    assert!(merged.len() > base.len());

    // The program curve too (it always ends now).
    let now = kernelpulse_core::model::now_ts();
    let mut store = store;
    store
        .record_process_rows(now - 1200.0, &[process_row(1, "editor", 5.0, 100)])
        .unwrap();
    let pending = vec![PendingRow::Processes {
        ts: now - 50.0,
        rows: vec![
            process_row(1, "editor", 7.0, 300),
            process_row(2, "editor", 1.0, 100),
            process_row(3, "other", 90.0, 1),
        ],
    }];
    let curve = editor_curve(&store, now - 1260.0, &pending);
    let last = curve.last().unwrap();
    assert!((last.0 - (now - 50.0)).abs() < 1e-6, "{curve:?}");
    assert!((last.1 - 8.0).abs() < 1e-6, "instances added: {curve:?}");
    assert!((last.2 - 400.0).abs() < 1e-6, "{curve:?}");
}

/// Same points, give or take the rounding of sums taken in another order.
fn assert_same_curve(a: &[(f64, f64, f64)], b: &[(f64, f64, f64)]) {
    assert_eq!(a.len(), b.len(), "{a:?} / {b:?}");
    let close = |x: f64, y: f64| (x - y).abs() <= 1e-9 * x.abs().max(y.abs()).max(1.0);
    for (p, q) in a.iter().zip(b) {
        assert!(
            close(p.0, q.0) && close(p.1, q.1) && close(p.2, q.2),
            "{a:?} / {b:?}"
        );
    }
}

#[test]
fn no_duplicate_after_flush() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = database_with_samples(dir.path());
    let pending: Vec<PendingRow> = (60..90)
        .map(|i| system_row(T0 + f64::from(i) * 10.0, 50.0, 2 << 30))
        .collect();
    // One bucket mixes the written rows (10 %) and the waiting ones (50 %): counting a row twice
    // would move its mean.
    let (since, until) = (T0, T0 + 1200.0);
    let before = system_curve(&store, since, until, 1, &pending);
    // The collector writes the buffer between the two reads of the interface, which still holds
    // the rows it was sent before.
    for row in &pending {
        if let PendingRow::System(s) = row {
            store.record_system(s).unwrap();
        }
    }
    let after = system_curve(&store, since, until, 1, &pending);
    assert_same_curve(&after, &before);

    // Same for the program curve: the window was written with other values than the copy the
    // interface still holds would give, so a double count would show.
    store
        .record_process_rows(T0 + 900.0, &[process_row(1, "editor", 5.0, 100)])
        .unwrap();
    let window = vec![PendingRow::Processes {
        ts: T0 + 900.0,
        rows: vec![process_row(1, "editor", 50.0, 1000)],
    }];
    let with = editor_curve(&store, T0 - 1.0, &window);
    let without = editor_curve(&store, T0 - 1.0, &[]);
    assert_same_curve(&with, &without);
}

#[test]
fn curve_merge_keeps_database_row_on_same_timestamp() {
    let dir = tempfile::tempdir().unwrap();
    let store = database_with_samples(dir.path());
    // A waiting row with the timestamp of a written one, and another value: the written one
    // wins, the waiting one is ignored.
    let pending = vec![system_row(T0 + 590.0, 99.0, 7 << 30)];
    let (since, until) = (T0 + 585.0, T0 + 595.0);
    let merged = system_curve(&store, since, until, 1, &pending);
    assert_eq!(merged.len(), 1, "{merged:?}");
    assert!((merged[0].1 - 10.0).abs() < 1e-6, "{merged:?}");
    assert!(
        (merged[0].2 - f64::from(1u32 << 30)).abs() < 1.0,
        "{merged:?}"
    );
}

#[test]
fn curves_ignore_waiting_rows_outside_the_period() {
    let dir = tempfile::tempdir().unwrap();
    let store = database_with_samples(dir.path());
    let pending = vec![
        system_row(T0 - 5000.0, 99.0, 1),
        system_row(T0 + 9999.0, 99.0, 1),
        event_row(T0 + 100.0, "not a system row"),
    ];
    let (since, until) = (T0, T0 + 600.0);
    assert_same_curve(
        &system_curve(&store, since, until, 6, &pending),
        &system_curve(&store, since, until, 6, &[]),
    );
}
