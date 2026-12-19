//! Guards the "code is written in English" rule: comments, identifiers and error / log / panic
//! messages under `crates/*/src` must contain neither French accents nor common French words.

use std::fs;
use std::path::{Path, PathBuf};

/// Non-ASCII letters tolerated in comments, identifiers and messages. Empty: any accented letter
/// (French or not) is a sign of non-English text, so the guard rejects every non-ASCII letter.
const ALLOWED_NON_ASCII_LETTERS: &str = "";

/// Closed list of common French words (whole word, case-insensitive).
const FRENCH_WORDS: &[&str] = &[
    "le",
    "la",
    "les",
    "des",
    "pour",
    "avec",
    "dans",
    "une",
    "sans",
    "est",
    "sont",
    "cette",
    "vers",
    "mais",
    "quand",
    "lorsque",
    "ainsi",
    "donc",
    "uniquement",
    "reprise",
    "vue",
    "texte",
    "alternance",
    "gras",
    "processus",
    "introuvable",
    "graphique",
    "autres",
    "onglets",
    "terminaisons",
    "rapides",
    "horodatage",
    "secondes",
    "fractionnaire",
    "masque",
];

/// Macros / calls whose string literals are error, log or panic messages.
const MESSAGE_CALLS: &[&str] = &[
    "anyhow",
    "bail",
    "ensure",
    "panic",
    "expect",
    "context",
    "with_context",
    "error",
    "warn",
    "info",
    "debug",
    "trace",
    "assert",
    "assert_eq",
    "assert_ne",
    "debug_assert",
    "unreachable",
    "todo",
    "unimplemented",
];

/// Names of the standard integer methods that read or write a byte order: their `le` / `be`
/// is "little endian", not the French article. Whole names only, longest first.
const STD_BYTE_ORDER_NAMES: &[&str] = &[
    "from_le_bytes",
    "from_be_bytes",
    "from_ne_bytes",
    "to_le_bytes",
    "to_be_bytes",
    "to_ne_bytes",
    "from_le",
    "from_be",
    "to_le",
    "to_be",
];

// Named exclusion.

/// Exclusion: test literals that intentionally contain accents (secret-masking tests, for
/// example `/home/élodie`). Permanent, no task removes it. The mask itself is English, which a
/// test of `redact.rs` checks.
fn has_intentional_accent_literals(rel: &str) -> bool {
    rel == "crates/kernelpulse-core/src/redact.rs"
}

