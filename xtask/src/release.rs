//! `cargo xtask release-checksums <dir>`: writes `<dir>/SHA256SUMS` in the `sha256sum` format.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

const CHECKSUMS_FILE: &str = "SHA256SUMS";

/// Entry point of `cargo xtask release-checksums`.
pub fn run(args: &[String]) -> Result<()> {
    let [dir] = args else {
        bail!("usage: release-checksums <dir>");
    };
    let dir = Path::new(dir);
    let content = checksums_for(dir)?;
    let target = dir.join(CHECKSUMS_FILE);
    fs::write(&target, &content).with_context(|| format!("cannot write {}", target.display()))?;
    println!(
        "wrote {} ({} files)",
        target.display(),
        content.lines().count()
    );
    Ok(())
}

/// `<hex>  <name>` lines, sorted by name, for every file of `dir` except `SHA256SUMS`.
fn checksums_for(dir: &Path) -> Result<String> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let name = entry
            .file_name()
            .into_string()
            .map_err(|name| anyhow::anyhow!("file name is not valid UTF-8: {name:?}"))?;
        if name != CHECKSUMS_FILE {
            names.push(name);
        }
    }
    if names.is_empty() {
        bail!("no file to checksum in {}", dir.display());
    }
    names.sort();
    let mut out = String::new();
    for name in names {
        let bytes = fs::read(dir.join(&name)).with_context(|| format!("cannot read {name}"))?;
        for byte in Sha256::digest(&bytes) {
            write!(out, "{byte:02x}")?;
        }
        writeln!(out, "  {name}")?;
    }
    Ok(out)
}
