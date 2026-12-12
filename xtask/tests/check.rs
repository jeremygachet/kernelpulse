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

// ---------------------------------------------------------------- CR69: install-hooks and existing hooks

fn repo_with_hook_script() -> TempDir {
    let root = TempDir::new().unwrap();
    let status = Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(root.path())
        .status()
        .unwrap();
    assert!(status.success());
    write(
        root.path(),
        "scripts/pre-push",
        "#!/bin/sh\n# KernelPulse pre-push hook\nexit 0\n",
    );
    root
}

fn install_hooks(root: &Path, extra: &[&str]) -> Output {
    xtask()
        .args(["install-hooks", "--root"])
        .arg(root)
        .args(extra)
        .output()
        .unwrap()
}

#[test]
fn install_hooks_refuses_to_overwrite_a_foreign_hook() {
    let root = repo_with_hook_script();
    write(root.path(), ".git/hooks/pre-push", "#!/bin/sh\necho mine\n");
    let output = install_hooks(root.path(), &[]);
    assert!(!output.status.success(), "{}", text(&output));
    assert!(text(&output).contains("--force"), "{}", text(&output));
    assert_eq!(
        fs::read_to_string(root.path().join(".git/hooks/pre-push")).unwrap(),
        "#!/bin/sh\necho mine\n"
    );
}

#[test]
fn install_hooks_force_backs_up_the_foreign_hook() {
    let root = repo_with_hook_script();
    write(root.path(), ".git/hooks/pre-push", "#!/bin/sh\necho mine\n");
    let output = install_hooks(root.path(), &["--force"]);
    assert!(output.status.success(), "{}", text(&output));
    assert_eq!(
        fs::read_to_string(root.path().join(".git/hooks/pre-push")).unwrap(),
        "#!/bin/sh\n# KernelPulse pre-push hook\nexit 0\n"
    );
    assert_eq!(
        fs::read_to_string(root.path().join(".git/hooks/pre-push.bak")).unwrap(),
        "#!/bin/sh\necho mine\n"
    );
}

#[test]
fn install_hooks_updates_its_own_previous_hook() {
    let root = repo_with_hook_script();
    write(
        root.path(),
        ".git/hooks/pre-push",
        "#!/bin/sh\n# KernelPulse pre-push hook\nexit 1\n",
    );
    let output = install_hooks(root.path(), &[]);
    assert!(output.status.success(), "{}", text(&output));
    assert!(
        fs::read_to_string(root.path().join(".git/hooks/pre-push"))
            .unwrap()
            .ends_with("exit 0\n")
    );
}

// ---------------------------------------------------------------- CR43: --docs-only with a workspace

#[test]
fn docs_only_in_a_workspace_runs_only_the_documentation_step() {
    // A root that has a Cargo.toml: `--docs-only` must still skip preflight and every cargo step.
    // An empty PATH makes any attempt to start a tool (or even preflight) fail loudly.
    let root = temp_crate(CLEAN_SOURCE);
    write(root.path(), "docs/x.md", "# X\n");
    write(root.path(), "docs/x.fr.md", "# X\n");
    let output = xtask()
        .args(["check", "--docs-only", "--root"])
        .arg(root.path())
        .env("PATH", "")
        .output()
        .unwrap();
    let text = text(&output);
    assert!(output.status.success(), "{text}");
    assert!(text.contains("SKIPPED"), "{text}");
    assert!(text.contains("--docs-only"), "{text}");
    assert!(!text.contains("missing tools"), "{text}");
}

#[test]
fn docs_only_in_a_workspace_still_checks_the_documentation() {
    let root = temp_crate(CLEAN_SOURCE);
    write(root.path(), "docs/x.md", "# X\n");
    let output = xtask()
        .args(["check", "--docs-only", "--root"])
        .arg(root.path())
        .env("PATH", "")
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", text(&output));
    assert!(text(&output).contains("x.fr.md"), "{}", text(&output));
}

// ---------------------------------------------------------------- CR42: stale Cargo.lock

fn run_in(root: &Path, program: &str, args: &[&str]) {
    let output = Command::new(program)
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output));
}

