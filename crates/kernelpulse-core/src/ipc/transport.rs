//! Owned by T13.
//!
//! Local socket / named pipe transport and message framing.
//!
//! Every message is one frame: a `u32` little-endian length, then the postcard encoding of the
//! message. A frame never exceeds [`MAX_FRAME_BYTES`]; the length is checked before anything is
//! allocated, so a hostile peer cannot make the other side reserve memory.
//!
//! The endpoint is a Unix socket in a folder only the user can enter (Linux), or a named pipe
//! restricted to the user by its access control list (Windows).

use std::io::{self, Read, Write};
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::time::{Duration, Instant};

use interprocess::local_socket::traits::{Listener as _, Stream as _};
use interprocess::local_socket::{Listener, ListenerOptions, Name};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// Largest frame accepted or produced: 8 MiB.
pub const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;

/// A partial frame that does not complete within this time is a dead peer.
const STALL_LIMIT: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
pub enum IpcError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("a frame of {len} bytes exceeds the {MAX_FRAME_BYTES}-byte limit")]
    TooLarge { len: usize },
    #[error("cannot decode the message: {0}")]
    Decode(String),
    #[error("the connection is closed")]
    Closed,
    #[error("timed out")]
    Timeout,
    /// The program behind the socket is not the collector the interface expects.
    #[error("untrusted collector: {reason}")]
    UntrustedPeer { reason: String },
    /// The collector answered `Refused` (unknown protocol version, too many clients).
    #[error("refused by the collector: {0}")]
    Refused(String),
    #[error("protocol error: {0}")]
    Protocol(String),
}

/// A connection of the local socket / named pipe, with a bound on every read and write.
///
/// On Unix the bounds are the socket's own timeouts. Named pipes have none (`interprocess`
/// answers `Unsupported`), so on Windows each operation is armed with a [`watchdog`] that
/// cancels it at the deadline (`CancelIoEx`); the caller sees the same `TimedOut` error. Either
/// way a read that times out loses nothing (see [`FrameReader`]) and a write that times out
/// means the peer does not read: the caller drops the connection.
#[derive(Debug)]
pub struct Stream {
    // The watchdog is declared first so that it stops (and is joined) before the handle it
    // cancels I/O on is closed.
    #[cfg(windows)]
    deadlines: Deadlines,
    inner: interprocess::local_socket::Stream,
}

#[cfg(windows)]
#[derive(Debug, Default)]
struct Deadlines {
    watchdog: Option<watchdog::Watchdog>,
    recv: Option<Duration>,
    send: Option<Duration>,
}

/// Cancels the pending I/O of a named pipe handle. The handle outlives the watchdog (see the
/// field order of [`Stream`]).
#[cfg(windows)]
struct PipeCancel(usize);

#[cfg(windows)]
impl watchdog::Cancel for PipeCancel {
    fn cancel(&self) {
        // The handle is the one of the `Stream` that owns this watchdog, which is stopped
        // (joined) before the stream's handle is closed (field order of `Stream`).
        crate::platform::pipe_acl::cancel_pending_io(self.0);
    }
}

impl Stream {
    fn new(inner: interprocess::local_socket::Stream) -> Self {
        Self {
            #[cfg(windows)]
            deadlines: Deadlines::default(),
            inner,
        }
    }

    /// The underlying `interprocess` stream (process id of the peer).
    pub fn as_local_socket(&self) -> &interprocess::local_socket::Stream {
        &self.inner
    }

