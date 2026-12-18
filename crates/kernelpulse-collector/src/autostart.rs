//! Start with the session (safe installation, hash check).
//!
//! The collector registers itself to start with the user session. Registration refuses
//! executables that any other local user or process could swap (temporary and download
//! folders, folders writable by everybody), and records the SHA-256 of the registered binary
//! so that a later replacement is reported at the next collector start.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use kernelpulse_core::config::AutostartRecord;
use sha2::{Digest, Sha256};

/// Name of the registered entry (registry value on Windows, `.desktop` stem on Linux).
const ENTRY_NAME: &str = "kernelpulse-collector";

/// Warning key reported when the registered binary changed since installation.
pub const WARN_HASH_CHANGED: &str = "autostart_hash_changed";
/// Warning key reported when the registered binary no longer exists.
pub const WARN_EXE_MISSING: &str = "autostart_exe_missing";
/// Warning key reported when the platform entry exists but its hash record is missing or
/// unreadable: nothing can be verified, which is how a swapped binary would go unnoticed.
pub const WARN_RECORD_MISSING: &str = "autostart_record_missing";

#[derive(Debug)]
pub enum AutostartError {
    /// The binary sits where it could be replaced by someone else. Nothing was written.
    UnsafeLocation {
        reason: String,
    },
    Io(io::Error),
    /// Failure of the platform back-end (`auto-launch` on Windows).
    Backend(String),
}

impl std::fmt::Display for AutostartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsafeLocation { reason } => write!(f, "unsafe location for autostart: {reason}"),
            Self::Io(e) => write!(f, "autostart I/O error: {e}"),
            Self::Backend(e) => write!(f, "autostart back-end error: {e}"),
        }
    }
}

impl std::error::Error for AutostartError {}

impl From<io::Error> for AutostartError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// Folders from which an executable must never be registered for autostart.
#[derive(Debug, Clone, Default)]
pub struct LocationPolicy {
    pub temp_dirs: Vec<PathBuf>,
    pub download_dirs: Vec<PathBuf>,
}

