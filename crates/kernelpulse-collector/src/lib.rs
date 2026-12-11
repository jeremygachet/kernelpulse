//! KernelPulse collector: the only writer of the history database.
//!
//! It samples at a slow rate, runs the analyzer, persists, notifies, and serves snapshots,
//! anomalies and events to the interface over local IPC.

#![forbid(unsafe_code)]

pub mod autostart;
pub mod lock;
pub mod notify;
pub mod run;
