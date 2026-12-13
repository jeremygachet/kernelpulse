//! Help topics of the settings tab (filled by U3). No topic yet: the enum is empty, so the
//! exhaustive mapping below has nothing to cover, and a variant added later cannot compile
//! without its catalog keys.

use super::topics::TopicKeys;

/// Topics explained next to the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTopic {}

impl SettingsTopic {
    /// Every topic of the settings, in display order.
    pub const ALL: &'static [SettingsTopic] = &[];

    /// Catalog keys of the topic.
    pub const fn keys(self) -> TopicKeys {
        match self {}
    }
}