    /// Longest a single read may wait; `None` waits for ever.
    pub fn set_recv_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        #[cfg(unix)]
        {
            self.inner.set_recv_timeout(timeout)
        }
        #[cfg(windows)]
        {
            self.deadlines.recv = timeout;
            self.ensure_watchdog(timeout)
        }
    }

    /// Longest a single write may wait; `None` waits for ever.
    pub fn set_send_timeout(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        #[cfg(unix)]
        {
            self.inner.set_send_timeout(timeout)
        }
        #[cfg(windows)]
        {
            self.deadlines.send = timeout;
            self.ensure_watchdog(timeout)
        }
    }

    /// Starts the watchdog of the connection the first time a deadline is asked for.
    #[cfg(windows)]
    fn ensure_watchdog(&mut self, timeout: Option<Duration>) -> io::Result<()> {
        use std::os::windows::io::{AsHandle, AsRawHandle};

        if timeout.is_some() && self.deadlines.watchdog.is_none() {
            // A named pipe is the only kind of local socket on Windows.
            let interprocess::local_socket::Stream::NamedPipe(pipe) = &self.inner;
            let handle = pipe.as_handle().as_raw_handle() as usize;
            self.deadlines.watchdog = Some(watchdog::Watchdog::spawn(PipeCancel(handle))?);
        }
        Ok(())
    }

    /// Runs one read or write, bounded by `limit` (Windows).
    #[cfg(windows)]
    fn bounded<T>(
        &mut self,
        send: bool,
        op: impl FnOnce(&mut interprocess::local_socket::Stream) -> io::Result<T>,
    ) -> io::Result<T> {
        let limit = if send {
            self.deadlines.send
        } else {
            self.deadlines.recv
        };
        match (&self.deadlines.watchdog, limit) {
            (Some(watchdog), Some(limit)) => {
                let armed = watchdog.arm(limit);
                let result = op(&mut self.inner);
                armed.finish(result)
            }
            _ => op(&mut self.inner),
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        #[cfg(unix)]
        {
            self.inner.read(buf)
        }
        #[cfg(windows)]
        {
            self.bounded(false, |inner| inner.read(buf))
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        #[cfg(unix)]
        {
            self.inner.write(buf)
        }
        #[cfg(windows)]
        {
            self.bounded(true, |inner| inner.write(buf))
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Deadlines for operations that cannot time out by themselves.
pub mod watchdog {
    use std::io;
    use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    /// A cancellation that lands before the operation started does nothing: it is repeated at
    /// this rate until the operation is disarmed.
    const REPEAT: Duration = Duration::from_millis(10);

    /// Cancels the operation that is blocked right now (on Windows: `CancelIoEx`).
    pub trait Cancel: Send + Sync + 'static {
        fn cancel(&self);
    }

    #[derive(Default)]
    struct State {
        deadline: Option<Instant>,
        fired: bool,
        closed: bool,
    }

    struct Shared {
        state: Mutex<State>,
        wake: Condvar,
    }

    fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
        state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A thread that cancels the operation it is armed for when its deadline passes. It sleeps
    /// (no timer, no wake-up) while nothing is armed.
    pub struct Watchdog {
        shared: Arc<Shared>,
        thread: Option<JoinHandle<()>>,
    }

    impl std::fmt::Debug for Watchdog {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Watchdog")
        }
    }

    impl Watchdog {
        pub fn spawn(canceller: impl Cancel) -> io::Result<Self> {
            let shared = Arc::new(Shared {
                state: Mutex::new(State::default()),
                wake: Condvar::new(),
            });
            let thread = std::thread::Builder::new()
                .name("ipc-watchdog".into())
                .spawn({
                    let shared = shared.clone();
                    move || watch(&shared, &canceller)
                })?;
            Ok(Self {
                shared,
                thread: Some(thread),
            })
        }

        /// Starts the clock of one operation: when `timeout` has passed and the returned guard
        /// is still alive, the operation is cancelled.
        pub fn arm(&self, timeout: Duration) -> Armed<'_> {
            {
                let mut state = lock(&self.shared.state);
                state.deadline = Some(Instant::now() + timeout);
                state.fired = false;
            }
            self.shared.wake.notify_one();
            Armed { watchdog: self }
        }
    }

    impl Drop for Watchdog {
        fn drop(&mut self) {
            lock(&self.shared.state).closed = true;
            self.shared.wake.notify_one();
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn watch(shared: &Shared, canceller: &dyn Cancel) {
        let mut state = lock(&shared.state);
        loop {
            if state.closed {
                return;
            }
            let wait = state.deadline.map(|deadline| {
                let now = Instant::now();
                if now >= deadline {
                    state.fired = true;
                    // Under the lock: a disarm cannot slip in between, so the cancellation
                    // never reaches the next operation.
                    canceller.cancel();
                    REPEAT
                } else {
                    deadline - now
                }
            });
            state = match wait {
                None => shared
                    .wake
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner),
                Some(wait) => {
                    shared
                        .wake
                        .wait_timeout(state, wait)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
            };
        }
    }

    /// An operation that is being watched; dropping it disarms the watchdog.
    pub struct Armed<'a> {
        watchdog: &'a Watchdog,
    }

    impl Armed<'_> {
        /// Whether the deadline passed (the operation was cancelled).
        pub fn fired(&self) -> bool {
            lock(&self.watchdog.shared.state).fired
        }

        fn disarm(&self) -> bool {
            let mut state = lock(&self.watchdog.shared.state);
            state.deadline = None;
            state.fired
        }

        /// Disarms and returns `result`, except that an error of an operation that was cancelled
        /// is reported as [`io::ErrorKind::TimedOut`], whatever the system called it.
        pub fn finish<T>(self, result: io::Result<T>) -> io::Result<T> {
            let fired = self.disarm();
            match result {
                Err(_) if fired => Err(io::ErrorKind::TimedOut.into()),
                other => other,
            }
        }
    }

    impl Drop for Armed<'_> {
        fn drop(&mut self) {
            self.disarm();
        }
    }
}

