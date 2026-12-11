//! Secret masking lives in `kernelpulse_core::redact` (the history store masks before writing
//! and must not depend on this crate); re-exported here for the AI code and the interface.

pub use kernelpulse_core::redact::*;
