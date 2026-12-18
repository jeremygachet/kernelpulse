//! What the detail card of the simple mode says about the file of a program (E9): size, dates,
//! version, first sighting, country of the certificate; and the access records of one program.

use std::path::Path;

use kernelpulse_core::access::access_of;
use kernelpulse_core::history::store::Store;
use kernelpulse_core::identity::file_info::{country_code, read_file_info};
use kernelpulse_core::model::{AccessKind, AppAccess};
use kernelpulse_core::platform::shell::explorer_select_args;

fn record(app: &str, kind: AccessKind) -> AppAccess {
    AppAccess {
        app: app.to_string(),
        kind,
        last_start: Some(100.0),
        last_stop: Some(160.0),
        in_use: false,
    }
}

#[test]
fn reads_name_size_and_dates_of_a_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let exe = dir.path().join("tool.exe");
    std::fs::write(&exe, [7u8; 1234]).expect("write");
    let info = read_file_info(&exe, None);
    assert_eq!(info.file_name, "tool.exe");
    assert_eq!(info.size, Some(1234));
    let modified = info.modified.expect("modification time");
    assert!(
        modified > 1_600_000_000.0,
        "a plausible Unix time: {modified}"
    );
    assert_eq!(info.first_seen, None, "no history, no first sighting");
    assert_eq!(info.version, None, "a plain file has no version resource");
    assert_eq!(info.signer_country, None);
}

#[test]
fn a_missing_file_gives_only_its_name() {
    let info = read_file_info(Path::new("/nowhere/ghost"), None);
    assert_eq!(info.file_name, "ghost");
    assert_eq!(info.size, None);
    assert_eq!(info.created, None);
    assert_eq!(info.modified, None);
}

#[test]
fn first_seen_comes_from_the_history() {
    let dir = tempfile::tempdir().expect("tempdir");
    let exe = dir.path().join("seen.exe");
    std::fs::write(&exe, b"x").expect("write");
    let db = dir.path().join("history.db");
    let store = Store::open(&db).expect("store");
    store
        .observe_executable(&exe, "seen.exe", 1, 5.0, 1_700_000_000.0)
        .expect("observe");
    store
        .observe_executable(&exe, "seen.exe", 1, 5.0, 1_800_000_000.0)
        .expect("observe again");
    drop(store);

    assert_eq!(
        read_file_info(&exe, Some(&db)).first_seen,
        Some(1_700_000_000.0),
        "the first sighting, not the last"
    );
    let other = dir.path().join("other.exe");
    assert_eq!(read_file_info(&other, Some(&db)).first_seen, None);
    // A history that cannot be read is no reason to lose the rest.
    let broken = dir.path().join("missing.db");
    assert_eq!(read_file_info(&exe, Some(&broken)).first_seen, None);
    assert_eq!(read_file_info(&exe, Some(&broken)).size, Some(1));
}

#[test]
fn a_country_is_two_letters_or_nothing() {
    assert_eq!(country_code("FR").as_deref(), Some("FR"));
    assert_eq!(country_code(" us ").as_deref(), Some("US"));
    for bad in ["", "F", "FRA", "F1", "<b>", "é\u{301}"] {
        assert_eq!(country_code(bad), None, "{bad:?}");
    }
}

#[test]
fn access_of_one_application_only() {
    let records = vec![
        record("/usr/bin/zoom", AccessKind::Camera),
        record("/usr/bin/other", AccessKind::Camera),
        record("/usr/bin/zoom", AccessKind::Microphone),
    ];
    let kinds: Vec<_> = access_of(&records, "/usr/bin/zoom")
        .map(|a| a.kind)
        .collect();
    assert_eq!(kinds, [AccessKind::Camera, AccessKind::Microphone]);
    assert_eq!(access_of(&records, "/usr/bin/none").count(), 0);
}

#[cfg(windows)]
#[test]
fn access_paths_compare_without_case_on_windows() {
    let records = vec![record(
        r"C:\Program Files\Zoom\Zoom.exe",
        AccessKind::Camera,
    )];
    assert_eq!(
        access_of(&records, r"c:\program files\zoom\zoom.exe").count(),
        1
    );
}

#[test]
fn explorer_selects_the_file() {
    assert_eq!(
        explorer_select_args(Path::new(r"C:\Program Files\App\app.exe")),
        r#"/select,"C:\Program Files\App\app.exe""#
    );
    // A quote cannot end the argument early: it is not a valid character of a Windows path.
    assert!(!explorer_select_args(Path::new("C:\\a\"b.exe")).contains("a\"b"));
}

#[test]
fn first_seen_is_kept_for_a_file_that_cannot_be_read() {
    let dir = tempfile::tempdir().expect("tempdir");
    let gone = dir.path().join("gone.exe");
    let db = dir.path().join("history.db");
    let store = Store::open(&db).expect("store");
    store
        .observe_executable(&gone, "gone.exe", 1, 5.0, 1_700_000_000.0)
        .expect("observe");
    drop(store);
    let info = read_file_info(&gone, Some(&db));
    assert_eq!(info.size, None);
    assert_eq!(info.first_seen, Some(1_700_000_000.0));
}

#[cfg(windows)]
#[test]
fn a_path_past_the_old_limit_gets_the_extended_form() {
    use kernelpulse_core::platform::shell::extended_path;
    let long = format!(r"C:\{}\a.exe", "d".repeat(300));
    assert_eq!(
        extended_path(Path::new(&long)).to_string_lossy(),
        format!(r"\\?\{long}")
    );
    let unc = format!(r"\\server\{}\a.exe", "d".repeat(300));
    assert!(
        extended_path(Path::new(&unc))
            .to_string_lossy()
            .starts_with(r"\\?\UNC\server")
    );
    let short = Path::new(r"C:\Windows\notepad.exe");
    assert_eq!(extended_path(short), short);
}

/// A system file signed through a catalog gives its version and the country of its signer.
/// Read-only; skipped where the file does not exist.
#[cfg(windows)]
#[test]
fn a_signed_system_file_has_a_version_and_a_country() {
    let windir = std::env::var_os("SystemRoot").map(std::path::PathBuf::from);
    let Some(exe) = windir.map(|w| w.join("System32").join("notepad.exe")) else {
        return;
    };
    if !exe.exists() {
        return;
    }
    let info = read_file_info(&exe, None);
    assert!(info.version.is_some(), "{info:?}");
    assert_eq!(info.signer_country.as_deref(), Some("US"), "{info:?}");
}
