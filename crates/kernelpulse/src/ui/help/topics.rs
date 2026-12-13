//! The help topics and the catalog keys of their texts.
//!
//! A topic is an enum variant, and the mapping variant -> keys is an exhaustive `match`: a topic
//! without keys does not compile. Whether the keys have a French and an English text is checked
//! at run time by the `every_topic_has_fr_and_en_text` test (a missing key shows as itself).

use kernelpulse_core::config::Thresholds;

use super::shortcuts;
use super::topics_settings::SettingsTopic;
use super::topics_simple::SimpleTopic;
use super::topics_table::TableTopic;
use crate::i18n;

/// Catalog keys of a topic: its title and its body (paragraphs separated by a blank line).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TopicKeys {
    pub title: &'static str,
    pub body: &'static str,
}

/// The pages of the Help panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeneralTopic {
    GettingStarted,
    ReadingTable,
    History,
    Problems,
    Ai,
    Settings,
    Shortcuts,
    Glossary,
    NotAntivirus,
}

impl GeneralTopic {
    /// Every page, in display order.
    pub const ALL: &'static [GeneralTopic] = &[
        GeneralTopic::GettingStarted,
        GeneralTopic::ReadingTable,
        GeneralTopic::History,
        GeneralTopic::Problems,
        GeneralTopic::Ai,
        GeneralTopic::Settings,
        GeneralTopic::Shortcuts,
        GeneralTopic::Glossary,
        GeneralTopic::NotAntivirus,
    ];

    /// Catalog keys of the page.
    pub const fn keys(self) -> TopicKeys {
        match self {
            GeneralTopic::GettingStarted => TopicKeys {
                title: "help.page.getting_started.title",
                body: "help.page.getting_started.body",
            },
            GeneralTopic::ReadingTable => TopicKeys {
                title: "help.page.reading_table.title",
                body: "help.page.reading_table.body",
            },
            GeneralTopic::History => TopicKeys {
                title: "help.page.history.title",
                body: "help.page.history.body",
            },
            GeneralTopic::Problems => TopicKeys {
                title: "help.page.problems.title",
                body: "help.page.problems.body",
            },
            GeneralTopic::Ai => TopicKeys {
                title: "help.page.ai.title",
                body: "help.page.ai.body",
            },
            GeneralTopic::Settings => TopicKeys {
                title: "help.page.settings.title",
                body: "help.page.settings.body",
            },
            GeneralTopic::Shortcuts => TopicKeys {
                title: "help.page.shortcuts.title",
                body: "help.page.shortcuts.body",
            },
            GeneralTopic::Glossary => TopicKeys {
                title: "help.page.glossary.title",
                body: "help.page.glossary.body",
            },
            GeneralTopic::NotAntivirus => TopicKeys {
                title: "help.page.not_antivirus.title",
                body: "help.page.not_antivirus.body",
            },
        }
    }
}

/// A subject of the help: a page of the panel, or a topic explained next to a control (the
/// nested enums are filled by the tasks that own those screens).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpTopic {
    General(GeneralTopic),
    Table(TableTopic),
    Settings(SettingsTopic),
    Simple(SimpleTopic),
}

impl Default for HelpTopic {
    fn default() -> Self {
        HelpTopic::General(GeneralTopic::GettingStarted)
    }
}

impl HelpTopic {
    /// Catalog keys of the topic: each family resolves its own variants.
    pub const fn keys(self) -> TopicKeys {
        match self {
            HelpTopic::General(t) => t.keys(),
            HelpTopic::Table(t) => t.keys(),
            HelpTopic::Settings(t) => t.keys(),
            HelpTopic::Simple(t) => t.keys(),
        }
    }

    /// Every topic of every family.
    pub fn all() -> Vec<HelpTopic> {
        let mut all: Vec<HelpTopic> = GeneralTopic::ALL
            .iter()
            .copied()
            .map(HelpTopic::General)
            .collect();
        all.extend(TableTopic::ALL.iter().copied().map(HelpTopic::Table));
        all.extend(SettingsTopic::ALL.iter().copied().map(HelpTopic::Settings));
        all.extend(SimpleTopic::ALL.iter().copied().map(HelpTopic::Simple));
        all
    }

    /// Title in the current language.
    pub fn title(self) -> &'static str {
        i18n::tr_key(self.keys().title)
    }

    /// Body in the current language. The thresholds the help quotes are those of the analyzer
    /// (read from the code's defaults, never copied into the text).
    pub fn body(self) -> String {
        let text = i18n::tr_key(self.keys().body);
        match self {
            HelpTopic::General(GeneralTopic::Problems) | HelpTopic::Table(_) => {
                i18n::format_template(text, &threshold_args(&Thresholds::default()))
            }
            HelpTopic::Simple(t) => t.body(),
            _ => text.to_string(),
        }
    }

    /// Everything the search looks at for this topic.
    fn search_text(self) -> String {
        let mut text = format!("{}\n{}", self.title(), self.body());
        if self == HelpTopic::General(GeneralTopic::Shortcuts) {
            for row in shortcuts::sheet_rows() {
                text.push('\n');
                text.push_str(&row.key);
                text.push(' ');
                text.push_str(&row.action);
            }
        }
        text
    }
}

/// A number as the help writes it: no decimals when it is whole.
fn plain(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    }
}

/// The `{name}` values of the Problems page, taken from the analyzer's thresholds.
fn threshold_args(t: &Thresholds) -> Vec<(&'static str, String)> {
    const MIB: f64 = 1024.0 * 1024.0;
    vec![
        ("cpu_pct", plain(f64::from(t.cpu_sustained_pct))),
        ("cpu_secs", plain(t.cpu_sustained_secs)),
        ("mem_warn", plain(t.mem_share_warn * 100.0)),
        ("mem_crit", plain(t.mem_share_crit * 100.0)),
        ("leak_mib", plain(t.leak_min_bytes_per_min / MIB)),
        ("leak_mins", plain(t.leak_window_secs / 60.0)),
        ("io_mib", plain(t.io_bps / MIB)),
        ("io_secs", plain(t.io_sustained_secs)),
        ("stuck_secs", plain(t.stuck_secs)),
        ("crash_count", t.crash_loop_count.to_string()),
        ("crash_secs", plain(t.crash_loop_window_secs)),
        ("children", t.max_children.to_string()),
    ]
}

/// The pages whose title or content contains `query`, ignoring case (all of them when the query
/// is blank), in display order.
pub fn search_pages(query: &str) -> Vec<GeneralTopic> {
    let needle = query.trim().to_lowercase();
    GeneralTopic::ALL
        .iter()
        .copied()
        .filter(|page| {
            needle.is_empty()
                || HelpTopic::General(*page)
                    .search_text()
                    .to_lowercase()
                    .contains(&needle)
        })
        .collect()
}
