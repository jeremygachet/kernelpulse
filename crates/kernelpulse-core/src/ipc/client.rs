//! Interface side of the IPC (collector detection, subscription).
//!
//! The interface never trusts the socket: before it sends anything, it asks the operating system
//! which process answers, finds the executable of that process and compares it with the programs
//! it expects (R6). Another program that took the place of the collector is refused, so it never
//! sees the interface's requests and cannot feed it forged data.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use sha2::{Digest, Sha256};

use crate::config::AutostartRecord;
use crate::ipc::transport::{self, Endpoint, FrameReader, IpcError, Stream, write_frame};
use crate::ipc::{
    FlushReport, MaintenanceReport, MaintenanceRunner, PROTO_VERSION, PendingInfo, PendingRows,
    Request, Response, WriteControl,
};

/// Time the collector has to answer the greeting.
const HELLO_TIMEOUT: Duration = Duration::from_secs(3);
/// Time a request has to be accepted by the collector.
const SEND_TIMEOUT: Duration = Duration::from_secs(2);
/// Time a simple request has to be answered.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// Time a maintenance request has to be answered (it waits for the collector loop).
const MAINTENANCE_TIMEOUT: Duration = Duration::from_secs(130);
/// Time a "Write now" has to be answered: the collector waits up to 30 s for its loop.
const FLUSH_TIMEOUT: Duration = Duration::from_secs(40);
/// Time a request for the waiting rows has to be answered (the collector spaces them out).
const PENDING_TIMEOUT: Duration = Duration::from_secs(15);

/// File name of the collector next to the interface.
pub const COLLECTOR_EXE: &str = if cfg!(windows) {
    "kernelpulse-collector.exe"
} else {
    "kernelpulse-collector"
};

/// One program the interface accepts behind the collector's socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedPeer {
    /// Accepted executable path (compared once canonicalized).
    pub exe: PathBuf,
    /// SHA-256 of that very file (lowercase hex), when it is known.
    pub sha256: Option<String>,
}

impl ExpectedPeer {
    /// A program accepted by its path alone.
    pub fn path_only(exe: impl Into<PathBuf>) -> Self {
        Self {
            exe: exe.into(),
            sha256: None,
        }
    }
}

/// Which programs the interface accepts behind the collector's socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerPolicy {
    /// Accepted programs. The hash of an entry, when present, is checked only for the process
    /// whose executable matched that entry's path.
    pub expected: Vec<ExpectedPeer>,
}

