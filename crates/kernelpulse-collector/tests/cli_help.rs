//! `--help` and `--version` of the collector (U5): one option table drives both the help text
//! and the argument parsing, and the help follows the language of the system.

use std::process::{Command, Output};

use kernelpulse_collector::cli::{OPTIONS, Parsed, parse, usage};
use kernelpulse_core::lang::Lang;

const EVERY_FLAG: &[&str] = &[
    "--foreground",
    "--once",
    "--install-autostart",
    "--uninstall-autostart",
    "--autostart-status",
    "--refresh-autostart",
    "--uninstall",
    "--purge-data",
    "--help",
    "--version",
    "-h",
    "-V",
];

fn args(v: &[&str]) -> Vec<String> {
    v.iter().map(ToString::to_string).collect()
}

fn run(args: &[&str], locale: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kernelpulse-collector"))
        .args(args)
        .env("LC_ALL", locale)
        .env("LC_MESSAGES", locale)
        .env("LANG", locale)
        .output()
        .expect("run the collector")
}

#[test]
fn help_lists_every_flag() {
    for lang in [Lang::En, Lang::Fr] {
        let text = usage(lang);
        for flag in EVERY_FLAG {
            assert!(text.contains(flag), "{lang:?}: help misses {flag}");
        }
        for opt in OPTIONS {
            assert!(text.contains(opt.flag), "{lang:?}: {}", opt.flag);
        }
    }
    // The table covers exactly the flags that exist.
    for flag in EVERY_FLAG {
        assert!(
            OPTIONS
                .iter()
                .any(|o| o.flag == *flag || o.short == Some(*flag)),
            "{flag} is not in the option table"
        );
    }
}

#[test]
fn every_table_option_is_accepted_by_the_parser() {
    for opt in OPTIONS {
        // `--purge-data` only means something next to `--uninstall`.
        let line: &[&str] = match opt.flag {
            "--purge-data" => &["--uninstall", "--purge-data"],
            flag => &[flag],
        };
        assert!(parse(&args(line)).is_ok(), "{}", opt.flag);
        if let Some(short) = opt.short {
            assert!(parse(&args(&[short])).is_ok(), "{short}");
        }
    }
    assert!(matches!(parse(&args(&["--help"])), Ok(Parsed::Help)));
    assert!(matches!(parse(&args(&["-V"])), Ok(Parsed::Version)));
    assert!(parse(&args(&["--bogus"])).is_err());
    // An autostart action is the only thing to do: it cannot be mixed with other flags.
    assert!(parse(&args(&["--install-autostart", "--once"])).is_err());
}

#[test]
fn version_prints_package_version() {
    let out = run(&["--version"], "en_US.UTF-8");
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains(env!("CARGO_PKG_VERSION")), "{stdout}");
    assert!(stdout.contains("kernelpulse-collector"), "{stdout}");
}

#[test]
fn help_language_follows_locale() {
    let fr = run(&["--help"], "fr_FR.UTF-8");
    let en = run(&["--help"], "en_US.UTF-8");
    assert!(fr.status.success() && en.status.success());
    let fr = String::from_utf8_lossy(&fr.stdout).into_owned();
    let en = String::from_utf8_lossy(&en.stdout).into_owned();
    assert!(fr.contains("Utilisation"), "{fr}");
    assert!(!fr.contains("Usage:"), "{fr}");
    assert!(en.contains("Usage:"), "{en}");
    assert!(!en.contains("Utilisation"), "{en}");
}

#[test]
fn unknown_flag_prints_usage_and_fails() {
    let out = run(&["--bogus"], "en_US.UTF-8");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("--bogus"), "{stderr}");
    assert!(stderr.contains("--foreground"), "{stderr}");
}
