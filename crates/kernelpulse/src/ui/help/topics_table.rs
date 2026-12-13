//! Help topics of the process table (filled by U2). No topic yet: the enum is empty, so the
//! exhaustive mapping below has nothing to cover, and a variant added later cannot compile
//! without its catalog keys.

use super::topics::TopicKeys;

/// Topics explained next to the process table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableTopic {}

impl TableTopic {
    /// Every topic of the table, in display order.
    pub const ALL: &'static [TableTopic] = &[];

    /// Catalog keys of the topic.
    pub const fn keys(self) -> TopicKeys {
        match self {}
    }
}
