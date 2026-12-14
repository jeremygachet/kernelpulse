//! Help topics of the settings tab: the subjects explained next to the settings, each with a
//! title and a body (the Help panel) and a short permanent helper shown under its section. The
//! mapping variant -> keys is an exhaustive `match`: a topic cannot compile without its keys.

use super::topics::TopicKeys;

/// Topics explained next to the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTopic {
    /// Language, theme, text size.
    Appearance,
    /// The collector and its sampling cadences.
    Collector,
    /// The three levels of detail of the history, the size ceiling, the estimate.
    Retention,
    /// Writing to disk: points to the "Disk writes" section, never copies it.
    Flush,
    /// Desktop notifications: level, kinds, snooze, general switch.
    Notifications,
    /// AI providers, the key in the keyring, what is sent and when.
    Ai,
}

impl SettingsTopic {
    /// Every topic of the settings, in display order.
    pub const ALL: &'static [SettingsTopic] = &[
        SettingsTopic::Appearance,
        SettingsTopic::Collector,
        SettingsTopic::Retention,
        SettingsTopic::Flush,
        SettingsTopic::Notifications,
        SettingsTopic::Ai,
    ];

    /// Catalog keys of the topic.
    pub const fn keys(self) -> TopicKeys {
        match self {
            SettingsTopic::Appearance => TopicKeys {
                title: "help_settings.appearance.title",
                body: "help_settings.appearance.body",
            },
            SettingsTopic::Collector => TopicKeys {
                title: "help_settings.collector.title",
                body: "help_settings.collector.body",
            },
            SettingsTopic::Retention => TopicKeys {
                title: "help_settings.retention.title",
                body: "help_settings.retention.body",
            },
            SettingsTopic::Flush => TopicKeys {
                title: "help_settings.flush.title",
                body: "help_settings.flush.body",
            },
            SettingsTopic::Notifications => TopicKeys {
                title: "help_settings.notifications.title",
                body: "help_settings.notifications.body",
            },
            SettingsTopic::Ai => TopicKeys {
                title: "help_settings.ai.title",
                body: "help_settings.ai.body",
            },
        }
    }

    /// Key of the short text shown permanently under the section. For the disk writes it is the
    /// text the section already carries (it is pointed to, not repeated).
    pub const fn helper_key(self) -> &'static str {
        match self {
            SettingsTopic::Appearance => "help_settings.appearance.helper",
            SettingsTopic::Collector => "help_settings.collector.helper",
            SettingsTopic::Retention => "help_settings.retention.helper",
            SettingsTopic::Flush => "retention.flush.help",
            SettingsTopic::Notifications => "help_settings.notifications.helper",
            SettingsTopic::Ai => "help_settings.ai.helper",
        }
    }
}
