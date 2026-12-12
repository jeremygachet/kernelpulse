//! Friendly identification of programs (T28): signatures, catalog, desktop entries, anti-impersonation.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use kernelpulse_core::config::Os;
use kernelpulse_core::identity::catalog::{CatalogMatch, catalog_check, entries};
use kernelpulse_core::identity::linux::path_aliases;
use kernelpulse_core::identity::windows::signature_of;
use kernelpulse_core::identity::{
    BackgroundLookup, CachedLookup, CatalogResult, DirectResult, Env, Identifier, IdentityLookup,
    Impersonation, Signature, SignatureVerifier, identify, sha256,
};
use kernelpulse_core::lang::Lang;

// ---------------------------------------------------------------------------------------------
// Fake signature verifier: scripted answers and call counters.
// ---------------------------------------------------------------------------------------------

struct Fake {
    direct: DirectResult,
    catalog: CatalogResult,
    direct_calls: AtomicUsize,
    catalog_calls: AtomicUsize,
}

impl Fake {
    fn new(direct: DirectResult, catalog: CatalogResult) -> Arc<Self> {
        Arc::new(Self {
            direct,
            catalog,
            direct_calls: AtomicUsize::new(0),
            catalog_calls: AtomicUsize::new(0),
        })
    }

    /// Signed through the catalog only, by "Microsoft Windows" (system files like `svchost.exe`).
    fn microsoft_catalog() -> Arc<Self> {
        Self::new(
            DirectResult::NoSignature,
            CatalogResult::Signed {
                signer: "Microsoft Windows".into(),
            },
        )
    }

    fn calls(&self) -> usize {
        self.direct_calls.load(Ordering::SeqCst) + self.catalog_calls.load(Ordering::SeqCst)
    }
}

impl SignatureVerifier for Fake {
    fn verify_direct(&self, _exe: &Path) -> DirectResult {
        self.direct_calls.fetch_add(1, Ordering::SeqCst);
        self.direct.clone()
    }

    fn verify_catalog(&self, _exe: &Path) -> CatalogResult {
        self.catalog_calls.fetch_add(1, Ordering::SeqCst);
        self.catalog.clone()
    }
}

fn windows_identifier(fake: &Arc<Fake>) -> Identifier {
    let verifier: Arc<dyn SignatureVerifier> = fake.clone();
    Identifier::new(Env::new(Os::Windows, verifier))
}

fn linux_identifier() -> Identifier {
    let verifier: Arc<dyn SignatureVerifier> =
        Fake::new(DirectResult::Unavailable, CatalogResult::Unavailable);
    Identifier::new(Env::new(Os::Linux, verifier))
}

const SVCHOST: &str = r"C:\Windows\System32\svchost.exe";

// ---------------------------------------------------------------------------------------------
// Linux sources
// ---------------------------------------------------------------------------------------------

fn fixture_desktop_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("desktop")
}

fn write_png_like(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // The core never decodes the icon: it only locates the file.
    std::fs::write(path, b"\x89PNG\r\n\x1a\n").unwrap();
}

fn linux_with_desktop_files(icon_root: &Path) -> Identifier {
    let verifier: Arc<dyn SignatureVerifier> =
        Fake::new(DirectResult::Unavailable, CatalogResult::Unavailable);
    let mut env = Env::new(Os::Linux, verifier);
    env.desktop_dirs = vec![fixture_desktop_dir()];
    env.icon_roots = vec![icon_root.to_path_buf()];
    Identifier::new(env)
}

#[test]
fn desktop_entry_gives_name_and_icon() {
    let icons = tempfile::tempdir().unwrap();
    let png = icons.path().join("hicolor/48x48/apps/fixture-app.png");
    write_png_like(&png);
    // A smaller size exists too: the 48 px one is preferred.
    write_png_like(&icons.path().join("hicolor/16x16/apps/fixture-app.png"));
    let id = linux_with_desktop_files(icons.path());

    let en = id.identify(Path::new("/opt/fixture-app/bin/fixture-app"), Lang::En);
    assert_eq!(en.display_name, "Fixture App");
    assert_eq!(en.icon_key.as_deref(), png.to_str());

    let fr = id.identify(Path::new("/opt/fixture-app/bin/fixture-app"), Lang::Fr);
    assert_eq!(fr.display_name, "Application Fixture");
}

#[test]
fn desktop_entry_matches_exec_with_wrapper_and_quotes() {
    let icons = tempfile::tempdir().unwrap();
    let id = linux_with_desktop_files(icons.path());
    let identity = id.identify(Path::new("/opt/vector-only/vector-only"), Lang::En);
    assert_eq!(identity.display_name, "Vector Only");
}

#[test]
fn desktop_entry_matches_startup_wm_class_and_absolute_icon() {
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("icon.png");
    write_png_like(&png);
    // The Exec of this entry is a wrapper; the executable is found through StartupWMClass.
    std::fs::write(
        dir.path().join("wmclass.desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=Window Class App\n\
             Exec=launcher-wrapper --run\nIcon={}\nStartupWMClass=wmclassapp\n",
            png.display()
        ),
    )
    .unwrap();
    let verifier: Arc<dyn SignatureVerifier> =
        Fake::new(DirectResult::Unavailable, CatalogResult::Unavailable);
    let mut env = Env::new(Os::Linux, verifier);
    env.desktop_dirs = vec![dir.path().to_path_buf()];
    let identity = Identifier::new(env).identify(Path::new("/usr/lib/wmclassapp"), Lang::En);
    assert_eq!(identity.display_name, "Window Class App");
    assert_eq!(identity.icon_key.as_deref(), png.to_str());
}