#[derive(Debug, PartialEq)]
enum Kind {
    Comment,
    Ident,
    Message,
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let p = entry.unwrap().path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

/// Splits text into lowercase words (letters only; `_` and camelCase boundaries split words).
fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in text.chars() {
        if c.is_alphabetic() {
            if c.is_uppercase() && prev_lower && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = c.is_lowercase();
            cur.extend(c.to_lowercase());
        } else {
            prev_lower = false;
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `text` without the standard byte-order method names (see [`STD_BYTE_ORDER_NAMES`]) that stand
/// as whole identifiers.
fn without_byte_order_names(text: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    let is_ident = |ch: char| ch.is_alphanumeric() || ch == '_';
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        let start_of_ident = i == 0 || !is_ident(c[i - 1]);
        let name = STD_BYTE_ORDER_NAMES.iter().find(|name| {
            let n = name.chars().count();
            start_of_ident
                && c.len() >= i + n
                && c[i..i + n].iter().copied().eq(name.chars())
                && c.get(i + n).is_none_or(|&ch| !is_ident(ch))
        });
        match name {
            Some(name) => {
                out.push(' ');
                i += name.chars().count();
            }
            None => {
                out.push(c[i]);
                i += 1;
            }
        }
    }
    out
}

fn french_problem(text: &str) -> Option<String> {
    let foreign =
        |c: &char| !c.is_ascii() && c.is_alphabetic() && !ALLOWED_NON_ASCII_LETTERS.contains(*c);
    if let Some(c) = text.chars().find(foreign) {
        return Some(format!("accent '{c}'"));
    }
    words(&without_byte_order_names(text))
        .into_iter()
        .find(|w| FRENCH_WORDS.contains(&w.as_str()))
        .map(|w| format!("French word '{w}'"))
}

fn is_string_start(c: &[char], i: usize) -> bool {
    // Prefix (b, r, br) followed by optional hashes and a quote, not part of a longer identifier.
    if i > 0 && (c[i - 1].is_alphanumeric() || c[i - 1] == '_') {
        return false;
    }
    let mut j = i;
    while j < c.len() && matches!(c[j], 'r' | 'b') && j - i < 2 {
        j += 1;
    }
    while j < c.len() && c[j] == '#' {
        j += 1;
    }
    j < c.len() && c[j] == '"' && j > i
}

/// Minimal Rust lexer: returns (kind, text, line) for the items that must be English.
fn scan(rel: &str, src: &str) -> Vec<(Kind, String, usize)> {
    let c: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let (mut i, mut line) = (0, 1);
    // Stack of enclosing delimiters, each holding the name of the call / macro that opened it.
    let mut stack: Vec<String> = Vec::new();
    let mut last_ident = String::new();
    while i < c.len() {
        let ch = c[i];
        if ch == '\n' {
            line += 1;
            i += 1;
        } else if ch == '/' && c.get(i + 1) == Some(&'/') {
            let s = i;
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
            out.push((Kind::Comment, c[s..i].iter().collect(), line));
        } else if ch == '/' && c.get(i + 1) == Some(&'*') {
            let (s, l0) = (i, line);
            let mut depth = 0;
            while i < c.len() {
                if c[i] == '/' && c.get(i + 1) == Some(&'*') {
                    depth += 1;
                    i += 2;
                } else if c[i] == '*' && c.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    if c[i] == '\n' {
                        line += 1;
                    }
                    i += 1;
                }
            }
            out.push((Kind::Comment, c[s..i].iter().collect(), l0));
        } else if ch == '"' || (matches!(ch, 'r' | 'b') && is_string_start(&c, i)) {
            // String literal (plain, byte or raw).
            let l0 = line;
            let mut j = i;
            while c[j] != '"' && c[j] != '#' {
                j += 1;
            }
            let raw = c[i..j].contains(&'r');
            let mut hashes = 0;
            while c[j] == '#' {
                hashes += 1;
                j += 1;
            }
            j += 1; // opening quote
            let s = j;
            loop {
                if c[j] == '\n' || (!raw && c[j] == '\\' && c.get(j + 1) == Some(&'\n')) {
                    line += 1;
                }
                if !raw && c[j] == '\\' {
                    j += 2;
                    continue;
                }
                if c[j] == '"' && c[j + 1..].iter().take(hashes).all(|&h| h == '#') {
                    break;
                }
                j += 1;
            }
            let text: String = c[s..j].iter().collect();
            i = j + 1 + hashes;
            let in_message = stack.iter().any(|n| MESSAGE_CALLS.contains(&n.as_str()));
            if in_message && !has_intentional_accent_literals(rel) {
                out.push((Kind::Message, text, l0));
            }
        } else if ch == '\'' {
            // Char literal or lifetime.
            if c.get(i + 1) == Some(&'\\') {
                // Skip the quote, the backslash and the escaped char (which may be a quote), then
                // the rest of `\u{..}` / `\x..` up to the closing quote.
                i += 3;
                while i < c.len() && c[i] != '\'' {
                    i += 1;
                }
                i += 1;
            } else if c.get(i + 2) == Some(&'\'') {
                i += 3;
            } else {
                i += 1;
            }
        } else if ch.is_alphabetic() || ch == '_' {
            let s = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            let id: String = c[s..i].iter().collect();
            out.push((Kind::Ident, id.clone(), line));
            last_ident = id;
        } else {
            if matches!(ch, '(' | '[' | '{') {
                stack.push(last_ident.clone());
            } else if matches!(ch, ')' | ']' | '}') {
                stack.pop();
            }
            if !matches!(ch, '!' | ':' | ' ') {
                last_ident.clear();
            }
            i += 1;
        }
    }
    out
}

/// Workspace root (the parent of the `xtask` directory).
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in <root>/xtask")
        .to_path_buf()
}

