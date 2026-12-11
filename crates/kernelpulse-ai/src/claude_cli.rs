//! Owned by T09.
//!
//! Claude Code CLI provider.

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use anyhow::Result;

use crate::provider::{AiProvider, AiReport};

pub struct ClaudeCliProvider {
    bin: PathBuf,
    timeout: Duration,
}

impl ClaudeCliProvider {
    pub fn detect() -> Option<PathBuf> {
        None
    }
    pub fn new(bin: PathBuf, timeout: Duration) -> Self {
        Self { bin, timeout }
    }
    pub fn build_command(&self, _args: &[&str]) -> Command {
        Command::new(&self.bin)
    }
}

impl AiProvider for ClaudeCliProvider {
    fn analyze(&self, _system: &str, _context: &str) -> Result<AiReport> {
        let _ = self.timeout;
        anyhow::bail!("todo")
    }
    fn test_connection(&self) -> Result<String> {
        anyhow::bail!("todo")
    }
}
