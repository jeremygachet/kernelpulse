//! KernelPulse: graphical process manager for Windows and Linux.

#![cfg_attr(windows, windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use std::process::ExitCode;

use kernelpulse::cli::{self, Parsed};
use kernelpulse::ui;
use kernelpulse::window_icon;
use kernelpulse_ai::keys::KeyringStore;
use kernelpulse_core::platform::console::attach_parent_console;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        // Windows: no console in this build; output is for the terminal that ran the command.
        attach_parent_console();
    }
    match cli::parse(&args) {
        Ok(Parsed::Run) => {}
        Ok(Parsed::DeleteApiKeys) => {
            return match cli::delete_api_keys(&KeyringStore) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            };
        }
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
    }
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> eframe::Result<()> {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("warn,kernelpulse=info"),
    )
    .init();

    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("KernelPulse")
        .with_inner_size([1360.0, 860.0])
        .with_min_inner_size([900.0, 560.0]);
    if let Some(icon) = window_icon::window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        // Explicit, so that the renderer does not depend on which `eframe` features other
        // crates of the build happen to enable (the tests enable wgpu).
        renderer: renderer(),
        ..Default::default()
    };
    eframe::run_native(
        "KernelPulse",
        options,
        Box::new(|cc| Ok(Box::new(ui::App::new(cc)))),
    )
}

/// The rendering engine chosen by the `renderer-*` features of this crate (glow wins when both
/// are on).
fn renderer() -> eframe::Renderer {
    #[cfg(feature = "renderer-glow")]
    {
        eframe::Renderer::Glow
    }
    #[cfg(all(feature = "renderer-wgpu", not(feature = "renderer-glow")))]
    {
        eframe::Renderer::Wgpu
    }
}