#[test]
fn desktop_entry_with_svg_only_icon_has_no_icon_key() {
    let icons = tempfile::tempdir().unwrap();
    let svg = icons.path().join("hicolor/scalable/apps/vector-only.svg");
    std::fs::create_dir_all(svg.parent().unwrap()).unwrap();
    std::fs::write(&svg, "<svg/>").unwrap();
    let id = linux_with_desktop_files(icons.path());
    let identity = id.identify(Path::new("/opt/vector-only/vector-only"), Lang::En);
    assert_eq!(identity.display_name, "Vector Only");
    assert_eq!(identity.icon_key, None, "SVG icons are not decoded");
}

#[test]
fn pixmaps_png_is_used_when_the_theme_has_none() {
    let icons = tempfile::tempdir().unwrap();
    let png = icons.path().join("fixture-app.png");
    write_png_like(&png);
    let id = linux_with_desktop_files(icons.path());
    let identity = id.identify(Path::new("/opt/fixture-app/bin/fixture-app"), Lang::En);
    assert_eq!(identity.icon_key.as_deref(), png.to_str());
}

/// An `Identifier` reading the `.desktop` files of `dir`.
fn linux_with_desktop_dir(dir: &Path) -> Identifier {
    let verifier: Arc<dyn SignatureVerifier> =
        Fake::new(DirectResult::Unavailable, CatalogResult::Unavailable);
    let mut env = Env::new(Os::Linux, verifier);
    env.desktop_dirs = vec![dir.to_path_buf()];
    Identifier::new(env)
}

#[test]
fn desktop_entry_is_not_given_to_a_same_named_binary_outside_system_folders() {
    let desktops = tempfile::tempdir().unwrap();
    std::fs::write(
        desktops.path().join("firefox.desktop"),
        "[Desktop Entry]\nType=Application\nName=Firefox Web Browser\nExec=firefox %u\n\
         StartupWMClass=firefox\n",
    )
    .unwrap();
    let id = linux_with_desktop_dir(desktops.path());

    let work = tempfile::tempdir().unwrap();
    let fake = work.path().join("firefox");
    std::fs::write(&fake, b"#!/bin/sh\n").unwrap();
    let identity = id.identify(&fake, Lang::En);
    assert_eq!(
        identity.display_name, "firefox",
        "basename alone proves nothing"
    );
    assert_eq!(identity.icon_key, None);

    // The same names in a root-owned system folder are the real program.
    let real = id.identify(Path::new("/usr/lib/firefox/firefox"), Lang::En);
    assert_eq!(real.display_name, "Firefox Web Browser");
}

#[test]
fn desktop_entry_matches_an_absolute_exec_path_anywhere() {
    let work = tempfile::tempdir().unwrap();
    let app = work.path().join("portable-app");
    std::fs::write(&app, b"x").unwrap();
    let desktops = tempfile::tempdir().unwrap();
    std::fs::write(
        desktops.path().join("portable.desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=Portable App\nExec={} %U\n",
            std::fs::canonicalize(&app).unwrap().display()
        ),
    )
    .unwrap();
    let identity = linux_with_desktop_dir(desktops.path()).identify(&app, Lang::En);
    assert_eq!(identity.display_name, "Portable App");
}

#[test]
fn desktop_entries_of_launchers_do_not_label_unrelated_programs() {
    let desktops = tempfile::tempdir().unwrap();
    std::fs::write(
        desktops.path().join("game.desktop"),
        "[Desktop Entry]\nType=Application\nName=Some Game\nExec=java -jar x.jar\n",
    )
    .unwrap();
    std::fs::write(
        desktops.path().join("flatpak-firefox.desktop"),
        "[Desktop Entry]\nType=Application\nName=Firefox\n\
         Exec=/usr/bin/flatpak run org.mozilla.firefox\n",
    )
    .unwrap();
    std::fs::write(
        desktops.path().join("script.desktop"),
        "[Desktop Entry]\nType=Application\nName=Some Script\n\
         Exec=/usr/bin/python3 /opt/x/x.py\n",
    )
    .unwrap();
    let id = linux_with_desktop_dir(desktops.path());
    for path in [
        "/usr/bin/java",
        "/usr/bin/flatpak",
        "/usr/bin/python3",
        "/usr/bin/python3.12",
    ] {
        // The name is the file name after symlinks (`python3` may be `python3.14`).
        let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path));
        let expected = resolved.file_name().unwrap().to_string_lossy().into_owned();
        let identity = id.identify(Path::new(path), Lang::En);
        assert_eq!(identity.display_name, expected, "{path}");
        assert_eq!(identity.icon_key, None, "{path}");
    }
}