#[test]
fn stale_lock_file_is_reported_and_left_untouched() {
    let root = temp_crate(CLEAN_SOURCE);
    run_in(root.path(), "cargo", &["generate-lockfile", "--offline"]);
    // Make the committed lock stale: it records another version than the manifest declares.
    let lock_path = root.path().join("Cargo.lock");
    let stale = fs::read_to_string(&lock_path)
        .unwrap()
        .replace("version = \"0.1.0\"", "version = \"0.0.9\"");
    fs::write(&lock_path, &stale).unwrap();
    run_in(root.path(), "git", &["init", "-q"]);
    run_in(root.path(), "git", &["add", "."]);
    let output = xtask()
        .args(["check", "--fast", "--offline", "--root"])
        .arg(root.path())
        .env("XTASK_MINGW_GCC", "no-such-mingw-gcc")
        .output()
        .unwrap();
    let text = text(&output);
    assert!(
        !output.status.success(),
        "stale lock went unnoticed: {text}"
    );
    assert!(text.contains("Cargo.lock"), "{text}");
    assert_eq!(
        fs::read_to_string(&lock_path).unwrap(),
        stale,
        "the gate must not rewrite Cargo.lock"
    );
}

#[test]
fn uncommitted_lock_change_is_reported() {
    let root = temp_crate(CLEAN_SOURCE);
    run_in(root.path(), "cargo", &["generate-lockfile", "--offline"]);
    run_in(root.path(), "git", &["init", "-q"]);
    run_in(root.path(), "git", &["add", "."]);
    // A path dependency is added and the lock regenerated, but the lock is not staged.
    write(
        root.path(),
        "helper/Cargo.toml",
        "[package]\nname = \"helper\"\nversion = \"0.1.0\"\nedition = \"2024\"\nlicense = \"MIT\"\n",
    );
    write(root.path(), "helper/src/lib.rs", "");
    write(
        root.path(),
        "Cargo.toml",
        "[package]\nname = \"tmpcrate\"\nversion = \"0.1.0\"\nedition = \"2024\"\nlicense = \"MIT\"\n\n[dependencies]\nhelper = { path = \"helper\" }\n",
    );
    run_in(root.path(), "cargo", &["generate-lockfile", "--offline"]);
    let output = xtask()
        .args(["check", "--supply-chain-only", "--offline", "--root"])
        .arg(root.path())
        .output()
        .unwrap();
    let text = text(&output);
    assert!(!output.status.success(), "{text}");
    assert!(text.contains("Cargo.lock"), "{text}");
}

// ---------------------------------------------------------------- T23-09 / F02: yanked crates fail the gate

/// A fake `cargo` that appends its arguments, one invocation per line, to `<dir>/calls.log` and
/// succeeds; lets a test observe exactly which cargo commands the gate launches.
#[cfg(unix)]
fn recording_cargo(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("fake-cargo");
    let log = dir.join("calls.log");
    fs::write(
        &script,
        format!("#!/bin/sh\necho \"$@\" >> '{}'\nexit 0\n", log.display()),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[cfg(unix)]
#[test]
fn audit_step_denies_yanked_crates() {
    let tools = TempDir::new().unwrap();
    let cargo = recording_cargo(tools.path());
    let root = temp_crate(CLEAN_SOURCE);
    let output = xtask()
        .args(["check", "--fast", "--root"])
        .arg(root.path())
        .env("CARGO", &cargo)
        .env("XTASK_MINGW_GCC", "no-such-mingw-gcc")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output));
    let calls = fs::read_to_string(tools.path().join("calls.log")).unwrap();
    let audit: Vec<&str> = calls
        .lines()
        .filter(|line| line.starts_with("audit"))
        .collect();
    assert_eq!(audit.len(), 1, "expected one `cargo audit` call: {calls}");
    assert!(
        audit[0].contains("--deny yanked"),
        "cargo audit must fail on yanked crates: {}",
        audit[0]
    );
    // The ignore list of deny.toml is still handed over.
    assert!(
        audit[0].contains("--ignore RUSTSEC-2026-0192"),
        "{}",
        audit[0]
    );
}

// ---------------------------------------------------------------- F15: the pre-push hook scans for secrets

