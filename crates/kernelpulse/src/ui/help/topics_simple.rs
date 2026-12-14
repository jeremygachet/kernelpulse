//! Help topics of the simple mode: the subjects explained next to the application list, the
//! card and the timeline, in plain words. The mapping variant -> keys is an exhaustive `match`:
//! a topic cannot compile without its catalog keys.

use super::topics::TopicKeys;
use crate::i18n;
use crate::ui::simple::app_list::{CPU_HIGH, CPU_MEDIUM, MEM_HIGH, MEM_MEDIUM};

/// Topics explained in the simple mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimpleTopic {
    /// The levels Low / Medium / High and what they are based on.
    Impact,
    /// The badges Verified / Unsigned / Packaged / Unknown.
    Badges,
    /// The timeline and the collector that fills it.
    Timeline,
}

impl SimpleTopic {
    /// Every topic of the simple mode, in display order.
    pub const ALL: &'static [SimpleTopic] = &[
        SimpleTopic::Impact,
        SimpleTopic::Badges,
        SimpleTopic::Timeline,
    ];

    /// Catalog keys of the topic.
    pub const fn keys(self) -> TopicKeys {
        match self {
            SimpleTopic::Impact => TopicKeys {
                title: "help_simple.impact.title",
                body: "help_simple.impact.body",
            },
            SimpleTopic::Badges => TopicKeys {
                title: "help_simple.badges.title",
                body: "help_simple.badges.body",
            },
            SimpleTopic::Timeline => TopicKeys {
                title: "help_simple.timeline.title",
                body: "help_simple.timeline.body",
            },
        }
    }

    /// Body in the current language. The thresholds of the impact levels are those the list
    /// applies (the constants of the code, never copied into the text), and the words of the
    /// levels are the ones the list shows.
    pub fn body(self) -> String {
        let text = i18n::tr_key(self.keys().body);
        match self {
            SimpleTopic::Impact => fill(
                text,
                &[
                    ("cpu_high", percent(CPU_HIGH)),
                    ("cpu_medium", percent(CPU_MEDIUM)),
                    ("mem_high", percent(MEM_HIGH)),
                    ("mem_medium", percent(MEM_MEDIUM)),
                    ("low", i18n::tr_key("simple.impact.low").to_string()),
                    ("medium", i18n::tr_key("simple.impact.medium").to_string()),
                    ("high", i18n::tr_key("simple.impact.high").to_string()),
                ],
            ),
            SimpleTopic::Badges | SimpleTopic::Timeline => text.to_string(),
        }
    }
}

/// A threshold as the help writes it: no decimals when it is whole.
fn percent(v: f32) -> String {
    if v.fract() == 0.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    }
}

/// Replaces each `<name>` of `text` by its value. The simple-mode texts use this marker, not the
/// `{name}` one of the catalogs, because `{name}` is reserved to the analyzer thresholds by the
/// `help_texts_have_no_process_data` test.
fn fill(text: &str, values: &[(&str, String)]) -> String {
    values.iter().fold(text.to_string(), |acc, (name, value)| {
        acc.replace(&format!("<{name}>"), value)
    })
}
