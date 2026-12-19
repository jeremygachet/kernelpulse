//! Identification of a program: display name, publisher, signature, catalog description.
//!
//! Everything here is lazy and cached: nothing runs in the collection loop. [`identify`] is
//! called when a program is shown or when a new executable appears, [`catalog_check`] (pure, no
//! I/O) may be called on every first observation of an executable.
//!
//! Anti-impersonation (R2): the plain-language description of the catalog is given only when the
//! canonical path of the executable is one of the expected paths of the entry **and**, when the
//! entry has an expected signer, the signature is verified and made by that signer. The path is
//! checked first; the (costly) signature check only happens when the path is right.

pub mod catalog;
pub mod file_info;
pub mod linux;
pub mod windows;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};

pub use catalog::{CatalogMatch, Entry, catalog_check};

pub use crate::platform::wintrust::{CatalogResult, DirectResult};

use crate::config::Os;
use crate::lang::Lang;
use crate::platform::file_stamp::{FileStamp, file_stamp};

/// A text available in both interface languages.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LocalizedText {
    pub en: String,
    pub fr: String,
}

impl LocalizedText {
    /// The text in the given language.
    pub fn get(&self, lang: Lang) -> &str {
        match lang {
            Lang::En => &self.en,
            Lang::Fr => &self.fr,
        }
    }
}

/// How well the publisher of a program is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signature {
    /// Authenticode signature checked (directly or through a security catalog).
    Verified { signer: String },
    /// The file exists and carries no valid signature (Windows), or a package manager was asked
    /// and none owns it (Linux).
    Unsigned,
    /// Installed by a package manager (Linux). Says who ships the file, not that it is safe.
    Packaged { manager: String },
    /// Could not be determined (file missing, unreadable, verification unavailable).
    Unknown,
}

/// A program whose name is the one of a well-known system program, but whose path or signer is
/// not (R2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Impersonation {
    /// The catalog name it pretends to be (for example `svchost.exe`).
    pub claimed: String,
}

/// What KernelPulse can say about an executable, in plain terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppIdentity {
    pub display_name: String,
    /// The verified signer when the signature is verified; otherwise the company name found in
    /// the file's version information (display only, never trusted).
    pub publisher: Option<String>,
    pub signature: Signature,
    /// Plain-language description from the catalog. `None` for an unknown program and, always,
    /// for an impersonation: the trusted text is never given to a program that fails the checks.
    pub description: Option<LocalizedText>,
    /// Key understood by the interface: the path of a PNG file, or `exe:<path>` to extract the
    /// icon of an executable on demand ([`icon`]). `None` when there is no usable (PNG) icon.
    pub icon_key: Option<String>,
    /// Name of the owning package (Linux).
    pub package: Option<String>,
    pub impersonation: Option<Impersonation>,
}

/// Seam over the operating system's signature checks: the real implementation lives in
/// `platform::wintrust`; tests use a scripted one.
pub trait SignatureVerifier: Send + Sync {
    /// Embedded Authenticode signature.
    fn verify_direct(&self, exe: &Path) -> DirectResult;
    /// Signature through a Windows security catalog (system files such as `notepad.exe`).
    fn verify_catalog(&self, exe: &Path) -> CatalogResult;
}

/// The verifier backed by the operating system (`WinVerifyTrust` on Windows; reports
/// `Unavailable` elsewhere).
pub struct SystemVerifier;

impl SignatureVerifier for SystemVerifier {
    fn verify_direct(&self, exe: &Path) -> DirectResult {
        crate::platform::wintrust::verify_direct(exe)
    }

    fn verify_catalog(&self, exe: &Path) -> CatalogResult {
        crate::platform::wintrust::verify_catalog(exe)
    }
}

