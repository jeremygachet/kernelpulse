//! Command line of the interface: one option table drives the argument parsing **and** the help
//! text, so that an option cannot be forgotten in the help. The help follows the language of the
//! system.

use kernelpulse_ai::keys::SecretStore;
use kernelpulse_ai::provider::ProviderKind;
use kernelpulse_core::lang::{Lang, lang_from_locale};

/// Program name shown by `--help` and `--version`.
pub const PROGRAM: &str = "kernelpulse";

/// Version of the program (the workspace version).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What an option does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    DeleteApiKeys,
    Help,
    Version,
}

/// One row of the option table.
#[derive(Debug, Clone, Copy)]
pub struct Opt {
    pub flag: &'static str,
    pub short: Option<&'static str>,
    pub kind: Kind,
    /// Description, English.
    pub en: &'static str,
    /// Description, French.
    pub fr: &'static str,
}

/// Every option of the interface.
pub const OPTIONS: &[Opt] = &[
    Opt {
        flag: "--delete-api-keys",
        short: None,
        kind: Kind::DeleteApiKeys,
        en: "Delete the API keys kept in the system keyring and exit.",
        fr: "Supprimer les clés d'API conservées dans le trousseau du système et quitter.",
    },
    Opt {
        flag: "--help",
        short: Some("-h"),
        kind: Kind::Help,
        en: "Print this help and exit.",
        fr: "Afficher cette aide et quitter.",
    },
    Opt {
        flag: "--version",
        short: Some("-V"),
        kind: Kind::Version,
        en: "Print the version and exit.",
        fr: "Afficher la version et quitter.",
    },
];

/// Result of reading the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parsed {
    /// Open the window.
    Run,
    /// Empty the keyring, for `kernelpulse-collector --uninstall --purge-data`: the collector
    /// does not carry the keyring code itself.
    DeleteApiKeys,
    Help,
    Version,
}

/// Reads the arguments that follow the program name. `--help` wins over `--version`, which wins
/// over the rest; anything unknown is an error.
pub fn parse(args: &[String]) -> Result<Parsed, String> {
    let mut parsed = Parsed::Run;
    for arg in args {
        let Some(opt) = OPTIONS
            .iter()
            .find(|o| o.flag == arg || o.short == Some(arg.as_str()))
        else {
            return Err(format!("unknown argument `{arg}`"));
        };
        parsed = match (opt.kind, parsed) {
            (Kind::Help, _) | (_, Parsed::Help) => Parsed::Help,
            (Kind::Version, _) | (_, Parsed::Version) => Parsed::Version,
            (Kind::DeleteApiKeys, _) => Parsed::DeleteApiKeys,
        };
    }
    Ok(parsed)
}

/// Deletes the stored key of every provider. One failure does not stop the others.
pub fn delete_api_keys(store: &dyn SecretStore) -> Result<(), String> {
    let failures: Vec<String> = ProviderKind::ALL
        .iter()
        .filter_map(|&kind| store.delete(kind).err())
        .map(|e| format!("{e:#}"))
        .collect();
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("; "))
    }
}

/// Column at which the descriptions of the help text are wrapped.
const WRAP: usize = 100;

/// The help text, in `lang`, generated from [`OPTIONS`].
pub fn usage(lang: Lang) -> String {
    let (description, usage_title, options_title) = match lang {
        Lang::En => (
            "KernelPulse: a lightweight process monitor and task manager. Run it without option to open the window.",
            "Usage:",
            "Options:",
        ),
        Lang::Fr => (
            "KernelPulse : un moniteur de processus et gestionnaire de tâches léger. Lancez-le sans option pour ouvrir la fenêtre.",
            "Utilisation :",
            "Options :",
        ),
    };
    let names: Vec<String> = OPTIONS
        .iter()
        .map(|o| match o.short {
            Some(s) => format!("{s}, {}", o.flag),
            None => format!("    {}", o.flag),
        })
        .collect();
    let width = names.iter().map(String::len).max().unwrap_or(0);
    let mut text = format!(
        "{PROGRAM} {VERSION}\n{description}\n\n{usage_title} {PROGRAM} [OPTIONS]\n\n{options_title}\n"
    );
    for (name, opt) in names.iter().zip(OPTIONS) {
        let desc = match lang {
            Lang::En => opt.en,
            Lang::Fr => opt.fr,
        };
        let indent = " ".repeat(width + 4);
        let mut line = format!("  {name:<width$}  ");
        let mut first = true;
        for word in desc.split_whitespace() {
            if !first && line.chars().count() + 1 + word.chars().count() > WRAP {
                text.push_str(line.trim_end());
                text.push('\n');
                line = indent.clone();
                first = true;
            }
            if !first {
                line.push(' ');
            }
            line.push_str(word);
            first = false;
        }
        text.push_str(&line);
        text.push('\n');
    }
    text
}

/// The line printed by `--version`.
pub fn version_line() -> String {
    format!("{PROGRAM} {VERSION}")
}

/// Language of the system, for the help text.
pub fn system_lang() -> Lang {
    lang_from_locale(&sys_locale::get_locale().unwrap_or_default())
}
