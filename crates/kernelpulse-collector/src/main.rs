//! Entry point of the windowless collector.

#![cfg_attr(windows, windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use std::process::ExitCode;
use std::time::Duration;

use kernelpulse_collector::autostart::{Autostart, LocationPolicy, startup_warnings};
use kernelpulse_collector::cli::{self, Kind, Parsed};
use kernelpulse_collector::lock::{InstanceLock, LockError, default_lock_dir};
use kernelpulse_collector::panic_log::install_panic_hook;
use kernelpulse_collector::uninstall::{
    Outcome, Uninstaller, delete_keys_with, interface_next_to, own_folders,
};
use kernelpulse_collector::{
    CappedLog, Cli, LOG_CAP_BYTES, RunContext, data_dir_warnings, data_dir_with_env, run, run_once,
};
use kernelpulse_core::config::{Settings, read_with_retries};
use kernelpulse_core::platform::console::attach_parent_console;
use kernelpulse_core::platform::priority::lower_own_priority;
use kernelpulse_core::platform::session_end;
use kernelpulse_core::platform::shutdown::{install_handler, mark_complete};

const DEFAULT_LOG_FILTER: &str = "warn,kernelpulse_collector=info,kernelpulse_core=info";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        // Windows: no console in this build; output is for the terminal that ran the command.
        attach_parent_console();
    }
    let cli = match cli::parse(&args) {
        Ok(Parsed::Run(cli)) => cli,
        Ok(Parsed::Autostart(kind)) => return autostart_command(kind),
        Ok(Parsed::Uninstall { purge_data }) => return uninstall_command(purge_data),
        Ok(Parsed::Help) => {
            print!("{}", cli::usage(cli::system_lang()));
            return ExitCode::SUCCESS;
        }
        Ok(Parsed::Version) => {
            println!("{}", cli::version_line());
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("error: {message}\n\n{}", cli::usage(cli::system_lang()));
            return ExitCode::from(2);
        }
    };
    init_logging(&cli);
    install_panic_hook();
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
        // Starting twice (autostart + manual launch) is not a failure.
        Err(LockError::AlreadyRunning) => {
            log::info!("not starting: another collector instance is already running");
            return ExitCode::SUCCESS;
        }
        // Anything else means that no collector would ever run: say so, and fail.
        Err(e) => {
            log::error!("not starting: {e}");
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    log::info!("collector started (pid {})", std::process::id());
    // The hash of the registered binary is checked once, here, never in the loop.
    let mut warnings = autostart_for_current_exe()
        .map(|a| startup_warnings(&a.verify()))
        .unwrap_or_default();
    warnings.extend(data_dir_warnings(&|k| std::env::var(k).ok()));
    for w in &warnings {
        log::warn!("startup warning: {w}");
    }
    // A file held for a moment (an antivirus at logon) is waited for: its retention decides
    // what is deleted.
    let read = read_with_retries(
        &Settings::read,
        5,
        Duration::from_secs(1),
        &std::thread::sleep,
    );
    if let Some(fault) = &read.fault {
        log::warn!(
            "settings.json cannot be used as it is ({fault}); no history is deleted while its retention is unknown"
        );
    }
    let ctx = RunContext::from_read(read, warnings);
    // Logout, reboot, `kill`, Ctrl+C: end the loop so that the pending rows are written.
    if let Err(e) = install_handler(ctx.shutdown.clone()) {
        log::warn!("cannot watch for stop requests, the history window in memory may be lost: {e}");
    }
    // Windows: a windowless process learns the end of the session through a hidden window.
    if let Err(e) = session_end::watch(ctx.shutdown.clone()) {
        log::warn!("cannot watch for the end of the session, the write buffer may be lost: {e}");
    }
    let result = run(ctx);
    if result.is_ok() {
        log::info!("collector stopped");
    }
    let code = finish(result);
    // The final write is done (`run` flushes the buffer before it returns) and the log is
    // complete: release the handlers that hold the end of the session back.
    mark_complete();
    code
}

fn autostart_for_current_exe() -> Option<Autostart> {
    let config_dir = kernelpulse_core::config::project_dirs()?
        .config_dir()
        .to_path_buf();
    let exe = std::env::current_exe().ok()?;
    Some(Autostart::new(
        config_dir,
        exe,
        LocationPolicy::from_process_env(),
    ))
}

/// `--install-autostart`, `--uninstall-autostart`, `--autostart-status`, `--refresh-autostart`: one action, then exit.
fn autostart_command(kind: Kind) -> ExitCode {
    let Some(autostart) = autostart_for_current_exe() else {
        eprintln!("error: cannot determine the configuration directory or the executable path");
        return ExitCode::FAILURE;
    };
    let result = match kind {
        Kind::InstallAutostart => autostart
            .install()
            .map(|()| println!("autostart installed")),
        Kind::UninstallAutostart => autostart
            .uninstall()
            .map(|()| println!("autostart removed")),
        Kind::RefreshAutostart => autostart.refresh().map(|refreshed| {
            println!(
                "{}",
                if refreshed {
                    "autostart: new hash recorded, switched on or off as before"
                } else {
                    "autostart: not registered for this program, unchanged"
                }
            );
        }),
        _ => {
            let state = if autostart.is_installed() {
                "installed"
            } else {
                "not installed"
            };
            println!("autostart: {state} ({:?})", autostart.verify());
            Ok(())
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `--uninstall [--purge-data]`: one line per step, and a failure when one of them failed.
fn uninstall_command(purge_data: bool) -> ExitCode {
    let (Some(autostart), Ok(exe)) = (autostart_for_current_exe(), std::env::current_exe()) else {
        eprintln!("error: cannot determine the configuration directory or the executable path");
        return ExitCode::FAILURE;
    };
    let steps = Uninstaller {
        autostart,
        folders: own_folders(&|k| std::env::var(k).ok()),
        lock_dir: default_lock_dir(),
        delete_keys: &|| delete_keys_with(&interface_next_to(&exe)),
    }
    .run(purge_data);
    let mut code = ExitCode::SUCCESS;
    for step in &steps {
        println!("{step}");
        if matches!(step.outcome, Outcome::Failed(_)) {
            code = ExitCode::FAILURE;
        }
    }
    code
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
