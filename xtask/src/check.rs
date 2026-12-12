//! `cargo xtask check [--fast] [--offline] [--docs-only] [--supply-chain-only] [--root <dir>]`: the local quality gate (there is no CI).
//!
//! Steps run in order and stop at the first failure:
//! 1. bilingual documentation, 2. `cargo fmt --check`, 3. clippy, 4. Windows cross-check,
//! 5. tests, 6. `cargo deny`, 7. `cargo audit`, 8. coverage (skipped by `--fast`),
//! 9. dependency journal.
//!
//! `Cargo.lock` (tracked, unmodified, consistent with the manifests) is verified right after step 1,
//! before any cargo step: later steps would silently rewrite a stale lock file.
//! `--docs-only` runs step 1 alone, whether or not the root holds a `Cargo.toml`.

use std::collections::BTreeSet;
use std::env;
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use walkdir::WalkDir;

const WINDOWS_TARGET: &str = "x86_64-pc-windows-gnu";
const DEFAULT_MINGW_GCC: &str = "x86_64-w64-mingw32-gcc";
/// Overrides the mingw-w64 linker name probed by step 4 (used by tests to simulate its absence).
const MINGW_GCC_ENV: &str = "XTASK_MINGW_GCC";
const COVERAGE_MIN_LINES: &str = "80";
const TOTAL_STEPS: usize = 9;
const JOURNAL_PATH: &[&str] = &["docs", "security", "DEPENDENCIES.md"];

/// Directories never scanned by the bilingual documentation rule, relative to the root.
const DOCS_EXCLUDED_PREFIXES: &[&[&str]] = &[&["docs", "superpowers"]];
/// Directory names never scanned, at any depth (build output, VCS and tooling folders).
const DOCS_EXCLUDED_NAMES: &[&str] = &["target", ".git", ".claude", ".superpowers"];

#[derive(Debug, Default, PartialEq, Eq)]
struct Options {
    fast: bool,
    offline: bool,
    docs_only: bool,
    supply_chain_only: bool,
    root: Option<PathBuf>,
}

fn parse_args(args: &[String]) -> Result<Options> {
    let mut options = Options::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--fast" => options.fast = true,
            "--offline" => options.offline = true,
            "--docs-only" => options.docs_only = true,
            "--supply-chain-only" => options.supply_chain_only = true,
            "--root" => {
                let value = iter.next().context("`--root` needs a directory")?;
                options.root = Some(PathBuf::from(value));
            }
            other => {
                bail!(
                    "unknown option `{other}` (usage: check [--fast] [--offline] [--docs-only] [--supply-chain-only] [--root <dir>])"
                )
            }
        }
    }
    Ok(options)
}

/// Nearest ancestor of `start` (itself included) whose `Cargo.toml` declares a `[workspace]`.
fn find_workspace_root(start: &Path) -> Option<PathBuf> {
    start.ancestors().find_map(|dir| {
        let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).ok()?;
        manifest
            .lines()
            .any(|line| line.trim() == "[workspace]")
            .then(|| dir.to_path_buf())
    })
}