impl PeerPolicy {
    /// A policy that accepts the given executables by path alone.
    pub fn path_only<I, P>(exes: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: Into<PathBuf>,
    {
        Self {
            expected: exes.into_iter().map(ExpectedPeer::path_only).collect(),
        }
    }

    /// The policy of the interface running now: the collector next to its own executable, and
    /// the one registered for autostart. `KERNELPULSE_CONFIG_DIR` (tests) moves the folder
    /// where `autostart.json` is looked for.
    pub fn default_for_gui(env: &dyn Fn(&str) -> Option<String>) -> Self {
        let config_dir = match env("KERNELPULSE_CONFIG_DIR") {
            Some(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
            _ => crate::config::project_dirs().map(|d| d.config_dir().to_path_buf()),
        };
        let record = config_dir.and_then(|dir| {
            let text = std::fs::read_to_string(AutostartRecord::path(&dir)).ok()?;
            serde_json::from_str::<AutostartRecord>(&text).ok()
        });
        match std::env::current_exe() {
            Ok(gui) => Self::for_gui_at(&gui, record),
            // Without the path of the interface only the registered collector can be expected.
            Err(_) => Self {
                expected: record.map(Self::registered).into_iter().collect(),
            },
        }
    }

    /// The registered collector: its path, with the hash recorded at installation.
    fn registered(record: AutostartRecord) -> ExpectedPeer {
        ExpectedPeer {
            exe: record.exe,
            sha256: Some(record.sha256.to_ascii_lowercase()),
        }
    }

    /// The policy for an interface installed at `gui_exe`: the collector next to it, and the
    /// registered one. The recorded hash describes the registered file, so it applies to that
    /// path only, whether or not it is also the neighbour: the neighbour alone has no hash.
    pub fn for_gui_at(gui_exe: &Path, record: Option<AutostartRecord>) -> Self {
        let neighbour = gui_exe.parent().map_or_else(
            || PathBuf::from(COLLECTOR_EXE),
            |dir| dir.join(COLLECTOR_EXE),
        );
        let mut expected = Vec::new();
        match record {
            Some(record) if same_path(&record.exe, &neighbour) => {
                expected.push(Self::registered(record));
            }
            Some(record) => {
                expected.push(ExpectedPeer::path_only(neighbour));
                expected.push(Self::registered(record));
            }
            None => expected.push(ExpectedPeer::path_only(neighbour)),
        }
        Self { expected }
    }
}

/// Canonical form used to compare two paths: links resolved when the file exists, and on
/// Windows no verbatim prefix and no case.
fn comparable(path: &Path) -> String {
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let text = resolved.to_string_lossy().into_owned();
    if cfg!(windows) {
        text.trim_start_matches(r"\\?\").to_lowercase()
    } else {
        text
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    comparable(a) == comparable(b)
}

/// What the interface asks the system about the process behind the connection. A trait so that
/// tests can play any answer.
pub trait PeerInspector: Send + Sync {
    /// Process id of the server on the other end of `stream`.
    fn server_pid(&self, stream: &Stream) -> Option<u32>;
    /// Path of the executable of that process.
    fn exe_path(&self, pid: u32) -> Option<PathBuf>;
    /// SHA-256 (lowercase hex) of the file `exe`.
    fn sha256_of(&self, exe: &Path) -> std::io::Result<String>;
}

/// The inspector that asks the operating system.
pub struct SystemInspector;

impl PeerInspector for SystemInspector {
    fn server_pid(&self, stream: &Stream) -> Option<u32> {
        crate::platform::peer_cred::peer_pid(stream.as_local_socket())
    }

    fn exe_path(&self, pid: u32) -> Option<PathBuf> {
        crate::platform::peer_cred::exe_path_of(pid)
    }

    fn sha256_of(&self, exe: &Path) -> std::io::Result<String> {
        sha256_file(exe)
    }
}

/// SHA-256 of a file, lowercase hex.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn untrusted(reason: impl Into<String>) -> IpcError {
    IpcError::UntrustedPeer {
        reason: reason.into(),
    }
}

/// Checks the program behind `stream` against the policy. Nothing has been sent yet.
fn verify_peer(
    stream: &Stream,
    policy: &PeerPolicy,
    inspector: &dyn PeerInspector,
) -> Result<(), IpcError> {
    let pid = inspector
        .server_pid(stream)
        .ok_or_else(|| untrusted("the process behind the socket cannot be identified"))?;
    let exe = inspector
        .exe_path(pid)
        .ok_or_else(|| untrusted(format!("the program of process {pid} cannot be determined")))?;
    let Some(entry) = policy.expected.iter().find(|e| same_path(&e.exe, &exe)) else {
        // An expected collector whose file was replaced while it runs (an update in place) is
        // most likely the previous version: it cannot be checked, so it is still sent nothing,
        // but the error says what happened.
        if let Some(installed) = replaced_file(&exe)
            && policy
                .expected
                .iter()
                .any(|e| same_path(&e.exe, &installed))
        {
            return Err(untrusted(format!(
                "{REPLACED_COLLECTOR}: process {pid} runs {}, restart the collector",
                exe.display()
            )));
        }
        return Err(untrusted(format!(
            "process {pid} runs {}, which is not an expected collector",
            exe.display()
        )));
    };
    if let Some(expected) = &entry.sha256 {
        let actual = inspector
            .sha256_of(&exe)
            .map_err(|e| untrusted(format!("cannot read {}: {e}", exe.display())))?;
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(untrusted(format!(
                "{} is not the registered collector (different SHA-256)",
                exe.display()
            )));
        }
    }
    Ok(())
}

/// True when `error` says that the collector speaks another version of the protocol: it refused
/// the greeting for that reason (a collector of version 1 answers "unsupported protocol version
/// 2 (this collector speaks 1)"), or it greeted back with another version.
pub fn is_version_mismatch(error: &IpcError) -> bool {
    match error {
        IpcError::Refused(reason) => reason.contains("protocol version"),
        IpcError::Protocol(message) => message.starts_with(COLLECTOR_SPEAKS),
        _ => false,
    }
}

/// Start of the error of a collector that greets back with another protocol version.
const COLLECTOR_SPEAKS: &str = "the collector speaks protocol";

/// True when `error` says that the program behind the socket is an expected collector whose
/// file was replaced while it runs, typically the previous version still running after an
/// update. Nothing was sent to it.
pub fn is_replaced_collector(error: &IpcError) -> bool {
    matches!(error, IpcError::UntrustedPeer { reason } if reason.starts_with(REPLACED_COLLECTOR))
}

/// Start of the refusal of an expected collector whose file was replaced while it runs.
const REPLACED_COLLECTOR: &str = "the collector was replaced while it runs";

/// Linux names the program of a process whose executable was removed or replaced
/// "<path> (deleted)": the installed path, when `exe` reads so.
fn replaced_file(exe: &Path) -> Option<PathBuf> {
    exe.to_str()?.strip_suffix(" (deleted)").map(PathBuf::from)
}

/// A connection to the collector, greeted and authenticated.
#[derive(Debug)]
pub struct IpcClient {
    stream: Stream,
    reader: FrameReader,
    collector_version: String,
}

impl IpcClient {
    /// Connects, checks that the server is the expected program, and greets it.
    pub fn connect(endpoint: &Endpoint, policy: &PeerPolicy) -> Result<Self, IpcError> {
        Self::connect_with(endpoint, policy, &SystemInspector)
    }

    /// Like [`IpcClient::connect`], with the inspection of the server injected.
    pub fn connect_with(
        endpoint: &Endpoint,
        policy: &PeerPolicy,
        inspector: &dyn PeerInspector,
    ) -> Result<Self, IpcError> {
        let mut stream = transport::connect_stream(endpoint)?;
        // Before any byte is sent: who is on the other side?
        verify_peer(&stream, policy, inspector)?;
        stream.set_send_timeout(Some(SEND_TIMEOUT))?;
        write_frame(
            &mut stream,
            &Request::Hello {
                proto: PROTO_VERSION,
            },
        )?;
        let mut client = Self {
            stream,
            reader: FrameReader::default(),
            collector_version: String::new(),
        };
        let deadline = Instant::now() + HELLO_TIMEOUT;
        loop {
            let left = deadline
                .checked_duration_since(Instant::now())
                .ok_or(IpcError::Timeout)?;
            match client.recv(left.min(Duration::from_millis(500)))? {
                Some(Response::Hello {
                    proto,
                    collector_version,
                }) => {
                    if proto != PROTO_VERSION {
                        return Err(IpcError::Protocol(format!(
                            "{COLLECTOR_SPEAKS} {proto}, this interface {PROTO_VERSION}"
                        )));
                    }
                    client.collector_version = collector_version;
                    return Ok(client);
                }
                Some(Response::Refused { reason }) => return Err(IpcError::Refused(reason)),
                Some(other) => {
                    return Err(IpcError::Protocol(format!(
                        "unexpected answer to the greeting: {other:?}"
                    )));
                }
                None => {}
            }
        }
    }

    /// Version of the collector program, from its greeting.
    pub fn collector_version(&self) -> &str {
        &self.collector_version
    }

    pub fn send(&mut self, request: &Request) -> Result<(), IpcError> {
        write_frame(&mut self.stream, request)
    }

    /// Waits up to `timeout` for the next message; `Ok(None)` when nothing arrived.
    pub fn recv(&mut self, timeout: Duration) -> Result<Option<Response>, IpcError> {
        self.stream
            .set_recv_timeout(Some(timeout.max(Duration::from_millis(1))))?;
        self.reader.next::<Response, _>(&mut self.stream)
    }

    /// Sends `request` and returns its answer. Live frames that arrive meanwhile are skipped.
    pub fn request(&mut self, request: &Request) -> Result<Response, IpcError> {
        self.request_within(request, REQUEST_TIMEOUT)
    }

    pub fn request_within(
        &mut self,
        request: &Request,
        timeout: Duration,
    ) -> Result<Response, IpcError> {
        self.send(request)?;
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline
                .checked_duration_since(Instant::now())
                .ok_or(IpcError::Timeout)?;
            match self.recv(left.min(Duration::from_millis(500)))? {
                Some(Response::Live { .. }) | None => {}
                Some(answer) => return Ok(answer),
            }
        }
    }
}

/// Maintenance and settings requests of the interface, forwarded to the collector (the only
/// writer of the database). Each call uses its own short connection.
pub struct IpcMaintenance {
    endpoint: Endpoint,
    policy: PeerPolicy,
}

impl IpcMaintenance {
    pub fn new(endpoint: Endpoint, policy: PeerPolicy) -> Self {
        Self { endpoint, policy }
    }

