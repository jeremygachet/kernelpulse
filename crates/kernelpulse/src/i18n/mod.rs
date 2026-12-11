//! Owned by T02b.
//!
//! Translation catalogs and the `tr!` macro.
//!
//! The catalogs are static, sorted `(key, text)` tables compiled into the binary, one file per
//! domain (`common`, `process`, ...); a key starts with the name of its domain (`process.count`),
//! so a lookup picks the table from the prefix and binary-searches it: no file is read and
//! nothing is built at run time.
//!
//! The current language is **per thread**: the interface runs on one thread, and tests, which
//! run in parallel on separate threads, then never interfere with each other.

use std::cell::Cell;

use kernelpulse_core::lang::{Lang, lang_from_locale};

pub mod en;
pub mod fr;

/// One catalog: `(key, text)` pairs sorted by key.
pub type Entries = &'static [(&'static str, &'static str)];

/// All the domains of a language: `(domain name, entries)`.
pub type Domains = &'static [(&'static str, Entries)];

thread_local! {
    static LANG: Cell<Lang> = const { Cell::new(Lang::En) };
}

/// Sets the language `tr!` translates into, for the current thread.
pub fn set_lang(l: Lang) {
    LANG.with(|c| c.set(l));
}

/// Language `tr!` translates into on the current thread.
pub fn lang() -> Lang {
    LANG.with(Cell::get)
}

/// Language to use: the one chosen in the settings, otherwise the one of the system locale
/// (`read_locale` is injectable so that tests do not depend on the machine), otherwise English.
pub fn resolve_lang(setting: Option<Lang>, read_locale: &dyn Fn() -> Option<String>) -> Lang {
    setting.unwrap_or_else(|| {
        read_locale()
            .map(|l| lang_from_locale(&l))
            .unwrap_or_default()
    })
}

/// The locale of the operating system.
pub fn system_locale() -> Option<String> {
    sys_locale::get_locale()
}

fn domains(l: Lang) -> Domains {
    match l {
        Lang::En => en::DOMAINS,
        Lang::Fr => fr::DOMAINS,
    }
}

/// Text of `key` in `l`, or `None` when the catalog has no such key.
pub fn lookup(l: Lang, key: &str) -> Option<&'static str> {
    let domain = key.split_once('.')?.0;
    let (_, entries) = domains(l).iter().find(|(name, _)| *name == domain)?;
    entries
        .binary_search_by(|(k, _)| (*k).cmp(key))
        .ok()
        .map(|i| entries[i].1)
}

/// Text of `key` in the current language; the key itself when it is missing (visible in the
/// interface, and caught by the catalog tests).
pub fn tr_key(key: &'static str) -> &'static str {
    lookup(lang(), key).unwrap_or(key)
}

/// Text of a key known only at run time (read from the history database, for example), in the
/// current language; `None` when it is not a catalog key.
pub fn tr_dynamic(key: &str) -> Option<&'static str> {
    lookup(lang(), key)
}

/// Replaces every `{name}` of `template` by its value in `args`; unknown placeholders stay.
pub fn format_template(template: &str, args: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => {
                let name = &after[..close];
                match args.iter().find(|(n, _)| *n == name) {
                    Some((_, value)) => out.push_str(value),
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &after[close + 1..];
            }
            None => {
                out.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Interpolates `args` into the text of `key` in the current language.
pub fn tr_args(key: &'static str, args: &[(&str, String)]) -> String {
    format_template(tr_key(key), args)
}

/// Translates a catalog key: `tr!("process.title")` gives a `&'static str`;
/// `tr!("process.count", n = 3)` fills the `{n}` placeholders and gives a `String`.
#[macro_export]
macro_rules! tr {
    ($key:expr) => {
        $crate::i18n::tr_key($key)
    };
    ($key:expr, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::i18n::tr_args($key, &[$((stringify!($name), ($value).to_string())),+])
    };
}
