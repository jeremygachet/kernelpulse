//! Owned by T04 (the loop); T13 adds the IPC server and T20 the notifications.
//!
//! What the collector loop needs to run. `run(ctx)` itself is written by T04.

use std::sync::atomic::{AtomicBool, AtomicU32};
use std::sync::{Arc, RwLock};

use kernelpulse_core::config::Settings;
use kernelpulse_core::ipc::LiveState;

/// Everything shared between the collector loop, its IPC server and the process entry point.
pub struct RunContext {
    pub settings: Arc<RwLock<Settings>>,
    /// Set to ask the loop to stop.
    pub shutdown: Arc<AtomicBool>,
    /// Current sampling interval (ms): the background interval, or the fast interval requested
    /// by a subscribed interface.
    pub cadence: Arc<AtomicU32>,
    pub live: Arc<RwLock<LiveState>>,
    /// Set to ask for a maintenance run at the next iteration.
    pub maintenance_now: Arc<AtomicBool>,
    /// Stable warning keys found at startup (for example `autostart_hash_changed`).
    pub startup_warnings: Vec<String>,
}
