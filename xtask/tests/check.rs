//! Tests of `cargo xtask check` and `cargo xtask install-hooks`.
//!
//! The `xtask` binary is launched as a child process; its environment is set with
//! `Command::env` only (never `set_var`, which would leak into the other tests).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

fn xtask() -> Command {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
}

fn write(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// The repository `deny.toml`, copied into temporary crates so `cargo deny` has a policy.
fn repo_deny_toml() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../deny.toml")
}

/// A tiny standalone crate that passes every local step; `source` is the content of `src/lib.rs`.
fn temp_crate(source: &str) -> TempDir {
    let dir = TempDir::new().unwrap();
    write(
        dir.path(),
        "Cargo.toml",
        "[package]\nname = \"tmpcrate\"\nversion = \"0.1.0\"\nedition = \"2024\"\nlicense = \"MIT\"\n",
    );
    write(dir.path(), "src/lib.rs", source);
    fs::copy(repo_deny_toml(), dir.path().join("deny.toml")).unwrap();
    dir
}

const CLEAN_SOURCE: &str = "/// Adds one.\npub fn add_one(x: u32) -> u32 {\n    x + 1\n}\n";

#[test]
fn fails_when_french_doc_missing() {
    let root = TempDir::new().unwrap();
    write(root.path(), "docs/x.md", "# X\n");
    let output = xtask()
        .args(["check", "--docs-only", "--root"])
        .arg(root.path())
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", text(&output));
    let text = text(&output);
    assert!(text.contains("x.fr.md"), "{text}");
}

#[test]
fn plan_directory_is_excluded_from_bilingual_check() {
    let root = TempDir::new().unwrap();
    write(root.path(), "docs/superpowers/plans/p.md", "# Plan\n");
    let output = xtask()
        .args(["check", "--docs-only", "--root"])
        .arg(root.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output));
}

#[test]
fn missing_cargo_toml_fails_instead_of_skipping() {
    let root = TempDir::new().unwrap();
    write(root.path(), "docs/superpowers/plans/p.md", "# Plan\n");
    let output = xtask()
        .args(["check", "--fast", "--offline", "--root"])
        .arg(root.path())
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", text(&output));
    assert!(text(&output).contains("--docs-only"), "{}", text(&output));
}

#[test]
fn docs_only_skips_cargo_steps_loudly() {
    let root = TempDir::new().unwrap();
    let output = xtask()
        .args(["check", "--docs-only", "--root"])
        .arg(root.path())
        .output()
        .unwrap();
    let text = text(&output);
    assert!(output.status.success(), "{text}");
    assert!(text.contains("SKIPPED"), "{text}");
    assert!(text.contains("--docs-only"), "{text}");
}

#[test]
fn default_root_is_workspace_root_when_run_from_subdir() {
    let root = TempDir::new().unwrap();
    write(root.path(), "Cargo.toml", "[workspace]\nmembers = []\n");
    // Only visible when the whole workspace is scanned, not just the working directory.
    write(root.path(), "other/y.md", "# Y\n");
    fs::create_dir_all(root.path().join("docs")).unwrap();
    let output = xtask()
        .args(["check", "--fast", "--offline"])
        .current_dir(root.path().join("docs"))
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", text(&output));
    assert!(text(&output).contains("y.fr.md"), "{}", text(&output));
}

#[test]
fn no_workspace_above_cwd_is_an_error() {
    let root = TempDir::new().unwrap();
    let output = xtask()
        .args(["check", "--fast", "--offline"])
        .current_dir(root.path())
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", text(&output));
    assert!(text(&output).contains("workspace"), "{}", text(&output));
}

#[test]
fn fails_on_unformatted_file() {
    let root = temp_crate("pub fn   add_one( x:u32)->u32{x+1}\n");
    let output = xtask()
        .args(["check", "--fast", "--offline", "--root"])
        .arg(root.path())
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", text(&output));
    assert!(text(&output).contains("cargo fmt"), "{}", text(&output));
}

#[test]
fn lists_missing_tools() {
    let root = temp_crate(CLEAN_SOURCE);
    let output = xtask()
        .args(["check", "--root"])
        .arg(root.path())
        .env("PATH", "")
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", text(&output));
    let text = text(&output);
    assert!(text.contains("install cargo-deny"), "{text}");
    assert!(text.contains("install cargo-audit"), "{text}");
    assert!(text.contains("install cargo-llvm-cov"), "{text}");
}

#[test]
fn windows_check_skipped_loudly_when_target_missing() {
    let root = temp_crate(CLEAN_SOURCE);
    let output = xtask()
        .args(["check", "--fast", "--offline", "--root"])
        .arg(root.path())
        // Names a linker that cannot exist, which simulates a machine without mingw-w64.
        .env("XTASK_MINGW_GCC", "no-such-mingw-gcc")
        .output()
        .unwrap();
    let text = text(&output);
    assert!(text.contains("SKIPPED"), "{text}");
    assert!(text.contains("BUILD.md"), "{text}");
    assert!(output.status.success(), "{text}");
}

#[test]
fn offline_skips_advisory_steps() {
    let root = temp_crate(CLEAN_SOURCE);
    let output = xtask()
        .args(["check", "--fast", "--offline", "--root"])
        .arg(root.path())
        .env("XTASK_MINGW_GCC", "no-such-mingw-gcc")
        .output()
        .unwrap();
    let text = text(&output);
    assert!(text.contains("SKIPPED (offline)"), "{text}");
    assert!(text.contains("cargo audit"), "{text}");
    assert!(text.contains("advisories"), "{text}");
    assert!(output.status.success(), "{text}");
}

#[test]
fn install_hooks_copies_pre_push_script() {
    let root = TempDir::new().unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .args(args)
            .current_dir(root.path())
            .status()
            .unwrap();
        assert!(status.success());
    };
    git(&["init", "--quiet"]);
    write(root.path(), "scripts/pre-push", "#!/bin/sh\nexit 0\n");
    let output = xtask()
        .args(["install-hooks", "--root"])
        .arg(root.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output));
    let installed = root.path().join(".git/hooks/pre-push");
    assert_eq!(
        fs::read_to_string(installed).unwrap(),
        "#!/bin/sh\nexit 0\n"
    );
}
