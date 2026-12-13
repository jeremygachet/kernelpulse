//! Help topics of the simple mode (filled by U4). No topic yet: the enum is empty, so the
//! exhaustive mapping below has nothing to cover, and a variant added later cannot compile
//! without its catalog keys.

use super::topics::TopicKeys;

/// Topics explained in the simple mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimpleTopic {}

impl SimpleTopic {
    /// Every topic of the simple mode, in display order.
    pub const ALL: &'static [SimpleTopic] = &[];

    /// Catalog keys of the topic.
    pub const fn keys(self) -> TopicKeys {
        match self {}
    }
}