/// Writes an executable stub named `name` into `dir` that logs its arguments to `<dir>/<name>.log`
/// and exits with `code`.
#[cfg(unix)]
fn stub_tool(dir: &Path, name: &str, code: i32) {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join(name);
    let log = dir.join(format!("{name}.log"));
    fs::write(
        &script,
        format!(
            "#!/bin/sh\necho \"$@\" >> '{}'\nexit {code}\n",
            log.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Runs the repository `scripts/pre-push` with `tools` as the only `PATH` entry.
#[cfg(unix)]
fn run_pre_push(tools: &Path) -> Output {
    let hook = Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/pre-push");
    Command::new("/bin/sh")
        .arg(hook)
        .env("PATH", tools)
        .output()
        .unwrap()
}

#[cfg(unix)]
#[test]
fn pre_push_runs_gitleaks_then_the_gate() {
    let tools = TempDir::new().unwrap();
    stub_tool(tools.path(), "cargo", 0);
    stub_tool(tools.path(), "gitleaks", 0);
    let output = run_pre_push(tools.path());
    assert!(output.status.success(), "{}", text(&output));
    let leaks = fs::read_to_string(tools.path().join("gitleaks.log")).unwrap();
    assert!(leaks.starts_with("detect"), "{leaks}");
    let gate = fs::read_to_string(tools.path().join("cargo.log")).unwrap();
    assert_eq!(gate.trim(), "xtask check --fast");
}

#[cfg(unix)]
#[test]
fn pre_push_blocks_the_push_when_gitleaks_finds_a_secret() {
    let tools = TempDir::new().unwrap();
    stub_tool(tools.path(), "cargo", 0);
    stub_tool(tools.path(), "gitleaks", 1);
    let output = run_pre_push(tools.path());
    assert!(!output.status.success(), "{}", text(&output));
    assert!(
        !tools.path().join("cargo.log").exists(),
        "the gate must not run once a secret was found"
    );
}

#[cfg(unix)]
#[test]
fn pre_push_warns_but_continues_when_gitleaks_is_not_installed() {
    let tools = TempDir::new().unwrap();
    stub_tool(tools.path(), "cargo", 0);
    let output = run_pre_push(tools.path());
    assert!(output.status.success(), "{}", text(&output));
    assert!(text(&output).contains("gitleaks"), "{}", text(&output));
    assert!(tools.path().join("cargo.log").exists());
}

// ---------------------------------------------------------------- F14: skipped checks are reported

#[test]
fn lock_tracking_skip_outside_git_is_listed_in_the_summary() {
    let root = temp_crate(CLEAN_SOURCE);
    run_in(root.path(), "cargo", &["generate-lockfile", "--offline"]);
    let output = xtask()
        .args(["check", "--supply-chain-only", "--root"])
        .arg(root.path())
        .output()
        .unwrap();
    let text = text(&output);
    assert!(output.status.success(), "{text}");
    assert!(text.contains("with skipped steps"), "{text}");
    assert!(text.contains("not inside a git repository"), "{text}");
}

#[test]
fn missing_git_is_reported_apart_from_not_a_repository() {
    let root = temp_crate(CLEAN_SOURCE);
    run_in(root.path(), "cargo", &["generate-lockfile", "--offline"]);
    // An empty PATH: the `git` program cannot be launched at all.
    let output = xtask()
        .args(["check", "--supply-chain-only", "--root"])
        .arg(root.path())
        .env("PATH", "")
        .output()
        .unwrap();
    let text = text(&output);
    assert!(output.status.success(), "{text}");
    assert!(text.contains("git is not installed"), "{text}");
    assert!(!text.contains("not inside a git repository"), "{text}");
    assert!(text.contains("with skipped steps"), "{text}");
}

#[cfg(unix)]
#[test]
fn full_run_summary_lists_the_lock_tracking_skip() {
    let tools = TempDir::new().unwrap();
    let cargo = recording_cargo(tools.path());
    let root = temp_crate(CLEAN_SOURCE);
    let output = xtask()
        .args(["check", "--fast", "--root"])
        .arg(root.path())
        .env("CARGO", &cargo)
        .env("XTASK_MINGW_GCC", "no-such-mingw-gcc")
        .output()
        .unwrap();
    let text = text(&output);
    assert!(output.status.success(), "{text}");
    let summary = text.split("Quality gate:").nth(1).unwrap_or_default();
    assert!(summary.contains("Cargo.lock"), "{text}");
}

// ---------------------------------------------------------------- F14: documentation walk follows git

#[test]
fn untracked_stray_markdown_does_not_fail_the_docs_step() {
    // E.g. the output of an audit tool dropped at the root and not committed.
    let root = TempDir::new().unwrap();
    run_in(root.path(), "git", &["init", "-q"]);
    write(root.path(), "docs/x.md", "# X\n");
    write(root.path(), "docs/x.fr.md", "# X\n");
    run_in(root.path(), "git", &["add", "docs"]);
    write(root.path(), "audit-output.md", "# findings\n");
    let output = xtask()
        .args(["check", "--docs-only", "--root"])
        .arg(root.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output));
}

#[test]
fn tracked_markdown_without_twin_still_fails_in_a_git_repository() {
    let root = TempDir::new().unwrap();
    run_in(root.path(), "git", &["init", "-q"]);
    write(root.path(), "docs/x.md", "# X\n");
    run_in(root.path(), "git", &["add", "docs"]);
    let output = xtask()
        .args(["check", "--docs-only", "--root"])
        .arg(root.path())
        .output()
        .unwrap();
    assert!(!output.status.success(), "{}", text(&output));
    assert!(text(&output).contains("x.fr.md"), "{}", text(&output));
}
