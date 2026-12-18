//! Command line of the collector: one option table drives the argument parsing **and** the help
//! text, so that an option cannot be forgotten in the help. The help follows the language of the
//! system.

use kernelpulse_core::lang::{Lang, lang_from_locale};

/// What an option does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Foreground,
    Once,
    InstallAutostart,
    UninstallAutostart,
    AutostartStatus,
    RefreshAutostart,
    Uninstall,
    PurgeData,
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

/// Every option of the collector.
pub const OPTIONS: &[Opt] = &[
    Opt {
        flag: "--foreground",
        short: None,
        kind: Kind::Foreground,
        en: "Stay attached to the terminal (Linux: log to stderr; Windows has no console, the log always goes to collector.log in the data directory).",
        fr: "Rester attaché au terminal (Linux : journal sur stderr ; Windows n'a pas de console, le journal va toujours dans collector.log, dans le dossier de données).",
    },
    Opt {
        flag: "--once",
        short: None,
        kind: Kind::Once,
        en: "Take one sample, write it to the history and exit.",
        fr: "Prendre un échantillon, l'écrire dans l'historique et quitter.",
    },
    Opt {
        flag: "--install-autostart",
        short: None,
        kind: Kind::InstallAutostart,
        en: "Start the collector with your session (refused from a temporary or downloads folder), then exit.",
        fr: "Lancer le collecteur avec votre session (refusé depuis un dossier temporaire ou de téléchargements), puis quitter.",
    },
    Opt {
        flag: "--uninstall-autostart",
        short: None,
        kind: Kind::UninstallAutostart,
        en: "Remove the automatic start, then exit.",
        fr: "Supprimer le démarrage automatique, puis quitter.",
    },
    Opt {
        flag: "--autostart-status",
        short: None,
        kind: Kind::AutostartStatus,
        en: "Tell whether the automatic start is installed and the binary unchanged.",
        fr: "Dire si le démarrage automatique est installé et si le binaire est inchangé.",
    },
    Opt {
        flag: "--refresh-autostart",
        short: None,
        kind: Kind::RefreshAutostart,
        en: "After an update: record the new hash of the program if it is the registered one. An automatic start that you switched off stays off.",
        fr: "Après une mise à jour : enregistrer la nouvelle empreinte du programme s'il est celui qui est inscrit. Un démarrage automatique que vous avez désactivé le reste.",
    },
    Opt {
        flag: "--uninstall",
        short: None,
        kind: Kind::Uninstall,
        en: "Remove the automatic start before the programs are deleted, then exit. The history, the settings and the API keys are kept.",
        fr: "Supprimer le démarrage automatique avant de supprimer les programmes, puis quitter. L'historique, les réglages et les clés d'API sont conservés.",
    },
    Opt {
        flag: "--purge-data",
        short: None,
        kind: Kind::PurgeData,
        en: "With --uninstall: also delete the history, the settings and the API keys. This cannot be undone.",
        fr: "Avec --uninstall : supprimer aussi l'historique, les réglages et les clés d'API. C'est définitif.",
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
    /// Run the collector (or take one sample).
    Run(crate::Cli),
    /// One autostart action, then exit.
    Autostart(Kind),
    /// Remove what is outside the program folder, then exit.
    Uninstall {
        purge_data: bool,
    },
    Help,
    Version,
}

fn lookup(arg: &str) -> Option<&'static Opt> {
    OPTIONS
        .iter()
        .find(|o| o.flag == arg || o.short == Some(arg))
}

/// Reads the arguments that follow the program name. `--help` and `--version` win over
/// everything else; an autostart action must be the only argument, `--uninstall` accepts
/// `--purge-data` only; anything unknown is an error.
pub fn parse(args: &[String]) -> Result<Parsed, String> {
    let mut cli = crate::Cli::default();
    let mut action = None;
    let mut purge_data = false;
    let mut help = false;
    let mut version = false;
    for arg in args {
        let Some(opt) = lookup(arg) else {
            return Err(format!("unknown argument `{arg}`"));
        };
        match opt.kind {
            Kind::Foreground => cli.foreground = true,
            Kind::Once => cli.once = true,
            Kind::Help => help = true,
            Kind::Version => version = true,
            Kind::PurgeData => purge_data = true,
            other => action = Some(other),
        }
    }
    if help {
        return Ok(Parsed::Help);
    }
    if version {
        return Ok(Parsed::Version);
    }
    match action {
        Some(Kind::Uninstall) if args.len() == 1 + usize::from(purge_data) => {
            Ok(Parsed::Uninstall { purge_data })
        }
        Some(Kind::Uninstall) => {
            Err("--uninstall can only be combined with --purge-data".to_string())
        }
        _ if purge_data => Err("--purge-data needs --uninstall".to_string()),
        Some(kind) if args.len() == 1 => Ok(Parsed::Autostart(kind)),
        Some(_) => Err("an autostart option cannot be combined with other arguments".to_string()),
        None => Ok(Parsed::Run(cli)),
    }
}

/// The help text, in `lang`, generated from [`OPTIONS`].
pub fn usage(lang: Lang) -> String {
    let (description, usage_title, options_title) = match lang {
        Lang::En => (
            "Background collector of KernelPulse: samples the system, records the history and detects problems.",
            "Usage:",
            "Options:",
        ),
        Lang::Fr => (
            "Collecteur d'arrière-plan de KernelPulse : échantillonne le système, enregistre l'historique et détecte les problèmes.",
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
        "{} {}\n{description}\n\n{usage_title} {} [OPTIONS]\n\n{options_title}\n",
        crate::PROGRAM,
        crate::VERSION,
        crate::PROGRAM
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

/// Column at which the descriptions of the help text are wrapped.
const WRAP: usize = 100;

/// The line printed by `--version`.
pub fn version_line() -> String {
    format!("{} {}", crate::PROGRAM, crate::VERSION)
}

/// Language of the system, for the help text.
pub fn system_lang() -> Lang {
    lang_from_locale(&sys_locale::get_locale().unwrap_or_default())
}