impl LocationPolicy {
    /// Builds the policy from an injected environment (tests never read the real one).
    pub fn from_env(env: &dyn Fn(&str) -> Option<String>) -> Self {
        let get = |k: &str| env(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let mut temp_dirs: Vec<PathBuf> = ["TMPDIR", "TEMP", "TMP"]
            .iter()
            .filter_map(|k| get(k))
            .collect();
        temp_dirs.extend(["/tmp", "/var/tmp", "/dev/shm"].map(PathBuf::from));

        let mut download_dirs = Vec::new();
        for var in ["HOME", "USERPROFILE"] {
            if let Some(profile) = get(var) {
                download_dirs.push(profile.join("Downloads"));
                download_dirs.push(profile.join("Téléchargements"));
            }
        }
        Self {
            temp_dirs,
            download_dirs,
        }
    }

    /// The policy of the running process.
    pub fn from_process_env() -> Self {
        Self::from_env(&|k| std::env::var(k).ok())
    }

    fn violation(&self, exe: &Path) -> Option<String> {
        self.violation_with(exe, cfg!(windows))
    }

    /// `ignore_case` is true on Windows, where paths compare case-insensitively.
    fn violation_with(&self, exe: &Path, ignore_case: bool) -> Option<String> {
        let exe = normalize(exe);
        let groups = [
            ("a temporary folder", &self.temp_dirs),
            ("a downloads folder", &self.download_dirs),
        ];
        for (what, dirs) in groups {
            for dir in dirs {
                // Compare against the folder as written and with its links resolved
                // (on Windows this also expands 8.3 short names such as JEREMY~1).
                // Both forms go through `normalize`, like the executable.
                let as_written = normalize(dir);
                let resolved = dir.canonicalize().ok().map(strip_verbatim);
                if starts_with_case(&exe, &as_written, ignore_case)
                    || resolved
                        .as_ref()
                        .is_some_and(|r| starts_with_case(&exe, r, ignore_case))
                {
                    return Some(format!(
                        "{} is inside {what} ({})",
                        exe.display(),
                        dir.display()
                    ));
                }
            }
        }
        None
    }
}

/// Strips the Windows verbatim prefix so every path compares in the same syntax.
fn normalize(path: &Path) -> PathBuf {
    strip_verbatim(path.to_path_buf())
}

/// `Path::starts_with` by components, optionally ignoring case.
fn starts_with_case(path: &Path, base: &Path, ignore_case: bool) -> bool {
    if !ignore_case {
        return path.starts_with(base);
    }
    let lower = |c: std::path::Component| c.as_os_str().to_string_lossy().to_lowercase();
    let mut p = path.components().map(lower);
    base.components()
        .map(lower)
        .all(|b| p.next().as_ref() == Some(&b))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verification {
    NotInstalled,
    /// The platform entry exists but the record of the expected hash is missing or invalid.
    RecordMissing,
    Ok,
    HashChanged {
        expected: String,
        actual: String,
    },
    ExeMissing,
}

/// Warning keys for the collector status (empty when everything is fine).
pub fn startup_warnings(v: &Verification) -> Vec<String> {
    match v {
        Verification::HashChanged { .. } => vec![WARN_HASH_CHANGED.to_string()],
        Verification::ExeMissing => vec![WARN_EXE_MISSING.to_string()],
        Verification::RecordMissing => vec![WARN_RECORD_MISSING.to_string()],
        Verification::NotInstalled | Verification::Ok => Vec::new(),
    }
}

/// Value of the Windows `Run` key: the path is always quoted, a quote inside it is escaped.
pub fn run_value(exe: &Path) -> String {
    let path = exe.to_string_lossy().replace('"', "\\\"");
    format!("\"{path}\"")
}

/// `Exec=` argument of a `.desktop` file: quoted path, with the reserved characters escaped
/// for the quoting level and then for the string level of the format.
#[cfg_attr(windows, allow(dead_code))]
fn desktop_exec(exe: &Path) -> String {
    let mut quoted = String::from("\"");
    for c in exe.to_string_lossy().chars() {
        match c {
            // Quoting level `\c`, then string level doubles each backslash.
            '"' | '`' | '$' => {
                quoted.push_str("\\\\");
                quoted.push(c);
            }
            '\\' => quoted.push_str("\\\\\\\\"),
            '%' => quoted.push_str("%%"),
            '\n' | '\r' => quoted.push(' '),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

fn sha256_hex(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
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

/// Refuses a directory that others can write to (Unix: `o+w` without the sticky bit).
#[cfg(unix)]
fn writable_by_all(dir: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(dir).is_ok_and(|m| {
        let mode = m.permissions().mode();
        mode & 0o002 != 0 && mode & 0o1000 == 0
    })
}

/// Windows: the ACL check is manual (T26); the temp and download folders are refused above.
#[cfg(not(unix))]
fn writable_by_all(_dir: &Path) -> bool {
    false
}

pub struct Autostart {
    config_dir: PathBuf,
    exe: PathBuf,
    policy: LocationPolicy,
    desktop_dir: Option<PathBuf>,
}

impl Autostart {
    pub fn new(config_dir: PathBuf, exe: PathBuf, policy: LocationPolicy) -> Self {
        Self {
            config_dir,
            exe,
            policy,
            desktop_dir: None,
        }
    }

    /// Puts the entry in `dir` instead of `~/.config/autostart` (Linux) or the `Run` key
    /// (Windows, where the entry is then a plain file). Used by tests, which must never change
    /// the automatic start of the real user.
    pub fn with_desktop_dir(mut self, dir: PathBuf) -> Self {
        self.desktop_dir = Some(dir);
        self
    }

    fn record_path(&self) -> PathBuf {
        AutostartRecord::path(&self.config_dir)
    }

    #[cfg(not(windows))]
    fn desktop_file(&self) -> PathBuf {
        let dir = self.desktop_dir.clone().unwrap_or_else(|| {
            directories::BaseDirs::new()
                .map(|d| d.config_dir().join("autostart"))
                .unwrap_or_else(|| PathBuf::from(".config/autostart"))
        });
        dir.join(format!("{ENTRY_NAME}.desktop"))
    }

    /// Resolves links and applies the location rules. Returns the canonical path.
    fn checked_exe(&self) -> Result<PathBuf, AutostartError> {
        let exe = self.exe.canonicalize()?;
        // `canonicalize` yields `\\?\` paths on Windows; the policy folders are plain.
        let exe = strip_verbatim(exe);
        if let Some(reason) = self.policy.violation(&exe) {
            return Err(AutostartError::UnsafeLocation { reason });
        }
        for dir in exe.ancestors().skip(1) {
            if writable_by_all(dir) {
                return Err(AutostartError::UnsafeLocation {
                    reason: format!("{} is writable by everybody", dir.display()),
                });
            }
        }
        Ok(exe)
    }

    pub fn install(&self) -> Result<(), AutostartError> {
        let exe = self.checked_exe()?;
        let previous = fs::read(self.record_path()).ok();
        // The record comes first: an entry must never exist without the hash that verifies it.
        self.write_record(&exe)?;
        self.write_entry(&exe).inspect_err(|_| {
            // Best effort: the record describes the entry that is still there, if any.
            let _ = match previous {
                Some(bytes) => self.replace_record(&bytes),
                None => fs::remove_file(self.record_path()),
            };
        })
    }

    /// Records the hash of this program again after an update, when it is the registered one.
    /// The platform entry is not touched: the path has not changed, and the user may have
    /// switched the automatic start off. Returns false when there was nothing to refresh.
    pub fn refresh(&self) -> Result<bool, AutostartError> {
        match self.record() {
            Some(record) if same_program(&record.exe, &self.exe) => {
                self.write_record(&record.exe)?;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// The registered program, when it is another copy that still exists.
    pub fn other_copy(&self) -> Option<PathBuf> {
        self.record()
            .map(|record| record.exe)
            .filter(|exe| exe.exists() && !same_program(exe, &self.exe))
    }

    fn record(&self) -> Option<AutostartRecord> {
        let text = fs::read_to_string(self.record_path()).ok()?;
        serde_json::from_str(&text).ok()
    }

    fn write_record(&self, exe: &Path) -> Result<(), AutostartError> {
        let record = AutostartRecord {
            sha256: sha256_hex(exe)?,
            exe: exe.to_path_buf(),
        };
        fs::create_dir_all(&self.config_dir)?;
        let json = serde_json::to_string_pretty(&record)
            .map_err(|e| AutostartError::Backend(e.to_string()))?;
        Ok(self.replace_record(json.as_bytes())?)
    }

    fn replace_record(&self, json: &[u8]) -> io::Result<()> {
        let tmp = self.record_path().with_extension("json.tmp");
        fs::write(&tmp, json)?;
        fs::rename(&tmp, self.record_path())
    }

    pub fn uninstall(&self) -> Result<(), AutostartError> {
        self.remove_entry()?;
        remove_if_present(&self.record_path())
    }

    /// Whether the platform entry exists.
    pub fn is_installed(&self) -> bool {
        self.entry_exists()
    }

    /// Recomputes the SHA-256 of the registered binary. Call once at collector start.
    pub fn verify(&self) -> Verification {
        let Some(record) = self.record() else {
            // No usable record: harmless without an entry, but with one the binary that starts
            // at login can no longer be checked.
            return if self.entry_exists() {
                Verification::RecordMissing
            } else {
                Verification::NotInstalled
            };
        };
        match sha256_hex(&record.exe) {
            Ok(actual) if actual == record.sha256 => Verification::Ok,
            Ok(actual) => Verification::HashChanged {
                expected: record.sha256,
                actual,
            },
            Err(_) => Verification::ExeMissing,
        }
    }

    #[cfg(not(windows))]
    fn write_entry(&self, exe: &Path) -> Result<(), AutostartError> {
        let file = self.desktop_file();
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        let content = format!(
            "[Desktop Entry]\nType=Application\nName=KernelPulse collector\n\
             Comment=KernelPulse background collector\nExec={}\nTerminal=false\n\
             X-GNOME-Autostart-enabled=true\n",
            desktop_exec(exe)
        );
        fs::write(file, content)?;
        Ok(())
    }

    #[cfg(not(windows))]
    fn remove_entry(&self) -> Result<(), AutostartError> {
        remove_if_present(&self.desktop_file())
    }

    #[cfg(not(windows))]
    fn entry_exists(&self) -> bool {
        self.desktop_file().exists()
    }

    #[cfg(windows)]
    fn launcher(&self, exe: &Path) -> Result<auto_launch::AutoLaunch, AutostartError> {
        let value = run_value(exe);
        auto_launch::AutoLaunchBuilder::new()
            .set_app_name(ENTRY_NAME)
            .set_app_path(&value)
            .set_windows_enable_mode(auto_launch::WindowsEnableMode::CurrentUser)
            .build()
            .map_err(|e| AutostartError::Backend(e.to_string()))
    }

    /// File that replaces the `Run` value when [`Self::with_desktop_dir`] was called.
    #[cfg(windows)]
    fn stand_in(&self) -> Option<PathBuf> {
        self.desktop_dir.as_ref().map(|dir| dir.join(ENTRY_NAME))
    }

    #[cfg(windows)]
    fn write_entry(&self, exe: &Path) -> Result<(), AutostartError> {
        if let Some(file) = self.stand_in() {
            return Ok(fs::write(file, run_value(exe))?);
        }
        self.launcher(exe)?
            .enable()
            .map_err(|e| AutostartError::Backend(e.to_string()))
    }

    #[cfg(windows)]
    fn remove_entry(&self) -> Result<(), AutostartError> {
        if let Some(file) = self.stand_in() {
            return remove_if_present(&file);
        }
        // Unconditional: `is_enabled` is also false when the entry is switched off in the Task
        // Manager (or when the registry cannot be read) while its `Run` value is still there.
        // `disable` tolerates a value that does not exist.
        self.launcher(&self.exe)?
            .disable()
            .map_err(|e| AutostartError::Backend(e.to_string()))
    }

    /// `auto-launch` cannot tell "registered" from "enabled" (it reports an entry switched off in
    /// the Task Manager as absent), so the record written at installation, which only
    /// `uninstall` removes, counts as well.
    #[cfg(windows)]
    fn entry_exists(&self) -> bool {
        if let Some(file) = self.stand_in() {
            return file.exists() || self.record_path().exists();
        }
        let enabled = self
            .launcher(&self.exe)
            .and_then(|l| {
                l.is_enabled()
                    .map_err(|e| AutostartError::Backend(e.to_string()))
            })
            .unwrap_or(false);
        enabled || self.record_path().exists()
    }
}

/// Whether two paths name the same program, links resolved.
fn same_program(a: &Path, b: &Path) -> bool {
    let resolve = |p: &Path| {
        p.canonicalize()
            .map_or_else(|_| normalize(p), strip_verbatim)
    };
    let (a, b) = (resolve(a), resolve(b));
    starts_with_case(&a, &b, cfg!(windows)) && starts_with_case(&b, &a, cfg!(windows))
}

fn remove_if_present(file: &Path) -> Result<(), AutostartError> {
    match fs::remove_file(file) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Drops the `\\?\` prefix that `canonicalize` adds on Windows; a no-op elsewhere.
fn strip_verbatim(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => path,
    }
}

#[cfg(test)]
mod location_tests {
    use super::*;

    #[test]
    fn normalize_strips_verbatim_prefix_even_when_path_is_missing() {
        assert_eq!(
            normalize(Path::new(r"\\?\C:\Temp")),
            PathBuf::from(r"C:\Temp")
        );
        assert_eq!(normalize(Path::new(r"C:\Temp")), PathBuf::from(r"C:\Temp"));
    }

    #[test]
    fn violation_matches_case_insensitively_when_asked() {
        let policy = LocationPolicy {
            temp_dirs: vec![PathBuf::from("/Users/Jeremy/Temp")],
            download_dirs: Vec::new(),
        };
        let exe = Path::new("/users/jeremy/TEMP/x.exe");
        assert!(policy.violation_with(exe, true).is_some());
        assert!(policy.violation_with(exe, false).is_none());
    }

    #[test]
    fn prefix_match_can_ignore_case() {
        let dir = Path::new("/Users/Jeremy/Temp");
        let exe = Path::new("/users/jeremy/TEMP/x.exe");
        assert!(starts_with_case(exe, dir, true));
        assert!(!starts_with_case(exe, dir, false));
        assert!(!starts_with_case(
            Path::new("/users/jeremy/Temporary/x"),
            dir,
            true
        ));
    }
}
