//! Interface / notification language and its detection from a system locale string.

use serde::{Deserialize, Serialize};

/// Languages the application is translated into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    En,
    Fr,
}

/// Maps a locale identifier (`fr_FR`, `fr-CA`, `fr_FR.UTF-8`, `fr`) to a language.
/// French locales give [`Lang::Fr`]; everything else, including an empty string, gives
/// [`Lang::En`].
pub fn lang_from_locale(locale: &str) -> Lang {
    let primary = locale
        .split(['_', '-', '.', '@'])
        .next()
        .unwrap_or_default();
    if primary.eq_ignore_ascii_case("fr") {
        Lang::Fr
    } else {
        Lang::En
    }
}
