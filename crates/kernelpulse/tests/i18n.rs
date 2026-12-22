//! Bilingual interface: catalogs, language resolution, formatting and live switching.

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use egui_kittest::kittest::Queryable;
use kernelpulse::i18n::{self, en, fr, resolve_lang, set_lang};
use kernelpulse::tr;
use kernelpulse::ui::{App, Tab};
use kernelpulse_core::actions::Action;
use kernelpulse_core::analyzer::{AnomalyKind, Severity};
use kernelpulse_core::config::ThemePref;
use kernelpulse_core::lang::Lang;
use kernelpulse_core::model::{ProcState, fmt_bytes, fmt_number, fmt_rate};

type Domains = &'static [(&'static str, &'static [(&'static str, &'static str)])];

fn keys(domains: Domains) -> BTreeSet<&'static str> {
    domains
        .iter()
        .flat_map(|(_, entries)| entries.iter().map(|(k, _)| *k))
        .collect()
}

#[test]
fn catalogs_have_same_keys() {
    let en_keys = keys(en::DOMAINS);
    let fr_keys = keys(fr::DOMAINS);
    let only_en: Vec<_> = en_keys.difference(&fr_keys).collect();
    let only_fr: Vec<_> = fr_keys.difference(&en_keys).collect();
    assert!(only_en.is_empty(), "keys missing in French: {only_en:?}");
    assert!(only_fr.is_empty(), "keys missing in English: {only_fr:?}");
    assert!(!en_keys.is_empty(), "the catalogs are empty");
}

#[test]
fn catalogs_are_sorted_and_prefixed_by_domain() {
    for domains in [en::DOMAINS, fr::DOMAINS] {
        for (domain, entries) in domains {
            for pair in entries.windows(2) {
                assert!(
                    pair[0].0 < pair[1].0,
                    "domain {domain}: keys not strictly sorted around {:?} / {:?}",
                    pair[0].0,
                    pair[1].0
                );
            }
            for (key, _) in *entries {
                assert!(
                    key.strip_prefix(domain)
                        .is_some_and(|rest| rest.starts_with('.')),
                    "key {key:?} does not start with its domain {domain:?}"
                );
            }
        }
    }
}

#[test]
fn no_empty_translation() {
    for (lang, domains) in [("en", en::DOMAINS), ("fr", fr::DOMAINS)] {
        for (_, entries) in domains {
            for (key, text) in *entries {
                assert!(!text.trim().is_empty(), "empty {lang} translation of {key}");
            }
        }
    }
}

#[test]
fn interpolation_replaces_placeholders() {
    set_lang(Lang::En);
    assert_eq!(tr!("process.count", n = 3), "3 processes");
    set_lang(Lang::Fr);
    assert_eq!(tr!("process.count", n = 3), "3 processus");
    assert_eq!(
        i18n::format_template(
            "{a} and {b}, {a} again, {missing}",
            &[("a", "x".into()), ("b", "y".into())]
        ),
        "x and y, x again, {missing}"
    );
}

#[test]
fn unknown_key_falls_back_to_the_key() {
    set_lang(Lang::Fr);
    assert_eq!(tr!("nope.unknown_key"), "nope.unknown_key");
    assert_eq!(i18n::lookup(Lang::En, "nope.unknown_key"), None);
}

#[test]
fn default_follows_system_locale() {
    assert_eq!(resolve_lang(None, &|| Some("fr_FR".to_string())), Lang::Fr);
    assert_eq!(resolve_lang(None, &|| Some("fr-CA".to_string())), Lang::Fr);
    assert_eq!(resolve_lang(None, &|| Some("de_DE".to_string())), Lang::En);
    assert_eq!(resolve_lang(None, &|| None), Lang::En);
}

#[test]
fn settings_language_overrides_system() {
    let fr_system = || Some("fr_FR".to_string());
    let de_system = || Some("de_DE".to_string());
    assert_eq!(resolve_lang(Some(Lang::En), &fr_system), Lang::En);
    assert_eq!(resolve_lang(Some(Lang::Fr), &de_system), Lang::Fr);
}

#[test]
fn app_follows_injected_locale_unless_settings_say_otherwise() {
    let mut settings = common::test_settings(None);
    settings.language = None;
    let app = App::new_for_test_with_locale(
        settings,
        common::fixture_snapshot(),
        common::temp_db_path(),
        &|| Some("fr_FR".to_string()),
    );
    let mut harness = common::harness(app);
    harness.run();
    harness.get_by_label("Processus");
}

#[test]
fn switching_language_updates_labels() {
    let mut settings = common::test_settings(None);
    settings.language = Some(Lang::Fr);
    let app = App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path());
    let mut harness = common::harness(app);
    harness.run();
    harness.get_by_label("Processus");
    harness.get_by_label("EN").click();
    harness.run();
    harness.get_by_label("Processes");
    assert!(harness.query_by_label("Processus").is_none());
    harness.get_by_label("FR").click();
    harness.run();
    harness.get_by_label("Processus");
}

