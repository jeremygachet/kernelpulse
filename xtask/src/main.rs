//! `cargo xtask <command>`: local build tooling (there is no CI).
//!
//! Owned by T01: this dispatch is complete. Each command lives in its own module and is
//! filled by its task (T02 `check` and `hooks`, T03 `bench`, T32 `release`), none of which
//! edits this file.

#![forbid(unsafe_code)]

mod bench;
mod check;
mod hooks;
mod release;

use std::process::ExitCode;

const USAGE: &str = "\
Usage: cargo xtask <command> [options]

Commands:
  check              Quality gate: docs, fmt, clippy, Windows check, tests, deny, audit, coverage
  bench              Resource benchmark of the collector and the interface
  install-hooks      Install the git pre-push hook
  release-checksums  Write the SHA-256 checksums of the release binaries
  help               Show this message";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (command, rest) = match args.split_first() {
        Some((command, rest)) => (command.as_str(), rest),
        None => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
    };
    let result = match command {
        "check" => check::run(rest),
        "bench" => bench::run(rest),
        "install-hooks" => hooks::run(rest),
        "release-checksums" => release::run(rest),
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        other => {
            eprintln!("unknown command `{other}`\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}