/// Every `.rs` file under `<root>/crates/*/src`.
fn scanned_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut crate_dirs: Vec<PathBuf> = fs::read_dir(root.join("crates"))
        .expect("the crates directory exists")
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("src").is_dir())
        .collect();
    crate_dirs.sort();
    for dir in crate_dirs {
        rust_files(&dir.join("src"), &mut files);
    }
    files
}

// ---------------------------------------------------------------- guard self-tests

#[test]
fn every_french_accent_is_detected() {
    // CR66: the guard used to know only a dozen accented letters.
    for text in [
        "// pâte à tartiner",
        "// sûr de l'âge",
        "// naïve",
        "// Noël, ëtre",
        "// über",
        "// cœur",
        "// ÂÛËÏÜŒ",
        "// ÿ",
    ] {
        assert!(french_problem(text).is_some(), "not detected: {text}");
    }
    assert!(french_problem("// plain English comment, 5 % of a core …").is_none());
}

#[test]
fn std_byte_order_methods_are_not_french() {
    // `from_le_bytes` splits into the words "from", "le", "bytes", and "le" is French.
    for name in [
        "u32::from_le_bytes(b)",
        "x.to_le_bytes()",
        "u16::from_be_bytes(b)",
        "x.to_be_bytes()",
        "u64::from_ne_bytes(b)",
        "x.to_ne_bytes()",
        "u32::from_le(x)",
        "x.to_be()",
    ] {
        assert!(french_problem(name).is_none(), "{name}");
    }
    // Only those names: the same word anywhere else still counts.
    assert!(french_problem("// open le fichier").is_some());
    assert!(french_problem("le_value").is_some());
    assert!(french_problem("from_le_bytes le").is_some());
}

#[test]
fn escaped_quote_char_literal_does_not_desynchronise_the_scanner() {
    // CR67: after the char literal '\'' the scanner used to read the closing quote as the start
    // of a new literal and swallowed the following comment into a string.
    let src = r#"const Q: [char; 2] = ['\'','"'];
// pour le test
const S: &str = "x";
"#;
    let items = scan("crates/x/src/lib.rs", src);
    assert!(
        items
            .iter()
            .any(|(kind, text, _)| *kind == Kind::Comment && text.contains("pour le test")),
        "the comment after the char literals was swallowed: {items:?}"
    );
}

#[test]
fn char_literals_of_every_shape_are_skipped() {
    let src = r#"let a = 'x'; let b = '\n'; let c = '\u{e9}'; let d = '\''; let e: &'static str = "s"; // done
"#;
    let items = scan("crates/x/src/lib.rs", src);
    assert!(
        items
            .iter()
            .any(|(kind, text, _)| *kind == Kind::Comment && text.contains("done")),
        "{items:?}"
    );
}

/// Guard: a moved or renamed directory would leave the scan empty and the test green.
#[test]
fn scan_finds_files() {
    let files = scanned_files(&workspace_root());
    assert!(!files.is_empty(), "the scan found no .rs file");
    for expected in [
        "kernelpulse-core/src/lib.rs",
        "kernelpulse-ai/src/lib.rs",
        "kernelpulse/src/lib.rs",
        "kernelpulse-collector/src/lib.rs",
    ] {
        assert!(
            files.iter().any(|f| f.ends_with(expected)),
            "{expected} is not scanned"
        );
    }
}

#[test]
fn no_french_in_code() {
    let root = workspace_root();
    let files = scanned_files(&root);
    assert!(!files.is_empty(), "no source files found");
    let mut problems = Vec::new();
    for f in files {
        let rel = f
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let src = fs::read_to_string(&f).unwrap();
        for (kind, text, line) in scan(&rel, &src) {
            if let Some(why) = french_problem(&text) {
                problems.push(format!("{rel}:{line} [{kind:?}] {why}: {}", text.trim()));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "French found in code:\n{}",
        problems.join("\n")
    );
}
