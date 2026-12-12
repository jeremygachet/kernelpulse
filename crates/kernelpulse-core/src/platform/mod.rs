//! Owned by T01 (declarations); each submodule has its own owner, see its header.
//!
//! The only module of the workspace that may contain `unsafe` code (the crate root allows it
//! here and denies it everywhere else). Every `unsafe` block carries a `// SAFETY:` comment.

pub mod child_kill;
pub mod console;
pub mod file_stamp;
pub mod fs_perms;
pub mod idle;
pub mod peer_cred;
pub mod pipe_acl;
pub mod priority;
pub mod proc_ctl;
pub mod shell;
pub mod shutdown;
pub mod user;
pub mod wintrust;
