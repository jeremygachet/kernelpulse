//! Owned by T04 (the loop), T11 (autostart flags) and T20 (notifications).
//!
//! Entry point of the windowless collector.

#![cfg_attr(windows, windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use std::process::ExitCode;

use kernelpulse_collector::lock::InstanceLock;
use kernelpulse_collector::{
    CappedLog, Cli, LOG_CAP_BYTES, RunContext, USAGE, data_dir_with_env, parse_args, run, run_once,
};
use kernelpulse_core::config::Settings;
use kernelpulse_core::platform::priority::lower_own_priority;

const DEFAULT_LOG_FILTER: &str = "warn,kernelpulse_collector=info,kernelpulse_core=info";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cli = match parse_args(&args) {
        Ok(cli) => cli,
        Err(message) => {
            eprintln!("{message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    init_logging(&cli);
    // Before any thread is spawned: on Linux the priority is per thread and inherited.
    if let Err(e) = lower_own_priority() {
        log::warn!("could not lower the collector priority: {e:#}");
    }

    if cli.once {
        // One diagnostic sample: no instance lock, it does not stay around.
        return finish(run_once(Settings::load()));
    }
    let _lock = match InstanceLock::acquire_default() {
        Ok(lock) => lock,
        Err(e) => {
            // Starting twice (autostart + manual launch) is not a failure.
            log::info!("not starting: {e:#}");
            return ExitCode::SUCCESS;
        }
    };
    log::info!("collector started (pid {})", std::process::id());
    finish(run(RunContext::new(Settings::load(), Vec::new())))
}

fn finish(result: anyhow::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            log::error!("collector stopped: {e:#}");
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// Windows has no console for this binary: the log goes to a size-capped file in the data
/// directory. Elsewhere it goes to stderr (the service manager or the terminal collects it).
fn init_logging(cli: &Cli) {
    let mut builder = env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or(DEFAULT_LOG_FILTER),
    );
    if cfg!(windows) || (!cli.foreground && !std::io::IsTerminal::is_terminal(&std::io::stderr())) {
        let dir = data_dir_with_env(&|k| std::env::var(k).ok());
        if let Ok(file) = CappedLog::open(&dir.join("collector.log"), LOG_CAP_BYTES) {
            builder.target(env_logger::Target::Pipe(Box::new(file)));
        }
    }
    builder.init();
}