/// Entry point of `cargo xtask check`.
pub fn run(args: &[String]) -> Result<()> {
    let options = parse_args(args)?;
    let root = match &options.root {
        Some(root) => root.clone(),
        None => {
            let cwd = env::current_dir().context("cannot read the current directory")?;
            find_workspace_root(&cwd).with_context(|| {
                format!(
                    "no Cargo workspace found from {} upwards (run inside the repository or pass `--root <dir>`)",
                    cwd.display()
                )
            })?
        }
    };
    let has_workspace = root.join("Cargo.toml").is_file();
    if !has_workspace && !options.docs_only {
        bail!(
            "no Cargo.toml in {}: refusing to report a green gate without running the cargo steps \
             (pass `--docs-only` to check only the documentation)",
            root.display()
        );
    }

    if options.supply_chain_only {
        if !has_workspace {
            bail!("no Cargo.toml in {}", root.display());
        }
        step(9, "dependency journal and Cargo.lock");
        check_dependency_journal(&root)?;
        check_lockfile(&root, &options)?;
        done();
        return Ok(());
    }

    let cargo_steps = has_workspace && !options.docs_only;
    if cargo_steps {
        preflight(&options)?;
    }

    let mut skipped = Vec::new();

    step(1, "bilingual documentation");
    check_bilingual_docs(&root)?;
    done();

    if !cargo_steps {
        for number in 2..=TOTAL_STEPS {
            let reason = "cargo steps not run (--docs-only)";
            println!("[{number}/{TOTAL_STEPS}] SKIPPED: {reason}");
            skipped.push(format!("step {number}: {reason}"));
        }
        return summary(&skipped);
    }

    // Before any other cargo call: clippy, check, test, llvm-cov and deny rewrite a stale lock file.
    check_lockfile(&root, &options)?;

    step(2, "cargo fmt --check");
    cargo(&root, &["fmt", "--all", "--check"], "cargo fmt --check")?;
    done();

    step(3, "cargo clippy");
    cargo(
        &root,
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
        "cargo clippy --workspace --all-targets -D warnings",
    )?;
    done();

    match windows_target_unavailable() {
        None => {
            step(4, "cargo check (Windows target)");
            cargo(
                &root,
                &["check", "--workspace", "--target", WINDOWS_TARGET],
                "cargo check --workspace --target x86_64-pc-windows-gnu",
            )?;
            done();
        }
        Some(reason) => {
            println!(
                "[4/{TOTAL_STEPS}] SKIPPED: Windows target or mingw-w64 missing ({reason}), see BUILD.md"
            );
            skipped.push(
                "step 4: Windows cross-check (target or mingw-w64 missing, see BUILD.md)".into(),
            );
        }
    }

    step(5, "cargo test");
    cargo(&root, &["test", "--workspace"], "cargo test --workspace")?;
    done();

    step(6, "cargo deny");
    if options.offline {
        cargo(
            &root,
            &["deny", "check", "licenses", "bans", "sources"],
            "cargo deny check licenses bans sources",
        )?;
        println!("      SKIPPED (offline): cargo deny advisories (needs the RustSec database)");
        skipped.push("step 6: cargo deny advisories (offline)".into());
    } else {
        cargo(&root, &["deny", "check"], "cargo deny check")?;
    }
    done();

    if options.offline {
        println!(
            "[7/{TOTAL_STEPS}] SKIPPED (offline): cargo audit (needs the RustSec advisories database)"
        );
        skipped.push("step 7: cargo audit (offline)".into());
    } else {
        step(7, "cargo audit");
        // `--deny yanked`: a yanked release in Cargo.lock is only a warning by default (exit 0).
        let mut audit_args = vec!["audit".to_string(), "--deny".into(), "yanked".into()];
        for id in ignored_advisories(&root)? {
            audit_args.push("--ignore".into());
            audit_args.push(id);
        }
        let refs: Vec<&str> = audit_args.iter().map(String::as_str).collect();
        cargo(&root, &refs, "cargo audit")?;
        done();
    }

    if options.fast {
        println!("[8/{TOTAL_STEPS}] SKIPPED (--fast): coverage");
        skipped.push("step 8: coverage (--fast)".into());
    } else {
        step(8, "cargo llvm-cov (lines >= 80 %)");
        cargo(
            &root,
            &[
                "llvm-cov",
                "-p",
                "kernelpulse-core",
                "-p",
                "kernelpulse-ai",
                "--fail-under-lines",
                COVERAGE_MIN_LINES,
            ],
            "cargo llvm-cov (core and ai, 80 % lines)",
        )?;
        done();
    }

    step(9, "dependency journal");
    check_dependency_journal(&root)?;
    done();

    summary(&skipped)
}

fn step(number: usize, name: &str) {
    println!("[{number}/{TOTAL_STEPS}] {name}");
}

fn done() {
    println!("      ok");
}

fn summary(skipped: &[String]) -> Result<()> {
    if skipped.is_empty() {
        println!("\nQuality gate: all steps passed.");
    } else {
        println!("\nQuality gate: passed, with skipped steps:");
        for line in skipped {
            println!("  - {line}");
        }
    }
    Ok(())
}

/// Runs `cargo <args>` in `root` with inherited output; a non-zero exit stops the gate.
fn cargo(root: &Path, args: &[&str], label: &str) -> Result<()> {
    let cargo_bin = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo_bin)
        .args(args)
        .current_dir(root)
        .status()
        .with_context(|| format!("cannot start `{label}`"))?;
    if !status.success() {
        bail!("`{label}` failed ({status})");
    }
    Ok(())
}

// ---------------------------------------------------------------- tools

/// Cargo subcommands the gate needs, with the command that installs each of them.
const TOOLS: &[(&str, &str)] = &[
    ("cargo-deny", "cargo install cargo-deny --locked"),
    ("cargo-audit", "cargo install cargo-audit --locked"),
    (
        "cargo-llvm-cov",
        "cargo install cargo-llvm-cov --locked && rustup component add llvm-tools-preview",
    ),
];