#[test]
fn every_tab_renders_in_both_languages_without_missing_glyphs() {
    for lang in [Lang::En, Lang::Fr] {
        for tab in [
            Tab::Processes,
            Tab::Problems,
            Tab::History,
            Tab::Diagnostic,
            Tab::Ai,
            Tab::Settings,
        ] {
            let mut settings = common::test_settings(Some(ThemePref::Dark));
            settings.language = Some(lang);
            let mut app =
                App::new_for_test(settings, common::fixture_snapshot(), common::temp_db_path());
            app.tab = tab;
            app.selected = Some(801);
            let mut harness = common::harness(app);
            harness.run();
        }
    }
}

#[test]
fn numbers_follow_language() {
    assert_eq!(fmt_number(1234.5, 1, Lang::Fr), "1 234,5");
    assert_eq!(fmt_number(1234.5, 1, Lang::En), "1,234.5");
}

#[test]
fn binary_units_are_translated() {
    let mib = 5 * 1024 * 1024;
    assert!(fmt_bytes(mib, Lang::Fr).ends_with("Mio"));
    assert!(fmt_bytes(mib, Lang::En).ends_with("MiB"));
    assert!(fmt_bytes(3 * 1024, Lang::Fr).ends_with("Kio"));
    assert!(fmt_bytes(3 * 1024, Lang::En).ends_with("KiB"));
    assert!(fmt_bytes(3 << 30, Lang::Fr).ends_with("Gio"));
    assert!(fmt_bytes(3 << 30, Lang::En).ends_with("GiB"));
    assert!(fmt_rate(2048.0, Lang::Fr).ends_with("Kio/s"));
    assert!(fmt_rate(2048.0, Lang::En).ends_with("KiB/s"));
}

#[test]
fn disclaimer_strings_exist_in_fr_and_en() {
    for key in [
        "safety.notice.title",
        "safety.notice.body",
        "safety.footer",
        "safety.verified_tooltip",
        "safety.ai_warning",
        "safety.scan_hint",
    ] {
        for lang in [Lang::En, Lang::Fr] {
            let text =
                i18n::lookup(lang, key).unwrap_or_else(|| panic!("{key} is missing in {lang:?}"));
            assert!(!text.trim().is_empty(), "{key} is empty in {lang:?}");
        }
    }
    for lang in [Lang::En, Lang::Fr] {
        let body = i18n::lookup(lang, "safety.notice.body").expect("notice body");
        assert!(body.contains("antivirus"), "{lang:?} notice body: {body}");
    }
    assert_eq!(
        i18n::lookup(Lang::En, "safety.footer"),
        Some("Diagnostic tool — not a replacement for an antivirus")
    );
    assert_eq!(
        i18n::lookup(Lang::Fr, "safety.footer"),
        Some("Outil de diagnostic — ne remplace pas un antivirus")
    );
    assert_eq!(
        i18n::lookup(Lang::En, "safety.scan_hint"),
        Some("Not sure about this program? Scan it with your antivirus.")
    );
}

#[test]
fn every_anomaly_kind_has_label() {
    assert!(AnomalyKind::ALL.contains(&AnomalyKind::Impersonation));
    assert!(AnomalyKind::ALL.contains(&AnomalyKind::NewApplication));
    for kind in AnomalyKind::ALL {
        for lang in [Lang::En, Lang::Fr] {
            assert!(
                i18n::lookup(lang, kind.label_key()).is_some(),
                "{kind:?}: {} missing in {lang:?}",
                kind.label_key()
            );
        }
    }
}

#[test]
fn states_severities_and_actions_have_labels() {
    let mut label_keys: Vec<&str> = vec![];
    label_keys.extend(
        [
            ProcState::Running,
            ProcState::Sleeping,
            ProcState::DiskSleep,
            ProcState::Stopped,
            ProcState::Zombie,
            ProcState::Idle,
            ProcState::Other,
        ]
        .map(ProcState::label_key),
    );
    label_keys
        .extend([Severity::Info, Severity::Warning, Severity::Critical].map(Severity::label_key));
    label_keys.extend(Action::all().iter().map(|a| a.label_key()));
    for key in label_keys {
        for lang in [Lang::En, Lang::Fr] {
            assert!(
                i18n::lookup(lang, key).is_some(),
                "{key} missing in {lang:?}"
            );
        }
    }
}

