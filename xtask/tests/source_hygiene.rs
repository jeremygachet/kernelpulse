//! Source hygiene guards for the whole workspace: every `unsafe` item documents its contract and
//! no file carries internal task bookkeeping in its header.

use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;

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

fn workspace_sources() -> Vec<(String, String)> {
    let root = workspace_root();
    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files);
    rust_files(&root.join("xtask"), &mut files);
    assert!(!files.is_empty(), "no Rust file found: wrong root?");
    files
        .into_iter()
        .map(|file| {
            let source = fs::read_to_string(&file).expect("read source");
            let relative = file.strip_prefix(&root).unwrap_or(&file);
            (relative.display().to_string(), source)
        })
        .collect()
}

/// Lines (1-based) that declare an `unsafe fn` (with or without an `extern "abi"`) or an
/// `unsafe impl`, as `(line, is_fn)`. Line comments are ignored.
fn unsafe_items(source: &str) -> Vec<(usize, bool)> {
    let function = Regex::new(r#"\bunsafe\s+(extern\s+"[^"]*"\s+)?fn\b"#).expect("regex");
    let implementation = Regex::new(r"\bunsafe\s+impl\b").expect("regex");
    source
        .lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let code = line.split("//").next().unwrap_or("");
            if function.is_match(code) {
                Some((index + 1, true))
            } else if implementation.is_match(code) {
                Some((index + 1, false))
            } else {
                None
            }
        })
        .collect()
}

/// Whether the item at `line` (1-based) is preceded by the documentation of its contract: a
/// `# Safety` section in its doc comment for a function, a `SAFETY:` comment for an impl.
fn has_contract(source: &str, line: usize, is_fn: bool) -> bool {
    let lines: Vec<&str> = source.lines().collect();
    let mut index = line - 1;
    while index > 0 {
        index -= 1;
        let text = lines[index].trim();
        let attached =
            text.starts_with("//") || text.starts_with("#[") || text.contains("unsafe impl");
        if !attached {
            return false;
        }
        let found = if is_fn {
            text.starts_with("///") && text.contains("# Safety")
        } else {
            text.starts_with("//") && text.contains("SAFETY:")
        };
        if found {
            return true;
        }
    }
    false
}

#[test]
fn detector_reads_safety_sections() {
    let kw = "unsafe";
    let documented = format!(
        "/// Does a thing.\n///\n/// # Safety\n///\n/// Caller checks.\n{kw} fn f() {{}}\n"
    );
    let bare = format!("/// Does a thing.\n{kw} fn f() {{}}\n");
    let callback = format!("#[allow(dead_code)]\n{kw} extern \"system\" fn on_event() {{}}\n");
    let marked =
        format!("// SAFETY: fine.\n{kw} impl Send for A {{}}\n{kw} impl Sync for A {{}}\n");
    let unmarked = format!("{kw} impl Send for A {{}}\n");
    assert_eq!(unsafe_items(&documented), vec![(6, true)]);
    assert!(has_contract(&documented, 6, true));
    assert!(!has_contract(&bare, 2, true));
    assert_eq!(unsafe_items(&callback), vec![(2, true)]);
    assert!(!has_contract(&callback, 2, true));
    assert!(has_contract(&marked, 2, false));
    assert!(has_contract(&marked, 3, false));
    assert!(!has_contract(&unmarked, 1, false));
    assert!(unsafe_items("#![deny(unsafe_code)] // an unsafe fn in a comment").is_empty());
}

#[test]
fn unsafe_items_document_their_contract() {
    let mut missing = Vec::new();
    for (path, source) in workspace_sources() {
        for (line, is_fn) in unsafe_items(&source) {
            if !has_contract(&source, line, is_fn) {
                missing.push(format!("{path}:{line}"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "items missing their contract (a `# Safety` doc section on functions, a `SAFETY:` \
         comment on impls): {missing:?}"
    );
}

#[test]
fn no_task_ownership_headers() {
    let marker = Regex::new(r"Owned by T\d+").expect("regex");
    let mut offenders = Vec::new();
    for (path, source) in workspace_sources() {
        if source.lines().any(|line| marker.is_match(line)) {
            offenders.push(path);
        }
    }
    assert!(
        offenders.is_empty(),
        "files carry internal task bookkeeping ('Owned by Txx'): {offenders:?}"
    );
}