fn find_in_path(name: &str, path: Option<OsString>) -> bool {
    let Some(path) = path else { return false };
    let suffixes: &[&str] = if cfg!(windows) { &["", ".exe"] } else { &[""] };
    env::split_paths(&path).any(|dir| {
        suffixes
            .iter()
            .any(|suffix| dir.join(format!("{name}{suffix}")).is_file())
    })
}

/// Fails with the full list of missing tools before any step runs.
fn preflight(options: &Options) -> Result<()> {
    let path = env::var_os("PATH");
    let mut missing = Vec::new();
    if !find_in_path("cargo", path.clone()) {
        missing.push("cargo: install Rust with rustup (https://rustup.rs)".to_string());
    }
    for (tool, install) in TOOLS {
        let needed = match *tool {
            "cargo-audit" => !options.offline,
            "cargo-llvm-cov" => !options.fast,
            _ => true,
        };
        if needed && !find_in_path(tool, path.clone()) {
            missing.push(format!("{tool}: install {tool} with `{install}`"));
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    bail!(
        "missing tools, nothing was run:\n  - {}\n(see docs/QUALITY-STRATEGY.md)",
        missing.join("\n  - ")
    )
}

/// `Some(reason)` when step 4 cannot run: target not installed or mingw-w64 linker not on `PATH`.
fn windows_target_unavailable() -> Option<String> {
    let gcc = env::var(MINGW_GCC_ENV).unwrap_or_else(|_| DEFAULT_MINGW_GCC.to_string());
    if !find_in_path(&gcc, env::var_os("PATH")) {
        return Some(format!("`{gcc}` not found"));
    }
    let installed = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned());
    match installed {
        Some(list) if list.lines().any(|line| line.trim() == WINDOWS_TARGET) => None,
        _ => Some(format!("target {WINDOWS_TARGET} not installed")),
    }
}

// ---------------------------------------------------------------- advisories

/// Advisory ids listed in the `ignore` array of `deny.toml`, the single source of truth that is
/// also handed to `cargo audit`.
fn ignored_advisories(root: &Path) -> Result<Vec<String>> {
    let path = root.join("deny.toml");
    let content = std::fs::read_to_string(&path)
        .with_context(|| format!("cannot read {}", path.display()))?;
    let pattern = regex::Regex::new(r#"(?m)^[^#\n]*\bid\s*=\s*"(RUSTSEC-\d+-\d+)""#)?;
    Ok(pattern
        .captures_iter(&content)
        .map(|capture| capture[1].to_string())
        .collect())
}

// ---------------------------------------------------------------- supply chain

/// Names declared in the `[workspace.dependencies]` table of a manifest.
fn declared_dependencies(manifest: &str) -> Vec<String> {
    let mut in_table = false;
    let mut names = Vec::new();
    for line in manifest.lines() {
        if line.starts_with('[') {
            in_table = line.trim() == "[workspace.dependencies]";
        } else if in_table {
            let key = line.split('=').next().unwrap_or_default();
            if line.contains('=') && !line.starts_with([' ', '\t', '#']) && !key.trim().is_empty() {
                names.push(key.trim().trim_matches('"').to_string());
            }
        }
    }
    names
}

/// Crate names in the first column of the markdown table of the journal.
fn reviewed_dependencies(journal: &str) -> BTreeSet<String> {
    journal
        .lines()
        .filter(|line| line.starts_with('|'))
        .filter_map(|line| line.split('|').nth(1))
        .map(|cell| cell.trim().trim_matches('`').to_string())
        .collect()
}

/// Step 9: every workspace dependency is in the review journal.
fn check_dependency_journal(root: &Path) -> Result<()> {
    let manifest = std::fs::read_to_string(root.join("Cargo.toml"))
        .with_context(|| format!("cannot read {}/Cargo.toml", root.display()))?;
    let declared = declared_dependencies(&manifest);
    if !declared.is_empty() {
        let journal_path = JOURNAL_PATH
            .iter()
            .fold(root.to_path_buf(), |p, c| p.join(c));
        let journal = std::fs::read_to_string(&journal_path).with_context(|| {
            format!(
                "cannot read the dependency journal {}",
                journal_path.display()
            )
        })?;
        let reviewed = reviewed_dependencies(&journal);
        let missing: Vec<&String> = declared.iter().filter(|n| !reviewed.contains(*n)).collect();
        if !missing.is_empty() {
            let list: Vec<String> = missing.iter().map(|n| format!("`{n}`")).collect();
            bail!(
                "dependencies missing from docs/security/DEPENDENCIES.md: {}",
                list.join(", ")
            );
        }
    }
    Ok(())
}

/// `Cargo.lock` is tracked by git, not modified in the working tree and consistent with the
/// manifests (`cargo metadata --locked`). Must run before any step that lets cargo rewrite it.
fn check_lockfile(root: &Path, options: &Options) -> Result<()> {
    let in_git = Command::new("git")
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(root)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !in_git {
        println!("      SKIPPED: not inside a git repository, Cargo.lock tracking not checked");
        return Ok(());
    }
    let tracked = Command::new("git")
        .args(["ls-files", "--error-unmatch", "Cargo.lock"])
        .current_dir(root)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !tracked {
        bail!(
            "Cargo.lock is not tracked by git (`git add Cargo.lock`): builds must be reproducible"
        );
    }
    let modified = Command::new("git")
        .args(["diff", "--quiet", "--", "Cargo.lock"])
        .current_dir(root)
        .status()
        .map(|status| !status.success())
        .unwrap_or(false);
    if modified {
        bail!(
            "Cargo.lock has uncommitted changes in the working tree (`git add Cargo.lock` and commit it \
             with the manifest change): builds must be reproducible"
        );
    }
    let mut args = vec!["metadata", "--locked", "--format-version", "1"];
    if options.offline {
        args.push("--offline");
    }
    let cargo_bin = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo_bin)
        .args(&args)
        .current_dir(root)
        .output()
        .context("cannot start `cargo metadata --locked`")?;
    if !output.status.success() {
        bail!(
            "`cargo metadata --locked` failed (Cargo.lock out of date?):\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    println!("      Cargo.lock is tracked, unmodified and consistent with the manifests");
    Ok(())
}

// ---------------------------------------------------------------- documentation

fn is_excluded(relative: &Path) -> bool {
    let parts: Vec<String> = relative
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    if parts
        .iter()
        .any(|part| DOCS_EXCLUDED_NAMES.contains(&part.as_str()))
    {
        return true;
    }
    DOCS_EXCLUDED_PREFIXES
        .iter()
        .any(|prefix| parts.len() >= prefix.len() && parts.iter().zip(*prefix).all(|(a, b)| a == b))
}

/// Every `name.md` needs a `name.fr.md` in the same folder, and the other way round.
fn check_bilingual_docs(root: &Path) -> Result<()> {
    let mut english = BTreeSet::new();
    let mut french = BTreeSet::new();
    let walker = WalkDir::new(root).into_iter().filter_entry(|entry| {
        let relative = entry.path().strip_prefix(root).unwrap_or(entry.path());
        !is_excluded(relative)
    });
    for entry in walker {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let relative = entry.path().strip_prefix(root).unwrap_or(entry.path());
        let Some(name) = relative.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if let Some(base) = name.strip_suffix(".fr.md") {
            french.insert(relative.with_file_name(format!("{base}.md")));
        } else if name.ends_with(".md") {
            english.insert(relative.to_path_buf());
        }
    }
    let mut problems = Vec::new();
    for missing in english.difference(&french) {
        let fr = missing.with_extension("fr.md");
        problems.push(format!(
            "{} has no French twin {}",
            missing.display(),
            fr.display()
        ));
    }
    for missing in french.difference(&english) {
        problems.push(format!(
            "{} has no English twin {}",
            missing.with_extension("fr.md").display(),
            missing.display()
        ));
    }
    if problems.is_empty() {
        return Ok(());
    }
    bail!(
        "bilingual documentation rule broken:\n  - {}",
        problems.join("\n  - ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flags() {
        let args: Vec<String> = ["--fast", "--offline", "--root", "x"]
            .iter()
            .map(ToString::to_string)
            .collect();
        let options = parse_args(&args).unwrap();
        assert!(options.fast && options.offline);
        assert_eq!(options.root, Some(PathBuf::from("x")));
        assert!(parse_args(&["--bogus".to_string()]).is_err());
    }

    #[test]
    fn excludes_plans_and_build_output() {
        assert!(is_excluded(Path::new("docs/superpowers/plans/p.md")));
        assert!(is_excluded(Path::new("target/doc/x.md")));
        assert!(!is_excluded(Path::new("docs/x.md")));
    }
}