    fn connect(&self) -> Result<IpcClient> {
        Ok(IpcClient::connect(&self.endpoint, &self.policy)?)
    }
}

impl MaintenanceRunner for IpcMaintenance {
    fn run_now(&self) -> Result<MaintenanceReport> {
        match self
            .connect()?
            .request_within(&Request::MaintenanceNow, MAINTENANCE_TIMEOUT)?
        {
            Response::MaintenanceDone(report) => Ok(report),
            Response::Error(message) => bail!("{message}"),
            other => bail!("unexpected answer from the collector: {other:?}"),
        }
    }

    fn reload_settings(&self) -> Result<()> {
        match self.connect()?.request(&Request::ReloadSettings)? {
            Response::Status(_) => Ok(()),
            Response::Error(message) => bail!("{message}"),
            other => bail!("unexpected answer from the collector: {other:?}"),
        }
    }
}

/// The write buffer of the collector, seen from the interface ("Disk writes" status, "Write
/// now", the waiting rows of the History tab). The connection is checked like every other one
/// (nothing is sent to a program that is not the expected collector), then kept for the next
/// calls: checking may hash the collector's executable, which is not worth repeating every 10 s.
/// Any error drops it; the next call connects again.
pub struct IpcWriteControl {
    endpoint: Endpoint,
    policy: PeerPolicy,
    client: Mutex<Option<IpcClient>>,
}

impl IpcWriteControl {
    pub fn new(endpoint: Endpoint, policy: PeerPolicy) -> Self {
        Self {
            endpoint,
            policy,
            client: Mutex::new(None),
        }
    }

