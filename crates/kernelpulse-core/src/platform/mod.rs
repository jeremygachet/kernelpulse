//! The only module of the workspace that may contain `unsafe` code (the crate root allows it
//! here and denies it everywhere else). Every `unsafe` block carries a `// SAFETY:` comment.

#[cfg(windows)]
pub mod app_roots;
pub mod child_kill;
#[cfg(windows)]
pub mod consent;
pub mod console;
pub mod detached;
pub mod file_stamp;
pub mod fs_perms;
#[cfg(windows)]
pub mod gpu_engines;
pub mod idle;
#[cfg(windows)]
pub mod net_table;
#[cfg(any(target_os = "linux", test))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod open_files;
pub mod peer_cred;
pub mod pipe_acl;
pub mod power;
pub mod priority;
pub mod proc_ctl;
pub mod session_end;
pub mod shell;
pub mod shutdown;
pub mod startup_entry;
pub mod user;
pub mod wintrust;