/// Maps the I/O errors that mean "the other side is gone" to [`IpcError::Closed`].
fn from_io(e: io::Error) -> IpcError {
    match e.kind() {
        io::ErrorKind::UnexpectedEof
        | io::ErrorKind::BrokenPipe
        | io::ErrorKind::ConnectionReset
        | io::ErrorKind::ConnectionAborted => IpcError::Closed,
        _ => IpcError::Io(e),
    }
}

/// The length prefix: a `u32`, least significant byte first (written out, so that it does not
/// depend on the byte order of the machine).
fn length_bytes(len: u32) -> [u8; 4] {
    [
        len as u8,
        (len >> 8) as u8,
        (len >> 16) as u8,
        (len >> 24) as u8,
    ]
}

fn length_value(bytes: [u8; 4]) -> u32 {
    u32::from(bytes[0])
        | u32::from(bytes[1]) << 8
        | u32::from(bytes[2]) << 16
        | u32::from(bytes[3]) << 24
}

/// Builds the bytes of one frame.
pub fn encode_frame<T: Serialize>(msg: &T) -> Result<Vec<u8>, IpcError> {
    let payload = postcard::to_stdvec(msg).map_err(|e| IpcError::Decode(e.to_string()))?;
    if payload.len() > MAX_FRAME_BYTES {
        return Err(IpcError::TooLarge { len: payload.len() });
    }
    let mut frame = Vec::with_capacity(4 + payload.len());
    frame.extend_from_slice(&length_bytes(payload.len() as u32));
    frame.extend_from_slice(&payload);
    Ok(frame)
}

/// Writes one frame (a single `write_all`, then a flush).
pub fn write_frame<W: Write, T: Serialize>(w: &mut W, msg: &T) -> Result<(), IpcError> {
    let frame = encode_frame(msg)?;
    w.write_all(&frame).map_err(from_io)?;
    w.flush().map_err(from_io)
}

fn decode_payload<T: DeserializeOwned>(payload: &[u8]) -> Result<T, IpcError> {
    let (value, rest) =
        postcard::take_from_bytes::<T>(payload).map_err(|e| IpcError::Decode(e.to_string()))?;
    if rest.is_empty() {
        Ok(value)
    } else {
        Err(IpcError::Decode(format!(
            "{} unexpected trailing bytes",
            rest.len()
        )))
    }
}

fn check_len(len: usize) -> Result<usize, IpcError> {
    if len > MAX_FRAME_BYTES {
        Err(IpcError::TooLarge { len })
    } else {
        Ok(len)
    }
}

/// Reads one frame, blocking until it is complete.
pub fn read_frame<R: Read, T: DeserializeOwned>(r: &mut R) -> Result<T, IpcError> {
    let mut header = [0u8; 4];
    r.read_exact(&mut header).map_err(from_io)?;
    let len = check_len(length_value(header) as usize)?;
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload).map_err(from_io)?;
    decode_payload(&payload)
}

