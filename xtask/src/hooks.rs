//! `cargo xtask install-hooks [--root <dir>] [--force]`: installs `scripts/pre-push` as the git
//! pre-push hook. An existing hook that is not a previous copy of ours is never replaced silently:
//! the command refuses, unless `--force` is given, in which case it is saved as `pre-push.bak`.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, Result, bail};

/// Text present in `scripts/pre-push`; marks a hook installed by this command.
const OWN_HOOK_MARKER: &str = "KernelPulse pre-push hook";

/// Entry point of `cargo xtask install-hooks`.
pub fn run(args: &[String]) -> Result<()> {
    let mut root = None;
    let mut force = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--root" => {
                root = Some(PathBuf::from(
                    iter.next().context("`--root` needs a directory")?,
                ));
            }
            "--force" => force = true,
            other => {
                bail!("unknown option `{other}` (usage: install-hooks [--root <dir>] [--force])")
            }
        }
    }
    let root = match root {
        Some(root) => root,
        None => env::current_dir().context("cannot read the current directory")?,
    };

    let source = root.join("scripts").join("pre-push");
    let script = fs::read(&source).with_context(|| format!("cannot read {}", source.display()))?;

    // `git rev-parse --git-path hooks` also resolves linked worktrees and `core.hooksPath`.
    let output = Command::new("git")
        .args(["rev-parse", "--git-path", "hooks"])
        .current_dir(&root)
        .output()
        .context("cannot run git")?;
    if !output.status.success() {
        bail!("{} is not inside a git repository", root.display());
    }
    let hooks = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let hooks_dir = root.join(hooks);
    fs::create_dir_all(&hooks_dir)?;
    let target = hooks_dir.join("pre-push");
    if let Ok(existing) = fs::read(&target)
        && existing != script
        && !String::from_utf8_lossy(&existing).contains(OWN_HOOK_MARKER)
    {
        if !force {
            bail!(
                "{} already exists and is not a KernelPulse hook: not overwriting it \
                 (pass `--force` to replace it; the old hook is kept as pre-push.bak)",
                target.display()
            );
        }
        let backup = hooks_dir.join("pre-push.bak");
        fs::write(&backup, &existing)
            .with_context(|| format!("cannot write {}", backup.display()))?;
        println!("Saved the previous hook as {}", backup.display());
    }
    fs::write(&target, script).with_context(|| format!("cannot write {}", target.display()))?;
    make_executable(&target)?;
    println!("Installed {}", target.display());
    Ok(())
}

#[cfg(unix)]
fn make_executable(path: &std::path::Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

#[cfg(not(unix))]
fn make_executable(_path: &std::path::Path) -> Result<()> {
    Ok(())
}
