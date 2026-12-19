//! The installation scripts, exercised by their own test script with fake programs, temporary
//! folders and, on Windows, a throw-away registry key.

#![cfg(any(windows, target_os = "linux"))]

use std::path::Path;
use std::process::Command;

#[test]
fn installation_scripts_pass_their_tests() {
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("workspace root")
        .join("scripts");
    let mut command = if cfg!(windows) {
        let mut c = Command::new("powershell.exe");
        c.args(["-NoProfile", "-NonInteractive"])
            .args(["-ExecutionPolicy", "Bypass", "-File"])
            .arg(scripts.join("windows").join("test.ps1"));
        c
    } else {
        let mut c = Command::new("sh");
        c.arg(scripts.join("linux").join("test.sh"));
        c
    };
    let out = command.output().expect("run the test script");
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