/// Reads frames from a stream that may time out or return partial data: what has been read is
/// kept between calls, so a frame split over several reads (or several timeouts) is not lost.
#[derive(Debug)]
pub struct FrameReader {
    buf: Vec<u8>,
    /// When the oldest unfinished frame started to arrive.
    partial_since: Option<Instant>,
    total_read: u64,
    /// How long a partial frame may stay incomplete.
    stall_limit: Duration,
}

impl Default for FrameReader {
    fn default() -> Self {
        Self::with_stall_limit(STALL_LIMIT)
    }
}

impl FrameReader {
    /// A reader that gives up on a frame that stays incomplete for longer than `stall_limit`.
    pub fn with_stall_limit(stall_limit: Duration) -> Self {
        Self {
            buf: Vec::new(),
            partial_since: None,
            total_read: 0,
            stall_limit,
        }
    }

    /// Number of bytes read from the stream so far.
    pub fn bytes_read(&self) -> u64 {
        self.total_read
    }

    /// Returns the next complete message, `Ok(None)` when the stream has nothing more for now
    /// (read timeout or non-blocking stream), `Err(Closed)` when the peer is gone.
    pub fn next<T: DeserializeOwned, R: Read>(&mut self, r: &mut R) -> Result<Option<T>, IpcError> {
        loop {
            if let Some(msg) = self.take_message()? {
                return Ok(Some(msg));
            }
            // A peer that keeps a frame alive with a trickle of bytes never makes a read time
            // out: the limit is checked before every read, not only when one times out.
            if self.stalled() {
                return Err(IpcError::Timeout);
            }
            let mut chunk = [0u8; 16 * 1024];
            match r.read(&mut chunk) {
                Ok(0) => return Err(IpcError::Closed),
                Ok(n) => {
                    self.total_read += n as u64;
                    if self.buf.is_empty() {
                        self.partial_since = Some(Instant::now());
                    }
                    self.buf.extend_from_slice(&chunk[..n]);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    if self.stalled() {
                        return Err(IpcError::Timeout);
                    }
                    return Ok(None);
                }
                Err(e) => return Err(from_io(e)),
            }
        }
    }

    /// Whether the oldest unfinished frame has been arriving for longer than the stall limit.
    fn stalled(&self) -> bool {
        self.partial_since
            .is_some_and(|since| since.elapsed() > self.stall_limit)
    }

    /// Decodes the first frame of the buffer if it is complete.
    fn take_message<T: DeserializeOwned>(&mut self) -> Result<Option<T>, IpcError> {
        let Some(header) = self.buf.first_chunk::<4>() else {
            return Ok(None);
        };
        let len = check_len(length_value(*header) as usize)?;
        if self.buf.len() < 4 + len {
            return Ok(None);
        }
        let msg = decode_payload(&self.buf[4..4 + len]);
        self.buf.drain(..4 + len);
        self.partial_since = (!self.buf.is_empty()).then(Instant::now);
        msg.map(Some)
    }
}

/// Where the collector listens: one socket (pipe) per user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    name: String,
    #[cfg(unix)]
    path: PathBuf,
    /// The folder of the socket is created (private) when the endpoint is bound.
    #[cfg(unix)]
    private_dir: bool,
}

