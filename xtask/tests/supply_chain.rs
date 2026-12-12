//! Tests of `cargo xtask release-checksums` and of the dependency journal step of `cargo xtask check`.
//!
//! The `xtask` binary is launched as a child process.

use std::fs;
use std::path::Path;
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

fn checksums(dir: &Path) -> Output {
    xtask().arg("release-checksums").arg(dir).output().unwrap()
}

const SHA_ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
const SHA_EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
const SHA_HELLO: &str = "5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03";

#[test]
fn checksums_file_is_sha256sum_compatible() {
    let dir = TempDir::new().unwrap();
    // Written out of order on purpose: the output is sorted by name.
    write(dir.path(), "c.txt", "hello\n");
    write(dir.path(), "a.txt", "abc");
    write(dir.path(), "b.bin", "");
    let output = checksums(dir.path());
    assert!(output.status.success(), "{}", text(&output));
    let content = fs::read_to_string(dir.path().join("SHA256SUMS")).unwrap();
    let expected = format!("{SHA_ABC}  a.txt\n{SHA_EMPTY}  b.bin\n{SHA_HELLO}  c.txt\n");
    assert_eq!(content, expected);
}

#[test]
fn checksums_cover_every_artifact_and_skip_itself() {
    let dir = TempDir::new().unwrap();
    write(dir.path(), "kernelpulse.exe", "abc");
    write(dir.path(), "kernelpulse", "hello\n");
    assert!(checksums(dir.path()).status.success());
    let first = fs::read_to_string(dir.path().join("SHA256SUMS")).unwrap();
    assert_eq!(first.lines().count(), 2, "{first}");
    assert!(first.contains("  kernelpulse.exe\n") && first.contains("  kernelpulse\n"));
    // A second run must not list `SHA256SUMS` and must produce the same file.
    assert!(checksums(dir.path()).status.success());
    let second = fs::read_to_string(dir.path().join("SHA256SUMS")).unwrap();
    assert_eq!(first, second);
    assert!(!second.contains("SHA256SUMS"));
}

#[test]
fn checksums_fail_on_empty_dir() {
    let dir = TempDir::new().unwrap();
    let output = checksums(dir.path());
    assert!(!output.status.success(), "{}", text(&output));
    assert!(!dir.path().join("SHA256SUMS").exists());
    // A directory holding only a stale `SHA256SUMS` has no artifact either.
    write(dir.path(), "SHA256SUMS", "stale\n");
    assert!(!checksums(dir.path()).status.success());
}

// ---------------------------------------------------------------- dependency journal

const JOURNAL_HEADER: &str = "| Crate | Version | Purpose | Licence | Last release | Known `unsafe` | Decision |\n|---|---|---|---|---|---|---|\n";

fn journal_row(name: &str) -> String {
    format!("| {name} | 1 | test | MIT | 2026-01-01 | none | keep |\n")
}

/// A standalone workspace declaring `deps`; the journal lists `reviewed`.
fn temp_repo(deps: &[&str], reviewed: &[&str]) -> TempDir {
    let dir = TempDir::new().unwrap();
    let mut manifest = String::from(
        "[package]\nname = \"tmpcrate\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[workspace]\n\n[workspace.dependencies]\n",
    );
    for dep in deps {
        manifest.push_str(&format!("{dep} = \"1\"\n"));
    }
    write(dir.path(), "Cargo.toml", &manifest);
    write(dir.path(), "src/lib.rs", "");
    let mut journal = String::from(JOURNAL_HEADER);
    for name in reviewed {
        journal.push_str(&journal_row(name));
    }
    write(dir.path(), "docs/security/DEPENDENCIES.md", &journal);
    let lock = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(lock.status.success(), "{}", text(&lock));
    dir
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output));
}

fn supply_chain(root: &Path) -> Output {
    xtask()
        .args(["check", "--supply-chain-only", "--root"])
        .arg(root)
        .output()
        .unwrap()
}

#[test]
fn fails_when_dependency_not_reviewed() {
    let dir = temp_repo(&["alpha", "mysterycrate"], &["alpha"]);
    let output = supply_chain(dir.path());
    assert!(!output.status.success(), "{}", text(&output));
    let text = text(&output);
    assert!(text.contains("mysterycrate"), "{text}");
    assert!(!text.contains("`alpha`"), "{text}");
}

#[test]
fn passes_when_every_dependency_is_reviewed() {
    let dir = temp_repo(&["alpha", "beta"], &["alpha", "beta"]);
    git(dir.path(), &["init", "-q"]);
    git(dir.path(), &["add", "."]);
    let output = supply_chain(dir.path());
    assert!(output.status.success(), "{}", text(&output));
}

#[test]
fn fails_when_lock_file_untracked() {
    let dir = temp_repo(&["alpha"], &["alpha"]);
    git(dir.path(), &["init", "-q"]);
    git(
        dir.path(),
        &["add", "Cargo.toml", "src", "docs/security/DEPENDENCIES.md"],
    );
    let output = supply_chain(dir.path());
    assert!(!output.status.success(), "{}", text(&output));
    assert!(text(&output).contains("Cargo.lock"), "{}", text(&output));
}

#[test]
fn xtask_runtime_dependencies_are_used_by_the_shipped_code() {
    // CR68: a crate only used by the tests (tempfile) belongs in [dev-dependencies], not in the
    // tool that is built and shipped.
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = fs::read_to_string(crate_dir.join("Cargo.toml")).unwrap();
    let mut in_dependencies = false;
    let mut runtime = Vec::new();
    for line in manifest.lines() {
        if line.starts_with('[') {
            in_dependencies = line.trim() == "[dependencies]";
        } else if in_dependencies && line.contains('=') {
            let name = line.split(['=', '.']).next().unwrap().trim();
            runtime.push(name.replace('-', "_"));
        }
    }
    assert!(!runtime.is_empty());
    let mut source = String::new();
    for entry in fs::read_dir(crate_dir.join("src")).unwrap() {
        source.push_str(&fs::read_to_string(entry.unwrap().path()).unwrap());
    }
    let unused: Vec<&String> = runtime
        .iter()
        .filter(|n| !source.contains(n.as_str()))
        .collect();
    assert!(
        unused.is_empty(),
        "[dependencies] of xtask not used by xtask/src (move to [dev-dependencies]): {unused:?}"
    );
}

// ---------------------------------------------------------------- security policy

#[test]
fn security_policy_exists_in_both_languages() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let english = fs::read_to_string(root.join("SECURITY.md")).expect("SECURITY.md is missing");
    let french =
        fs::read_to_string(root.join("SECURITY.fr.md")).expect("SECURITY.fr.md is missing");
    // The titles are translated: compare the section structure (count and levels).
    let levels = |text: &str| -> Vec<usize> {
        text.lines()
            .filter(|line| line.starts_with('#'))
            .map(|line| line.chars().take_while(|c| *c == '#').count())
            .collect()
    };
    assert!(!levels(&english).is_empty());
    assert_eq!(levels(&english), levels(&french));
}

// ---------------------------------------------------------------- yanked crates (T23-09 / F02)

#[test]
fn deny_toml_denies_yanked_crates() {
    let deny = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../deny.toml"))
        .expect("deny.toml is missing");
    let advisories = deny
        .split("\n[")
        .find(|section| section.starts_with("advisories]"))
        .expect("deny.toml has no [advisories] section");
    let denied = advisories.lines().any(|line| {
        let compact: String = line.split_whitespace().collect();
        compact == "yanked=\"deny\""
    });
    assert!(
        denied,
        "[advisories] must set yanked = \"deny\" so that yanked crates fail `cargo deny`"
    );
}
