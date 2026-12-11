//! Application settings, persisted as JSON in the configuration directory.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Thresholds {
    /// CPU (% of one core) above which a process is "hot".
    pub cpu_sustained_pct: f32,
    /// Minimum duration (s) above the CPU threshold to raise an alert.
    pub cpu_sustained_secs: f64,
    /// Share of total RAM that triggers a warning.
    pub mem_share_warn: f64,
    /// Share of total RAM that triggers a critical alert.
    pub mem_share_crit: f64,
    /// Observation window for memory leak detection (s).
    pub leak_window_secs: f64,
    /// Minimum growth (bytes/min) to suspect a leak.
    pub leak_min_bytes_per_min: f64,
    /// Sustained disk throughput (bytes/s) considered an I/O storm.
    pub io_bps: f64,
    pub io_sustained_secs: f64,
    /// Minimum duration in `D` / zombie state before an alert (s).
    pub stuck_secs: f64,
    /// Number of quick terminations of the same program for a crash loop.
    pub crash_loop_count: usize,
    pub crash_loop_window_secs: f64,
    /// Number of direct children that triggers an alert (fork bomb).
    pub max_children: usize,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            cpu_sustained_pct: 90.0,
            cpu_sustained_secs: 30.0,
            mem_share_warn: 0.25,
            mem_share_crit: 0.50,
            leak_window_secs: 300.0,
            leak_min_bytes_per_min: 2.0 * 1024.0 * 1024.0,
            io_bps: 50.0 * 1024.0 * 1024.0,
            io_sustained_secs: 30.0,
            stuck_secs: 15.0,
            crash_loop_count: 5,
            crash_loop_window_secs: 120.0,
            max_children: 200,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Refresh interval (ms).
    pub refresh_ms: u64,
    /// Duration kept in memory for the graphs (s).
    pub memory_window_secs: f64,
    /// Write interval to the SQLite history (s).
    pub persist_every_secs: f64,
    /// Retention of the persistent history (days).
    pub retention_days: u32,
    /// Maximum number of processes recorded per persistent sample.
    pub persist_top_n: usize,
    pub thresholds: Thresholds,
    /// Claude model used for the AI analysis.
    pub ai_model: String,
    /// Reasoning effort level (low | medium | high | xhigh | max).
    pub ai_effort: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            refresh_ms: 1000,
            memory_window_secs: 600.0,
            persist_every_secs: 10.0,
            retention_days: 7,
            persist_top_n: 30,
            thresholds: Thresholds::default(),
            ai_model: "claude-opus-5-5".into(),
            ai_effort: "high".into(),
        }
    }
}

pub fn project_dirs() -> Option<directories::ProjectDirs> {
    directories::ProjectDirs::from("org", "kernelpulse", "kernelpulse")
}

pub fn config_path() -> Option<PathBuf> {
    project_dirs().map(|d| d.config_dir().join("settings.json"))
}

pub fn data_dir() -> PathBuf {
    project_dirs()
        .map(|d| d.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

impl Settings {
    pub fn load() -> Self {
        config_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let path =
            config_path().ok_or_else(|| anyhow::anyhow!("configuration directory not found"))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}
