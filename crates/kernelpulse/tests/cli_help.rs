//! `--help` and `--version` of the interface (U5): one option table drives both the help text
//! and the argument parsing, and the help follows the language of the system. The binary exits
//! before any window is created.

use std::process::{Command, Output};

use kernelpulse::cli::{OPTIONS, Parsed, delete_api_keys, parse, usage};
use kernelpulse_ai::keys::{MemoryStore, SecretStore};
use kernelpulse_ai::provider::ProviderKind;
use kernelpulse_core::lang::Lang;

const EVERY_FLAG: &[&str] = &["--delete-api-keys", "--help", "--version", "-h", "-V"];

fn args(v: &[&str]) -> Vec<String> {
    v.iter().map(ToString::to_string).collect()
}

fn run(args: &[&str], locale: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kernelpulse"))
        .args(args)
        .env("LC_ALL", locale)
        .env("LC_MESSAGES", locale)
        .env("LANG", locale)
        .output()
        .expect("run the interface")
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
        assert!(parse(&args(&[opt.flag])).is_ok(), "{}", opt.flag);
        if let Some(short) = opt.short {
            assert!(parse(&args(&[short])).is_ok(), "{short}");
        }
    }
    assert!(matches!(parse(&args(&[])), Ok(Parsed::Run)));
    assert!(matches!(parse(&args(&["-h"])), Ok(Parsed::Help)));
    assert!(matches!(parse(&args(&["--version"])), Ok(Parsed::Version)));
    assert!(parse(&args(&["--bogus"])).is_err());
}

/// `--delete-api-keys` empties the store for every provider (here an in-memory one: the binary is
/// never run with this option, it would reach the keyring of the machine).
#[test]
fn delete_api_keys_removes_the_key_of_every_provider() {
    let only = parse(&args(&["--delete-api-keys"]));
    assert!(matches!(only, Ok(Parsed::DeleteApiKeys)));
    for harmless in ["--help", "--version"] {
        for line in [
            [harmless, "--delete-api-keys"],
            ["--delete-api-keys", harmless],
        ] {
            assert!(!matches!(parse(&args(&line)), Ok(Parsed::DeleteApiKeys)));
        }
    }
    let store = MemoryStore::default();
    for &kind in ProviderKind::ALL {
        store.set(kind, "sk-test").unwrap();
    }
    delete_api_keys(&store).unwrap();
    for &kind in ProviderKind::ALL {
        assert_eq!(store.get(kind).unwrap(), None);
    }
}

#[test]
fn version_prints_package_version() {
    let out = run(&["--version"], "en_US.UTF-8");
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains(env!("CARGO_PKG_VERSION")), "{stdout}");
    assert!(stdout.starts_with("kernelpulse "), "{stdout}");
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
    assert!(stderr.contains("--help"), "{stderr}");
}