    /// Sends `request` on the kept connection, or on a new one. A kept connection that is found
    /// closed is replaced once (the collector may have restarted since); a timeout, or the
    /// error of a new connection, is final.
    fn request(&self, request: &Request, timeout: Duration) -> Result<Response> {
        let mut kept = self.client.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(client) = kept.as_mut() {
            match client.request_within(request, timeout) {
                Ok(answer) => return Ok(answer),
                Err(IpcError::Timeout) => {
                    // A late answer would be read as the answer to the next request.
                    *kept = None;
                    return Err(IpcError::Timeout.into());
                }
                Err(e) => {
                    log::debug!("the kept collector connection failed: {e}");
                    *kept = None;
                }
            }
        }
        let mut client = IpcClient::connect(&self.endpoint, &self.policy)?;
        let answer = client.request_within(request, timeout)?;
        *kept = Some(client);
        Ok(answer)
    }

    fn pending_since(&self, since_ts: f64) -> Result<PendingRows> {
        match self.request(&Request::Pending { since_ts }, PENDING_TIMEOUT)? {
            Response::Pending {
                info,
                rows,
                truncated,
            } => Ok(PendingRows {
                info,
                rows,
                truncated,
            }),
            Response::Error(message) => bail!("{message}"),
            other => bail!("unexpected answer from the collector: {other:?}"),
        }
    }
}

impl WriteControl for IpcWriteControl {
    fn pending(&self) -> Result<PendingInfo> {
        // No row travels for the counts.
        Ok(self.pending_since(f64::INFINITY)?.info)
    }

    fn flush_now(&self) -> Result<FlushReport> {
        match self.request(&Request::FlushNow, FLUSH_TIMEOUT)? {
            Response::Flushed(report) => Ok(report),
            Response::Error(message) => bail!("{message}"),
            other => bail!("unexpected answer from the collector: {other:?}"),
        }
    }

    fn pending_rows(&self, since_ts: f64) -> Result<PendingRows> {
        self.pending_since(since_ts)
    }
}