/// Reads an environment variable (Windows path templates such as `%SystemRoot%`).
pub type VarLookup = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Everything [`Identifier`] reads from the machine, injectable for tests.
pub struct Env {
    pub os: Os,
    pub verifier: Arc<dyn SignatureVerifier>,
    /// Environment variables for `%NAME%` in catalog paths (defaults apply when unset).
    pub vars: VarLookup,
    /// Folders that contain `.desktop` files (Linux).
    pub desktop_dirs: Vec<PathBuf>,
    /// Icon roots: theme folders containing `hicolor/<size>/apps` and flat folders such as
    /// `/usr/share/pixmaps` (Linux).
    pub icon_roots: Vec<PathBuf>,
    /// Ask the installed package managers (`dpkg -S`, `rpm -qf`, `pacman -Qo`) which package
    /// owns a file (Linux). When off, or when none is installed, ownership is unknown.
    pub use_package_managers: bool,
    /// How long an identity whose signature could not be checked is kept before the check is
    /// tried again (Windows).
    pub unknown_retry: Duration,
}

impl Env {
    /// An environment that reads nothing from the machine: no variables, no desktop folders, no
    /// `dpkg`. Fields can be set afterwards.
    pub fn new(os: Os, verifier: Arc<dyn SignatureVerifier>) -> Self {
        Self {
            os,
            verifier,
            vars: Arc::new(|_| None),
            desktop_dirs: Vec::new(),
            icon_roots: Vec::new(),
            use_package_managers: false,
            unknown_retry: Duration::from_secs(30),
        }
    }

    /// The real machine.
    pub fn system() -> Self {
        let os = Os::current();
        let mut env = Self::new(os, Arc::new(SystemVerifier));
        env.vars = Arc::new(|name| std::env::var(name).ok());
        if os == Os::Linux {
            env.desktop_dirs = linux::default_desktop_dirs(&|name| std::env::var(name).ok());
            env.icon_roots = linux::default_icon_roots(&|name| std::env::var(name).ok());
            env.use_package_managers = true;
        }
        env
    }
}

struct Cached {
    stamp: Option<FileStamp>,
    /// Set for an identity whose signature could not be checked: recomputed once passed.
    retry_at: Option<Instant>,
    identity: AppIdentity,
}

/// Computes [`AppIdentity`] values and keeps them, per path and language, until the file's
/// modification time changes.
pub struct Identifier {
    env: Env,
    cache: Mutex<HashMap<(PathBuf, Lang), Cached>>,
    computed: AtomicUsize,
}

impl Identifier {
    pub fn new(env: Env) -> Self {
        Self {
            env,
            cache: Mutex::new(HashMap::new()),
            computed: AtomicUsize::new(0),
        }
    }

    /// The process-wide identifier of the real machine.
    pub fn system() -> &'static Identifier {
        static SYSTEM: OnceLock<Identifier> = OnceLock::new();
        SYSTEM.get_or_init(|| Identifier::new(Env::system()))
    }

    /// Number of identities computed so far (cache hits do not count).
    pub fn computations(&self) -> usize {
        self.computed.load(Ordering::SeqCst)
    }

    /// Identity of `exe`; computed once per path and [`FileStamp`] (size, modification and change
    /// times, file identity). May run external
    /// commands and read several files: never call it from the collection loop.
    pub fn identify(&self, exe: &Path, lang: Lang) -> AppIdentity {
        let stamp = file_stamp(exe);
        let key = (exe.to_path_buf(), lang);
        if let Some(hit) = self.cache.lock().expect("identity cache").get(&key)
            && hit.stamp == stamp
            && hit.retry_at.is_none_or(|at| Instant::now() < at)
        {
            return hit.identity.clone();
        }
        // Computed without holding the lock: it can be slow (signature check, dpkg).
        let identity = self.compute(exe, lang);
        self.computed.fetch_add(1, Ordering::SeqCst);
        let unchecked = self.env.os == Os::Windows
            && identity.signature == Signature::Unknown
            && !exe.as_os_str().is_empty();
        self.cache.lock().expect("identity cache").insert(
            key,
            Cached {
                stamp,
                retry_at: unchecked.then(|| Instant::now() + self.env.unknown_retry),
                identity: identity.clone(),
            },
        );
        identity
    }

    fn compute(&self, exe: &Path, lang: Lang) -> AppIdentity {
        match self.env.os {
            Os::Windows => windows::identify(&self.env, exe, lang),
            Os::Linux => linux::identify(&self.env, exe, lang),
        }
    }
}