#[test]
fn the_catalogs_of_lot_3_exist_in_both_languages() {
    use kernelpulse_core::insights::Deviation;
    use kernelpulse_core::jobs::{JobKind, JobState, WaitReason};
    let mut keys: Vec<&str> = [
        Deviation::Unknown,
        Deviation::WithinUsual,
        Deviation::Above {
            cpu_ratio: 1.0,
            mem_ratio: 1.0,
        },
        Deviation::FarAbove {
            cpu_ratio: 1.0,
            mem_ratio: 1.0,
        },
    ]
    .iter()
    .map(Deviation::label_key)
    .collect();
    keys.extend(
        [
            JobKind::BaselineRefresh,
            JobKind::HistoryScan,
            JobKind::ScheduledAnalysis,
        ]
        .iter()
        .map(JobKind::label_key),
    );
    keys.extend(
        [
            JobState::Scheduled,
            JobState::Waiting(WaitReason::NotIdle),
            JobState::Running,
            JobState::Suspended,
            JobState::Done,
            JobState::Failed(String::new()),
            JobState::Cancelled,
        ]
        .iter()
        .map(JobState::label_key),
    );
    keys.extend(
        [
            WaitReason::NotIdle,
            WaitReason::OnBattery,
            WaitReason::NotYet,
        ]
        .iter()
        .map(WaitReason::label_key),
    );
    // The labels of the subjects of the AI page.
    keys.extend([
        "ai_program.label",
        "ai_alert.label",
        "ai_report.label",
        "ai_report.label_day",
        "ai_report.analyze",
    ]);
    for key in keys {
        for lang in [Lang::En, Lang::Fr] {
            assert!(
                i18n::lookup(lang, key).is_some(),
                "{key} missing in {lang:?}"
            );
        }
    }
    for domain in [
        "insights",
        "jobs",
        "ai_program",
        "ai_alert",
        "ai_report",
        "ai_history",
        "ai_history_ui",
    ] {
        for domains in [en::DOMAINS, fr::DOMAINS] {
            assert!(
                domains.iter().any(|(name, _)| *name == domain),
                "domain {domain} is not registered"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// No hard-coded interface text
// ---------------------------------------------------------------------------------------------

/// Calls whose string arguments are displayed to the user.
const TEXT_CALLS: &[&str] = &[
    ".label(",
    ".button(",
    ".small_button(",
    ".heading(",
    ".strong(",
    ".weak(",
    ".monospace(",
    ".small(",
    ".checkbox(",
    ".selectable_value(",
    ".on_hover_text(",
    ".on_disabled_hover_text(",
    ".hint_text(",
    "RichText::new(",
    "Window::new(",
    "CollapsingHeader::new(",
    "icon_button(",
    "badge(",
    "meter(",
];

/// Literals that are product names, not translatable text.
const ALLOWED_LITERALS: &[&str] = &["Kernel", "Pulse", "KernelPulse"];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read ui directory") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Removes the `tr!(...)` invocations (balanced parentheses) from `src`.
fn strip_tr(src: &str) -> String {
    let mut out = String::new();
    let mut rest = src;
    while let Some(at) = rest.find("tr!(") {
        out.push_str(&rest[..at]);
        let mut depth = 0usize;
        let mut end = rest.len();
        for (i, c) in rest[at..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = at + i + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// String literals of `args` that carry human-readable letters once `{...}` placeholders are
/// removed.
fn text_literals(args: &str) -> Vec<String> {
    let mut found = Vec::new();
    let chars: Vec<char> = args.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '"' {
            let mut j = i + 1;
            let mut lit = String::new();
            while j < chars.len() && chars[j] != '"' {
                if chars[j] == '\\' {
                    j += 1;
                }
                if j < chars.len() {
                    lit.push(chars[j]);
                }
                j += 1;
            }
            let mut visible = String::new();
            let mut in_braces = false;
            for c in lit.chars() {
                match c {
                    '{' => in_braces = true,
                    '}' => in_braces = false,
                    _ if !in_braces => visible.push(c),
                    _ => {}
                }
            }
            if visible.chars().any(char::is_alphabetic) && !ALLOWED_LITERALS.contains(&lit.as_str())
            {
                found.push(lit);
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    found
}

#[test]
fn no_hardcoded_ui_strings() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("ui");
    let mut files = Vec::new();
    rust_files(&dir, &mut files);
    assert!(files.len() > 5, "the ui directory was not scanned");
    let mut offences = Vec::new();
    for file in files {
        let name = file
            .file_name()
            .expect("file name")
            .to_string_lossy()
            .to_string();
        if name == "theme.rs" {
            continue; // design tokens; the text parameters come from the callers
        }
        let src = strip_tr(&std::fs::read_to_string(&file).expect("read source"));
        for call in TEXT_CALLS {
            let mut from = 0;
            while let Some(pos) = src[from..].find(call) {
                let start = from + pos + call.len();
                let mut depth = 1usize;
                let mut end = src.len();
                for (i, c) in src[start..].char_indices() {
                    match c {
                        '(' => depth += 1,
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                end = start + i;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                for lit in text_literals(&src[start..end]) {
                    let line = src[..start].matches('\n').count() + 1;
                    offences.push(format!("{name}:{line} {call} {lit:?}"));
                }
                from = start;
            }
        }
    }
    assert!(
        offences.is_empty(),
        "hard-coded interface strings (use tr!):\n{}",
        offences.join("\n")
    );
}
