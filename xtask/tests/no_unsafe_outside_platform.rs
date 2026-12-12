//! Guards the "unsafe only under `kernelpulse-core/src/platform/`" rule across the whole
//! workspace. The `deny(unsafe_code)` / `forbid(unsafe_code)` attributes cover the library and
//! binary targets of each crate, but not integration tests, benches or build scripts, which are
//! separate crates: this scan covers every Rust file of `crates/` and `xtask/`.

use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;

/// The only directory allowed to contain `unsafe` code.
const ALLOWED_DIR: &str = "crates/kernelpulse-core/src/platform";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the workspace root")
        .to_path_buf()
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name == "target") {
                continue;
            }
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// Lines of `source` that use the `unsafe` keyword as code (block, fn, impl, trait, extern).
/// Line comments are ignored; words such as `unsafe_code` or "unsafe location" do not match.
fn unsafe_lines(source: &str) -> Vec<usize> {
    let keyword = Regex::new(r"\bunsafe\s*(\{|fn\b|impl\b|trait\b|extern\b)").expect("regex");
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| {
            let code = line.split("//").next().unwrap_or("");
            keyword.is_match(code)
        })
        .map(|(index, _)| index + 1)
        .collect()
}

#[test]
fn detector_finds_unsafe_code_but_not_the_word() {
    let block = concat!("let x = ", "unsafe", " { f() };");
    let function = concat!("pub ", "unsafe", " fn f() {}");
    assert_eq!(unsafe_lines(block), vec![1]);
    assert_eq!(unsafe_lines(function), vec![1]);
    assert!(unsafe_lines("#![deny(unsafe_code)]").is_empty());
    assert!(unsafe_lines("// an unsafe { block } in a comment").is_empty());
    assert!(unsafe_lines("write!(f, \"unsafe location\")").is_empty());
}

#[test]
fn no_unsafe_outside_platform() {
    let root = workspace_root();
    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files);
    rust_files(&root.join("xtask"), &mut files);
    assert!(!files.is_empty(), "no Rust file found: wrong root?");
    let allowed = root.join(ALLOWED_DIR);
    let mut offenders = Vec::new();
    for file in files {
        if file.starts_with(&allowed) {
            continue;
        }
        let source = fs::read_to_string(&file).expect("read source");
        for line in unsafe_lines(&source) {
            let relative = file.strip_prefix(&root).unwrap_or(&file);
            offenders.push(format!("{}:{line}", relative.display()));
        }
    }
    assert!(
        offenders.is_empty(),
        "unsafe code outside {ALLOWED_DIR}: {offenders:?}"
    );
}