impl Endpoint {
    /// The endpoint of the current user: `kernelpulse-<user key>`. On Unix the socket sits in
    /// `$XDG_RUNTIME_DIR`, or else in a private (0700) folder of the temporary directory.
    pub fn for_user(env: &dyn Fn(&str) -> Option<String>) -> Self {
        let name = format!("kernelpulse-{}", crate::platform::user::current_user_key());
        #[cfg(unix)]
        {
            let runtime = env("XDG_RUNTIME_DIR")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute());
            let (dir, private_dir) = match runtime {
                Some(dir) => (dir, false),
                None => {
                    // A relative folder would be resolved against the working directory of
                    // each process: the collector and the interface would not meet.
                    let tmp = env("TMPDIR")
                        .map(PathBuf::from)
                        .filter(|t| t.is_absolute())
                        .unwrap_or_else(|| PathBuf::from("/tmp"));
                    let uid = crate::platform::user::current_uid().unwrap_or_default();
                    (tmp.join(format!("kernelpulse-{uid}")), true)
                }
            };
            Self {
                path: dir.join(format!("{name}.sock")),
                name,
                private_dir,
            }
        }
        #[cfg(not(unix))]
        {
            let _ = env;
            Self { name }
        }
    }

    /// An endpoint named `name` whose socket lives in the existing folder `dir` (tests). On
    /// Windows the folder is irrelevant: the pipe is identified by its name alone.
    pub fn in_dir(dir: &Path, name: &str) -> Self {
        #[cfg(unix)]
        {
            Self {
                path: dir.join(format!("{name}.sock")),
                name: name.to_string(),
                private_dir: false,
            }
        }
        #[cfg(not(unix))]
        {
            let _ = dir;
            Self {
                name: name.to_string(),
            }
        }
    }

    /// The socket / pipe name, `kernelpulse-<user key>` for the endpoint of a user.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The socket file (Unix); `None` for a named pipe.
    pub fn socket_path(&self) -> Option<&Path> {
        #[cfg(unix)]
        {
            Some(&self.path)
        }
        #[cfg(not(unix))]
        {
            None
        }
    }

    fn to_name(&self) -> io::Result<Name<'static>> {
        #[cfg(unix)]
        {
            use interprocess::local_socket::{GenericFilePath, ToFsName};
            self.path.clone().to_fs_name::<GenericFilePath>()
        }
        #[cfg(not(unix))]
        {
            use interprocess::local_socket::{GenericNamespaced, ToNsName};
            self.name.clone().to_ns_name::<GenericNamespaced>()
        }
    }
}

/// Connects to the server of `endpoint`.
pub fn connect_stream(endpoint: &Endpoint) -> io::Result<Stream> {
    interprocess::local_socket::Stream::connect(endpoint.to_name()?).map(Stream::new)
}

/// Waits for the next client of `listener`.
pub fn accept(listener: &Listener) -> io::Result<Stream> {
    listener.accept().map(Stream::new)
}

/// Creates the listening side of `endpoint`, reachable by the current user only.
pub fn bind(endpoint: &Endpoint) -> io::Result<Listener> {
    #[cfg(unix)]
    {
        prepare_unix(endpoint)?;
    }
    let options = ListenerOptions::new().name(endpoint.to_name()?);
    #[cfg(target_os = "linux")]
    let options = {
        use interprocess::os::unix::local_socket::ListenerOptionsExt;
        options.mode(0o600)
    };
    #[cfg(windows)]
    let options = {
        use interprocess::os::windows::local_socket::ListenerOptionsExt;
        options.security_descriptor(crate::platform::pipe_acl::owner_only_descriptor()?)
    };
    let listener = options.create_sync()?;
    #[cfg(unix)]
    if let Some(path) = endpoint.socket_path() {
        // Belt and braces where the creation mode is not applied (and after a umask).
        crate::platform::fs_perms::restrict_to_owner(path).map_err(io::Error::other)?;
    }
    Ok(listener)
}

/// Makes the folder private, and clears the socket a crashed collector left behind. A socket
/// that still answers belongs to a running collector and is never taken over.
#[cfg(unix)]
fn prepare_unix(endpoint: &Endpoint) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt};

    let path = &endpoint.path;
    if endpoint.private_dir
        && let Some(dir) = path.parent()
    {
        match std::fs::symlink_metadata(dir) {
            Ok(meta) => {
                let ours = Some(meta.uid()) == crate::platform::user::current_uid();
                if !meta.is_dir() || !ours {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!("{} is not a folder of the current user", dir.display()),
                    ));
                }
                crate::platform::fs_perms::restrict_to_owner(dir).map_err(io::Error::other)?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(dir)?;
            }
            Err(e) => return Err(e),
        }
    }
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_socket() => match connect_stream(endpoint) {
            Ok(_) => Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                "another collector is already serving this socket",
            )),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
                ) =>
            {
                log::info!("removing the stale socket {}", path.display());
                std::fs::remove_file(path)
            }
            Err(e) => Err(e),
        },
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} exists and is not a socket", path.display()),
        )),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}