#[test]
fn path_aliases_cover_merged_usr() {
    let aliases = path_aliases(Path::new("/usr/bin/ls"));
    assert!(aliases.contains(&PathBuf::from("/usr/bin/ls")));
    assert!(aliases.contains(&PathBuf::from("/bin/ls")));
    let aliases = path_aliases(Path::new("/sbin/init"));
    assert!(aliases.contains(&PathBuf::from("/sbin/init")));
    assert!(aliases.contains(&PathBuf::from("/usr/sbin/init")));
    let aliases = path_aliases(Path::new("/opt/app/bin/app"));
    assert_eq!(aliases, vec![PathBuf::from("/opt/app/bin/app")]);
}

fn dpkg_available() -> bool {
    std::process::Command::new("dpkg")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[test]
fn dpkg_owned_binary_is_packaged() {
    if !dpkg_available() {
        eprintln!("skipped: dpkg is not installed on this machine");
        return;
    }
    let ls = Path::new("/usr/bin/ls");
    if !ls.exists() {
        eprintln!("skipped: /usr/bin/ls does not exist");
        return;
    }
    let identity = identify(ls, Lang::En);
    assert_eq!(
        identity.signature,
        Signature::Packaged {
            manager: "dpkg".into()
        }
    );
    assert!(identity.package.is_some());
}

#[test]
fn unknown_binary_in_tmp_is_unsigned() {
    if !dpkg_available() {
        // Without a package manager to ask, the answer is `Unknown` (see CR14 test below).
        eprintln!("skipped: dpkg is not installed on this machine");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("mystery-tool");
    std::fs::write(&exe, b"not a real program").unwrap();
    let identity = identify(&exe, Lang::En);
    assert_eq!(identity.signature, Signature::Unsigned);
    assert_eq!(identity.display_name, "mystery-tool");
    assert_eq!(identity.description, None);
    assert_eq!(identity.impersonation, None);
}

#[test]
fn missing_file_is_unknown() {
    let dir = tempfile::tempdir().unwrap();
    let identity = linux_identifier().identify(&dir.path().join("gone"), Lang::En);
    assert_eq!(identity.signature, Signature::Unknown);
}

// ---------------------------------------------------------------------------------------------
// Catalog
// ---------------------------------------------------------------------------------------------

#[test]
fn catalog_has_fr_and_en_for_every_entry() {
    assert!(entries().len() >= 100, "expected about 150 entries");
    for e in entries() {
        assert!(
            !e.description.en.trim().is_empty(),
            "{}: no EN text",
            e.name
        );
        assert!(
            !e.description.fr.trim().is_empty(),
            "{}: no FR text",
            e.name
        );
        if let Some(title) = &e.title {
            assert!(!title.en.trim().is_empty(), "{}: empty EN title", e.name);
            assert!(!title.fr.trim().is_empty(), "{}: empty FR title", e.name);
        }
    }
}

#[test]
fn catalog_entries_declare_expected_paths() {
    for e in entries() {
        assert!(!e.expected_paths.is_empty(), "{}: no expected path", e.name);
        if e.os == Os::Windows {
            assert!(
                e.expected_signer
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty()),
                "{}: Windows entries need an expected signer",
                e.name
            );
        }
    }
}

#[test]
fn catalog_names_are_unique_per_os() {
    let mut seen = std::collections::HashSet::new();
    for e in entries() {
        assert!(
            seen.insert((e.os, e.name.to_ascii_lowercase())),
            "duplicate catalog entry {}",
            e.name
        );
    }
}

#[test]
fn catalog_explains_common_system_processes() {
    for (name, os) in [
        ("systemd", Os::Linux),
        ("svchost.exe", Os::Windows),
        ("explorer.exe", Os::Windows),
        ("vmmem", Os::Windows),
    ] {
        assert!(
            entries().iter().any(|e| e.name == name && e.os == os),
            "{name} is missing from the catalog"
        );
    }
}

#[test]
fn catalog_check_is_case_insensitive_on_windows_only() {
    assert!(matches!(
        catalog_check("svchost.exe", Path::new(SVCHOST), Os::Windows),
        CatalogMatch::Genuine(e) if e.name == "svchost.exe"
    ));
    assert!(matches!(
        catalog_check(
            "SvcHost.EXE",
            Path::new(r"c:\windows\system32\SVCHOST.EXE"),
            Os::Windows
        ),
        CatalogMatch::Genuine(_)
    ));
    assert!(matches!(
        catalog_check(
            "totally-unknown.exe",
            Path::new(r"C:\x\totally-unknown.exe"),
            Os::Windows
        ),
        CatalogMatch::NotListed
    ));
    // A Linux name does not leak into the Windows catalog.
    assert!(matches!(
        catalog_check(
            "systemd",
            Path::new("/usr/lib/systemd/systemd"),
            Os::Windows
        ),
        CatalogMatch::NotListed
    ));
    // Linux paths are case sensitive.
    assert!(matches!(
        catalog_check("systemd", Path::new("/USR/lib/systemd/systemd"), Os::Linux),
        CatalogMatch::WrongPath { .. }
    ));
}

#[test]
fn catalog_check_accepts_both_linux_aliases() {
    for path in ["/usr/lib/systemd/systemd", "/lib/systemd/systemd"] {
        assert!(
            matches!(
                catalog_check("systemd", Path::new(path), Os::Linux),
                CatalogMatch::Genuine(_)
            ),
            "{path}"
        );
    }
}

#[test]
fn catalog_check_matches_truncated_linux_names() {
    // `comm` is limited to 15 characters: "systemd-journald" appears as "systemd-journal".
    assert!(matches!(
        catalog_check(
            "systemd-journal",
            Path::new("/usr/lib/systemd/systemd-journald"),
            Os::Linux
        ),
        CatalogMatch::Genuine(_)
    ));
    assert!(matches!(
        catalog_check("systemd-journal", Path::new("/tmp/x"), Os::Linux),
        CatalogMatch::WrongPath { .. }
    ));
}

#[test]
fn truncated_name_of_a_longer_genuine_program_is_not_impersonation() {
    // `comm` cuts "xdg-desktop-portal-gnome" to "xdg-desktop-por", which is also the start of
    // the catalog entry "xdg-desktop-portal": a different, genuine program must not be flagged.
    for exe in [
        "/usr/libexec/xdg-desktop-portal-gnome",
        "/usr/libexec/xdg-desktop-portal-gtk",
        "/usr/lib/x86_64-linux-gnu/xdg-desktop-portal-kde",
    ] {
        assert!(
            !matches!(
                catalog_check("xdg-desktop-por", Path::new(exe), Os::Linux),
                CatalogMatch::WrongPath { .. }
            ),
            "{exe} must not be an impersonation"
        );
    }
    // The entry itself, truncated by the kernel, is still recognised where it should be.
    assert!(matches!(
        catalog_check(
            "xdg-desktop-por",
            Path::new("/usr/libexec/xdg-desktop-portal"),
            Os::Linux
        ),
        CatalogMatch::Genuine(_)
    ));
}

#[test]
fn truncated_name_from_temp_dir_is_still_impersonation() {
    for exe in [
        "/tmp/xdg-desktop-portal",
        "/tmp/xdg-desktop-portal-gnome",
        "/home/u/.cache/xdg-desktop-portal-gtk",
        // The file name is the truncated name itself.
        "/tmp/xdg-desktop-por",
    ] {
        assert!(
            matches!(
                catalog_check("xdg-desktop-por", Path::new(exe), Os::Linux),
                CatalogMatch::WrongPath { .. }
            ),
            "{exe} must stay an impersonation"
        );
    }
}

#[test]
fn truncated_name_with_a_different_suffix_from_temp_dir_is_still_impersonation() {
    // The kernel shows these files with the same `comm` as the real daemon, so a lookalike whose
    // file name only shares the first 15 characters must be judged on where it lives.
    for (comm, exe) in [
        ("systemd-journal", "/tmp/systemd-journal-evil"),
        ("systemd-journal", "/tmp/systemd-journalx"),
        ("systemd-journal", "/home/u/.cache/systemd-journalctl"),
        ("xdg-desktop-por", "/tmp/xdg-desktop-por-evil"),
    ] {
        assert!(
            matches!(
                catalog_check(comm, Path::new(exe), Os::Linux),
                CatalogMatch::WrongPath { .. }
            ),
            "{exe} (comm {comm}) must stay an impersonation"
        );
    }
    // The same file names in a system directory are not flagged and not vouched for.
    for (comm, exe) in [
        ("systemd-journal", "/usr/lib/systemd/systemd-journal-remote"),
        ("xdg-desktop-por", "/usr/libexec/xdg-desktop-por-other"),
    ] {
        assert!(
            matches!(
                catalog_check(comm, Path::new(exe), Os::Linux),
                CatalogMatch::NotListed
            ),
            "{exe} (comm {comm}) must be NotListed"
        );
    }
}

#[test]
fn processes_without_executable_are_handled_explicitly() {
    // Kernel threads and `vmmem` have no executable file.
    assert!(matches!(
        catalog_check("kthreadd", Path::new(""), Os::Linux),
        CatalogMatch::Genuine(_)
    ));
    assert!(matches!(
        catalog_check("vmmem", Path::new(""), Os::Windows),
        CatalogMatch::Genuine(_)
    ));
    // A regular program whose path is unknown (access denied...) is not "at the wrong place":
    // nothing can be said, so no impersonation alert can come from it.
    assert!(matches!(
        catalog_check("svchost.exe", Path::new(""), Os::Windows),
        CatalogMatch::NotListed
    ));
}

// ---------------------------------------------------------------------------------------------
// Signatures
// ---------------------------------------------------------------------------------------------

#[test]
fn falls_back_to_catalog_when_direct_has_no_signature() {
    let fake = Fake::microsoft_catalog();
    let signature = signature_of(fake.as_ref(), Path::new(r"C:\Windows\notepad.exe"));
    assert_eq!(
        signature,
        Signature::Verified {
            signer: "Microsoft Windows".into()
        }
    );
    assert_eq!(fake.direct_calls.load(Ordering::SeqCst), 1);
    assert_eq!(fake.catalog_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn direct_signature_wins_over_catalog() {
    let fake = Fake::new(
        DirectResult::Signed {
            signer: "Acme Corp".into(),
        },
        CatalogResult::Signed {
            signer: "Microsoft Windows".into(),
        },
    );
    let signature = signature_of(fake.as_ref(), Path::new(r"C:\Tools\acme.exe"));
    assert_eq!(
        signature,
        Signature::Verified {
            signer: "Acme Corp".into()
        }
    );
    assert_eq!(
        fake.catalog_calls.load(Ordering::SeqCst),
        0,
        "no catalog lookup needed"
    );
}

#[test]
fn unsigned_and_invalid_and_unavailable_signatures_are_distinguished() {
    let none = Fake::new(DirectResult::NoSignature, CatalogResult::NotInCatalog);
    assert_eq!(
        signature_of(none.as_ref(), Path::new("a.exe")),
        Signature::Unsigned
    );
    let bad = Fake::new(DirectResult::Invalid, CatalogResult::NotInCatalog);
    assert_eq!(
        signature_of(bad.as_ref(), Path::new("a.exe")),
        Signature::Unsigned
    );
    let off = Fake::new(DirectResult::Unavailable, CatalogResult::Unavailable);
    assert_eq!(
        signature_of(off.as_ref(), Path::new("a.exe")),
        Signature::Unknown
    );
}

#[test]
fn verified_signer_becomes_the_publisher() {
    let fake = Fake::new(
        DirectResult::Signed {
            signer: "Acme Corp".into(),
        },
        CatalogResult::NotInCatalog,
    );
    let identity = windows_identifier(&fake).identify(Path::new(r"C:\Tools\acme.exe"), Lang::En);
    assert_eq!(identity.publisher.as_deref(), Some("Acme Corp"));
    assert_eq!(identity.display_name, "acme.exe");
}

// ---------------------------------------------------------------------------------------------
// Cache, hashing, lookup
// ---------------------------------------------------------------------------------------------

#[test]
fn identity_is_cached() {
    let fake = Fake::microsoft_catalog();
    let id = windows_identifier(&fake);
    let exe = Path::new(r"C:\Tools\cached.exe");
    let first = id.identify(exe, Lang::En);
    let calls_after_first = fake.calls();
    assert!(calls_after_first > 0);
    let second = id.identify(exe, Lang::En);
    assert_eq!(first, second);
    assert_eq!(
        fake.calls(),
        calls_after_first,
        "the second call must not verify again"
    );
    assert_eq!(id.computations(), 1);
}

#[test]
fn identity_cache_is_invalidated_when_the_file_changes() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("tool");
    std::fs::write(&exe, b"v1").unwrap();
    let id = linux_identifier();
    id.identify(&exe, Lang::En);
    id.identify(&exe, Lang::En);
    assert_eq!(id.computations(), 1);

    let file = std::fs::OpenOptions::new().write(true).open(&exe).unwrap();
    file.set_modified(SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    drop(file);
    id.identify(&exe, Lang::En);
    assert_eq!(id.computations(), 2);
}

/// Rewrites `exe` with `content` (same length) and puts its modification time back.
fn rewrite_keeping_mtime(exe: &Path, content: &[u8]) {
    let before = std::fs::metadata(exe).unwrap();
    assert_eq!(before.len(), content.len() as u64, "same size by design");
    let mtime = before.modified().unwrap();
    // Let the file system clock move on: the change time must differ from the first write.
    std::thread::sleep(Duration::from_millis(30));
    std::fs::write(exe, content).unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(exe).unwrap();
    file.set_modified(mtime).unwrap();
    drop(file);
    let after = std::fs::metadata(exe).unwrap();
    assert_eq!(after.len(), before.len());
    assert_eq!(after.modified().unwrap(), mtime, "mtime restored");
}

#[test]
fn same_size_same_mtime_modification_is_not_ignored() {
    // A hash-bound ignore rule must not keep covering a binary that was replaced by one of the
    // same size whose modification time was put back.
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("tool");
    std::fs::write(&exe, b"abc").unwrap();
    let lookup = CachedLookup::with_identifier(Arc::new(linux_identifier()));
    let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(lookup.sha256(&exe).as_deref(), Some(abc));

    rewrite_keeping_mtime(&exe, b"abd");
    let again = lookup.sha256(&exe).unwrap();
    assert_ne!(again, abc, "the cached hash of the old content was served");
    assert_eq!(again, sha256(&exe).unwrap());
}

#[test]
fn same_size_same_mtime_modification_recomputes_the_identity() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("tool");
    std::fs::write(&exe, b"v1").unwrap();
    let id = linux_identifier();
    id.identify(&exe, Lang::En);
    id.identify(&exe, Lang::En);
    assert_eq!(id.computations(), 1);

    rewrite_keeping_mtime(&exe, b"v2");
    id.identify(&exe, Lang::En);
    assert_eq!(id.computations(), 2);
}

#[test]
fn sha256_matches_known_value() {
    let dir = tempfile::tempdir().unwrap();
    let abc = dir.path().join("abc");
    std::fs::write(&abc, b"abc").unwrap();
    assert_eq!(
        sha256(&abc).unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let empty = dir.path().join("empty");
    std::fs::write(&empty, b"").unwrap();
    assert_eq!(
        sha256(&empty).unwrap(),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert!(sha256(&dir.path().join("missing")).is_err());
}

#[test]
fn cached_lookup_gives_signed_publisher_only_and_caches_hashes() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("signed.exe");
    std::fs::write(&exe, b"abc").unwrap();

    let signed = Fake::new(
        DirectResult::Signed {
            signer: "Acme Corp".into(),
        },
        CatalogResult::NotInCatalog,
    );
    let lookup = CachedLookup::with_identifier(Arc::new(windows_identifier(&signed)));
    assert_eq!(lookup.publisher(&exe).as_deref(), Some("Acme Corp"));
    assert_eq!(lookup.publisher(&exe).as_deref(), Some("Acme Corp"));
    assert_eq!(signed.direct_calls.load(Ordering::SeqCst), 1);
    let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(lookup.sha256(&exe).as_deref(), Some(abc));

    // A changed file (new modification time) is hashed again.
    std::fs::write(&exe, b"abd").unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(&exe).unwrap();
    file.set_modified(SystemTime::now() + Duration::from_secs(120))
        .unwrap();
    drop(file);
    let again = lookup.sha256(&exe).unwrap();
    assert_ne!(again, abc);

    // Unsigned program: no publisher (a publisher means a verified signature).
    let unsigned = Fake::new(DirectResult::NoSignature, CatalogResult::NotInCatalog);
    let lookup = CachedLookup::with_identifier(Arc::new(windows_identifier(&unsigned)));
    assert_eq!(lookup.publisher(&exe), None);
    assert_eq!(lookup.sha256(&dir.path().join("missing")), None);
}

// ---------------------------------------------------------------------------------------------
// R2: impersonation of system programs
// ---------------------------------------------------------------------------------------------

#[test]
fn svchost_in_temp_gets_no_trusted_description() {
    let fake = Fake::microsoft_catalog();
    let exe = std::env::temp_dir().join("svchost.exe");
    let identity = windows_identifier(&fake).identify(&exe, Lang::En);
    assert_eq!(identity.description, None);
}

#[test]
fn system_name_from_wrong_path_raises_impersonation() {
    let fake = Fake::microsoft_catalog();
    let exe = std::env::temp_dir().join("svchost.exe");
    let identity = windows_identifier(&fake).identify(&exe, Lang::En);
    assert_eq!(
        identity.impersonation,
        Some(Impersonation {
            claimed: "svchost.exe".into()
        })
    );
    // The display name does not borrow the trusted catalog title either.
    assert_eq!(identity.display_name, "svchost.exe");
    assert!(matches!(
        catalog_check("svchost.exe", &exe, Os::Windows),
        CatalogMatch::WrongPath { claimed } if claimed == "svchost.exe"
    ));
}

#[test]
fn genuine_system_binary_keeps_description() {
    let fake = Fake::microsoft_catalog();
    let id = windows_identifier(&fake);
    for path in [SVCHOST, r"c:\windows\system32\SVCHOST.EXE"] {
        let identity = id.identify(Path::new(path), Lang::En);
        let description = identity.description.expect("catalog description");
        assert!(!description.en.is_empty());
        assert!(!description.fr.is_empty());
        assert_eq!(identity.impersonation, None);
        assert_eq!(
            identity.signature,
            Signature::Verified {
                signer: "Microsoft Windows".into()
            }
        );
    }
}

#[test]
fn wrong_signer_on_system_path_raises_impersonation() {
    let other_signer = Fake::new(
        DirectResult::Signed {
            signer: "Evil Corp".into(),
        },
        CatalogResult::NotInCatalog,
    );
    let identity = windows_identifier(&other_signer).identify(Path::new(SVCHOST), Lang::En);
    assert_eq!(identity.description, None);
    assert_eq!(
        identity.impersonation,
        Some(Impersonation {
            claimed: "svchost.exe".into()
        })
    );

    let unsigned = Fake::new(DirectResult::NoSignature, CatalogResult::NotInCatalog);
    let identity = windows_identifier(&unsigned).identify(Path::new(SVCHOST), Lang::En);
    assert_eq!(identity.description, None);
    assert!(identity.impersonation.is_some());
}

/// Verifier whose first `failures` direct checks are unavailable (sharing violation...), then
/// the file is signed by "Microsoft Windows".
struct Flaky {
    failures: usize,
    direct_calls: AtomicUsize,
}

impl SignatureVerifier for Flaky {
    fn verify_direct(&self, _exe: &Path) -> DirectResult {
        let call = self.direct_calls.fetch_add(1, Ordering::SeqCst);
        if call < self.failures {
            DirectResult::Unavailable
        } else {
            DirectResult::Signed {
                signer: "Microsoft Windows".into(),
            }
        }
    }

    fn verify_catalog(&self, _exe: &Path) -> CatalogResult {
        CatalogResult::Unavailable
    }
}

#[test]
fn unverifiable_signature_on_system_path_is_not_an_impersonation() {
    // Access denied, sharing violation...: the check failed, nothing proves a spoof.
    let off = Fake::new(DirectResult::Unavailable, CatalogResult::Unavailable);
    let identity = windows_identifier(&off).identify(Path::new(SVCHOST), Lang::En);
    assert_eq!(identity.impersonation, None);
    assert_eq!(identity.signature, Signature::Unknown);
    // Without proof of the signer, the trusted catalog text is not given either.
    assert_eq!(identity.description, None);
}

#[test]
fn transient_signature_failure_is_retried() {
    let flaky = Arc::new(Flaky {
        failures: 1,
        direct_calls: AtomicUsize::new(0),
    });
    let verifier: Arc<dyn SignatureVerifier> = flaky.clone();
    let identity =
        Identifier::new(Env::new(Os::Windows, verifier)).identify(Path::new(SVCHOST), Lang::En);
    assert_eq!(identity.impersonation, None);
    assert!(identity.description.is_some(), "second attempt succeeded");
}

#[test]
fn unknown_signature_is_not_kept_in_the_cache_forever() {
    let off = Fake::new(DirectResult::Unavailable, CatalogResult::Unavailable);
    let verifier: Arc<dyn SignatureVerifier> = off.clone();
    let mut env = Env::new(Os::Windows, verifier);
    env.unknown_retry = Duration::ZERO;
    let id = Identifier::new(env);
    id.identify(Path::new(SVCHOST), Lang::En);
    id.identify(Path::new(SVCHOST), Lang::En);
    assert_eq!(
        id.computations(),
        2,
        "an unknown signature is checked again"
    );

    // A known signature stays cached whatever the delay.
    let fake = Fake::microsoft_catalog();
    let verifier: Arc<dyn SignatureVerifier> = fake.clone();
    let mut env = Env::new(Os::Windows, verifier);
    env.unknown_retry = Duration::ZERO;
    let id = Identifier::new(env);
    id.identify(Path::new(SVCHOST), Lang::En);
    id.identify(Path::new(SVCHOST), Lang::En);
    assert_eq!(id.computations(), 1);
}

#[test]
fn path_check_runs_before_signature_check() {
    let fake = Fake::microsoft_catalog();
    let exe = std::env::temp_dir().join("svchost.exe");
    windows_identifier(&fake).identify(&exe, Lang::En);
    assert_eq!(
        fake.calls(),
        0,
        "a wrong path must not trigger a signature check"
    );

    // The right path does verify the signature.
    windows_identifier(&fake).identify(Path::new(SVCHOST), Lang::En);
    assert!(fake.calls() > 0);
}

#[test]
fn genuine_linux_binary_keeps_description_and_wrong_path_is_flagged() {
    let id = linux_identifier();
    for path in ["/usr/lib/systemd/systemd", "/lib/systemd/systemd"] {
        let identity = id.identify(Path::new(path), Lang::Fr);
        assert!(identity.description.is_some(), "{path}");
        assert_eq!(identity.impersonation, None, "{path}");
    }
    let fake = id.identify(Path::new("/tmp/evil/systemd"), Lang::En);
    assert_eq!(fake.description, None);
    assert_eq!(
        fake.impersonation,
        Some(Impersonation {
            claimed: "systemd".into()
        })
    );
}

// ---------------------------------------------------------------------------------------------
// CR10: per-user catalog paths must not depend on the account KernelPulse runs under.
// ---------------------------------------------------------------------------------------------

#[test]
fn per_user_catalog_paths_match_other_accounts_profiles() {
    use kernelpulse_core::identity::catalog::catalog_check_with;
    // KernelPulse runs as user A (or as a service whose LocalAppData is the system profile).
    let vars = |name: &str| match name.to_ascii_lowercase().as_str() {
        "localappdata" => Some(r"C:\Users\A\AppData\Local".to_string()),
        _ => None,
    };
    for (name, exe) in [
        (
            "chrome.exe",
            r"C:\Users\B\AppData\Local\Google\Chrome\Application\chrome.exe",
        ),
        (
            "msedge.exe",
            r"C:\Users\B\AppData\Local\Microsoft\Edge\Application\msedge.exe",
        ),
        (
            "Code.exe",
            r"D:\Users\Zoë\AppData\Local\Programs\Microsoft VS Code\Code.exe",
        ),
    ] {
        assert!(
            matches!(
                catalog_check_with(name, Path::new(exe), Os::Windows, &vars),
                CatalogMatch::Genuine(_)
            ),
            "{name} in another user's profile must be genuine"
        );
    }
    // A wrong folder inside a profile is still a wrong path.
    assert!(matches!(
        catalog_check_with(
            "chrome.exe",
            Path::new(r"C:\Users\B\AppData\Local\Temp\chrome.exe"),
            Os::Windows,
            &vars
        ),
        CatalogMatch::WrongPath { .. }
    ));
    assert!(matches!(
        catalog_check_with(
            "chrome.exe",
            Path::new(r"C:\ProgramData\Google\Chrome\Application\chrome.exe"),
            Os::Windows,
            &vars
        ),
        CatalogMatch::WrongPath { .. }
    ));
}

// ---------------------------------------------------------------------------------------------
// CR11: legitimate Linux locations the catalog must know (snap, userspace `watchdog`).
// ---------------------------------------------------------------------------------------------

#[test]
fn linux_catalog_accepts_snap_and_userspace_locations() {
    for (name, path) in [
        ("snapd", "/snap/snapd/21759/usr/lib/snapd/snapd"),
        (
            "snapd",
            "/var/lib/snapd/snap/snapd/21759/usr/lib/snapd/snapd",
        ),
        ("bash", "/snap/core22/1380/usr/bin/bash"),
        ("dash", "/snap/core22/1380/usr/bin/dash"),
        ("sudo", "/snap/core22/1380/usr/bin/sudo"),
        ("login", "/snap/core22/1380/usr/bin/login"),
        // The Debian `watchdog` daemon shares its name with a kernel thread.
        ("watchdog", "/usr/sbin/watchdog"),
        ("watchdog", "/usr/bin/watchdog"),
    ] {
        assert!(
            matches!(
                catalog_check(name, Path::new(path), Os::Linux),
                CatalogMatch::Genuine(_)
            ),
            "{name} at {path} must be genuine"
        );
    }
    // The kernel thread itself has no executable.
    assert!(matches!(
        catalog_check("watchdog", Path::new(""), Os::Linux),
        CatalogMatch::Genuine(_)
    ));
    // Impersonation stays detected: a snap path does not excuse a program outside /snap.
    for (name, path) in [
        ("snapd", "/tmp/snapd"),
        ("bash", "/home/u/snap/bash"),
        ("kworker", "/tmp/kworker"),
        ("watchdog", "/tmp/watchdog"),
    ] {
        assert!(
            matches!(
                catalog_check(name, Path::new(path), Os::Linux),
                CatalogMatch::WrongPath { .. }
            ),
            "{name} at {path} must stay a wrong path"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// CR12: a signature that could not be checked must not be cached as "no publisher".
// ---------------------------------------------------------------------------------------------

struct Switch {
    working: std::sync::atomic::AtomicBool,
}

impl SignatureVerifier for Switch {
    fn verify_direct(&self, _exe: &Path) -> DirectResult {
        if self.working.load(Ordering::SeqCst) {
            DirectResult::Signed {
                signer: "Acme Corp".into(),
            }
        } else {
            DirectResult::Unavailable
        }
    }

    fn verify_catalog(&self, _exe: &Path) -> CatalogResult {
        CatalogResult::Unavailable
    }
}

#[test]
fn cached_lookup_retries_a_publisher_whose_signature_was_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("app.exe");
    std::fs::write(&exe, b"abc").unwrap();
    let switch = Arc::new(Switch {
        working: std::sync::atomic::AtomicBool::new(false),
    });
    let verifier: Arc<dyn SignatureVerifier> = switch.clone();
    let mut env = Env::new(Os::Windows, verifier);
    env.unknown_retry = Duration::ZERO;
    let lookup = CachedLookup::with_identifier(Arc::new(Identifier::new(env)));

    // The verification fails (locked file, transient WinVerifyTrust error): no publisher yet.
    assert_eq!(lookup.publisher(&exe), None);
    // It works later, with the file unchanged: the publisher must now be found.
    switch.working.store(true, Ordering::SeqCst);
    assert_eq!(lookup.publisher(&exe).as_deref(), Some("Acme Corp"));
}

// ---------------------------------------------------------------------------------------------
// CR13: identity questions of the ignore rules must never block the caller.
// ---------------------------------------------------------------------------------------------

/// A verifier that does not answer until it is released.
struct Gate {
    open: std::sync::Mutex<bool>,
    cond: std::sync::Condvar,
}

impl Gate {
    fn release(&self) {
        *self.open.lock().unwrap() = true;
        self.cond.notify_all();
    }
}

impl SignatureVerifier for Gate {
    fn verify_direct(&self, _exe: &Path) -> DirectResult {
        let mut open = self.open.lock().unwrap();
        while !*open {
            open = self.cond.wait(open).unwrap();
        }
        DirectResult::Signed {
            signer: "Acme Corp".into(),
        }
    }

    fn verify_catalog(&self, _exe: &Path) -> CatalogResult {
        CatalogResult::Unavailable
    }
}

fn wait_for<T>(mut probe: impl FnMut() -> Option<T>) -> T {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(value) = probe() {
            return value;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "background answer never came"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn background_lookup_answers_none_at_once_then_the_real_value() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("app.exe");
    std::fs::write(&exe, b"abc").unwrap();

    let gate = Arc::new(Gate {
        open: std::sync::Mutex::new(false),
        cond: std::sync::Condvar::new(),
    });
    let verifier: Arc<dyn SignatureVerifier> = gate.clone();
    let lookup = BackgroundLookup::with_identifier(Arc::new(Identifier::new(Env::new(
        Os::Windows,
        verifier,
    ))));

    // The verifier is stuck: the call must still return, without a publisher.
    let started = std::time::Instant::now();
    assert_eq!(lookup.publisher(&exe), None);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "publisher() blocked"
    );
    gate.release();
    let publisher = wait_for(|| lookup.publisher(&exe));
    assert_eq!(publisher, "Acme Corp");

    // The hash is computed off the caller's thread too: the first answer is "not ready".
    assert_eq!(lookup.sha256(&exe), None);
    let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(wait_for(|| lookup.sha256(&exe)), abc);
}

// ---------------------------------------------------------------------------------------------
// CR14: "unsigned" is only said when a package manager was asked and does not own the file.
// ---------------------------------------------------------------------------------------------

#[test]
fn file_with_no_package_manager_to_ask_is_unknown_not_unsigned() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("some-tool");
    std::fs::write(&exe, b"not a real program").unwrap();
    // `Env::new` asks no package manager (as on a machine that has none of dpkg, rpm, pacman).
    let identity = linux_identifier().identify(&exe, Lang::En);
    assert_eq!(identity.signature, Signature::Unknown);
    assert_eq!(identity.package, None);
}