/// Identity of `exe` on this machine. See [`Identifier::identify`].
pub fn identify(exe: &Path, lang: Lang) -> AppIdentity {
    Identifier::system().identify(exe, lang)
}

/// SHA-256 of a file, as lowercase hexadecimal. Reads the whole file: call it on demand.
pub fn sha256(exe: &Path) -> Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(exe).with_context(|| format!("open {}", exe.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buffer)
            .with_context(|| format!("read {}", exe.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    Ok(hex)
}

/// A decoded or on-disk icon of a program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IconSource {
    PngFile(PathBuf),
    /// Straight (not premultiplied) RGBA pixels, row by row.
    Rgba {
        w: u32,
        h: u32,
        data: Vec<u8>,
    },
}

/// The icon of `exe`, extracted on demand (Windows: the shell icon; Linux: the PNG of the
/// matching desktop entry).
pub fn icon(exe: &Path) -> Option<IconSource> {
    match Os::current() {
        Os::Windows => windows::icon(exe),
        Os::Linux => linux::icon(Identifier::system(), exe),
    }
}

/// Publisher and hash of executables, cached by file identity (path and [`FileStamp`]).
/// This is what the ignore rules of the analyzer consult.
pub trait IdentityLookup: Send + Sync {
    /// The **verified** signer of the program. `None` when it is unsigned, unverifiable or
    /// unreadable: a publisher always means a checked signature.
    fn publisher(&self, exe: &Path) -> Option<String>;
    /// SHA-256 of the file, `None` when it cannot be read.
    fn sha256(&self, exe: &Path) -> Option<String>;
}

#[derive(Default)]
struct LookupEntry {
    publisher: Option<Option<String>>,
    sha256: Option<Option<String>>,
}

/// The identity of a file's content for caching purposes: size, modification time, change time
/// and file identity (see [`FileStamp`]). `None` when the file cannot be examined.
type Fingerprint = Option<FileStamp>;

/// [`IdentityLookup`] over an [`Identifier`], remembering answers until the file changes.
pub struct CachedLookup {
    identifier: Arc<Identifier>,
    entries: Mutex<HashMap<PathBuf, (Fingerprint, LookupEntry)>>,
}

impl CachedLookup {
    /// Lookup over the real machine.
    pub fn new() -> Self {
        Self::with_identifier(Arc::new(Identifier::new(Env::system())))
    }

    pub fn with_identifier(identifier: Arc<Identifier>) -> Self {
        Self {
            identifier,
            entries: Mutex::new(HashMap::new()),
        }
    }

    fn with_entry<T>(&self, exe: &Path, f: impl FnOnce(&mut LookupEntry) -> T) -> T {
        let fingerprint = file_stamp(exe);
        let mut entries = self.entries.lock().expect("lookup cache");
        let slot = entries
            .entry(exe.to_path_buf())
            .or_insert_with(|| (fingerprint, LookupEntry::default()));
        if slot.0 != fingerprint {
            *slot = (fingerprint, LookupEntry::default());
        }
        f(&mut slot.1)
    }
}

impl CachedLookup {
    /// The remembered publisher of `exe`, without computing anything. `None` when the question
    /// has not been answered yet for the current file.
    fn peek_publisher(&self, exe: &Path) -> Option<Option<String>> {
        self.with_entry(exe, |e| e.publisher.clone())
    }

    /// The remembered hash of `exe`, without computing anything.
    fn peek_sha256(&self, exe: &Path) -> Option<Option<String>> {
        self.with_entry(exe, |e| e.sha256.clone())
    }
}

impl Default for CachedLookup {
    fn default() -> Self {
        Self::new()
    }
}

impl IdentityLookup for CachedLookup {
    fn publisher(&self, exe: &Path) -> Option<String> {
        if let Some(known) = self.with_entry(exe, |e| e.publisher.clone()) {
            return known;
        }
        let publisher = match self.identifier.identify(exe, Lang::En).signature {
            Signature::Verified { signer } => Some(signer),
            // The check could not run (locked file, transient failure): answer "none" for now
            // but do not remember it, so the identifier's own retry delay decides when to look
            // again. Remembering it would hide the publisher until the file changes.
            Signature::Unknown => return None,
            _ => None,
        };
        self.with_entry(exe, |e| e.publisher = Some(publisher.clone()));
        publisher
    }

    fn sha256(&self, exe: &Path) -> Option<String> {
        if let Some(known) = self.with_entry(exe, |e| e.sha256.clone()) {
            return known;
        }
        let hash = sha256(exe).ok();
        self.with_entry(exe, |e| e.sha256 = Some(hash.clone()));
        hash
    }
}

/// Which question a background job answers.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Question {
    Publisher,
    Sha256,
}

/// [`IdentityLookup`] that never computes in the calling thread.
///
/// A signature check or a hash can take seconds (a multi-gigabyte executable, a locked file,
/// `WinVerifyTrust`); the analyzer asks from threads that hold the shared state or the settings
/// lock, so a slow answer would freeze the interface and the sampler. The first question about
/// a file is answered `None` ("no match yet") and computed on a short-lived worker thread; the
/// later ones are answered from the [`CachedLookup`] behind it. A rule bound to the publisher
/// or the hash therefore applies from the next analysis once the answer is ready.
pub struct BackgroundLookup {
    inner: Arc<CachedLookup>,
    pending: Arc<Mutex<HashSet<(PathBuf, Question)>>>,
}

impl BackgroundLookup {
    /// Lookup over the real machine.
    pub fn new() -> Self {
        Self::with_identifier(Arc::new(Identifier::new(Env::system())))
    }

    pub fn with_identifier(identifier: Arc<Identifier>) -> Self {
        Self {
            inner: Arc::new(CachedLookup::with_identifier(identifier)),
            pending: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    /// Starts computing the answer unless it is already being computed.
    fn spawn(&self, exe: &Path, question: Question) {
        let key = (exe.to_path_buf(), question);
        if !self
            .pending
            .lock()
            .expect("pending lookups")
            .insert(key.clone())
        {
            return;
        }
        let inner = Arc::clone(&self.inner);
        let pending = Arc::clone(&self.pending);
        let spawned = std::thread::Builder::new()
            .name("kernelpulse-identity".into())
            .spawn({
                let key = key.clone();
                move || {
                    match key.1 {
                        Question::Publisher => {
                            inner.publisher(&key.0);
                        }
                        Question::Sha256 => {
                            inner.sha256(&key.0);
                        }
                    }
                    pending.lock().expect("pending lookups").remove(&key);
                }
            });
        if spawned.is_err() {
            // No thread available: forget the job, the next analysis tries again.
            self.pending.lock().expect("pending lookups").remove(&key);
        }
    }
}

impl Default for BackgroundLookup {
    fn default() -> Self {
        Self::new()
    }
}

impl IdentityLookup for BackgroundLookup {
    fn publisher(&self, exe: &Path) -> Option<String> {
        if let Some(known) = self.inner.peek_publisher(exe) {
            return known;
        }
        self.spawn(exe, Question::Publisher);
        None
    }

    fn sha256(&self, exe: &Path) -> Option<String> {
        if let Some(known) = self.inner.peek_sha256(exe) {
            return known;
        }
        self.spawn(exe, Question::Sha256);
        None
    }
}
