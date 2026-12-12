//! KernelPulse: graphical process manager for Windows and Linux.

#![cfg_attr(windows, windows_subsystem = "windows")]
#![forbid(unsafe_code)]

use kernelpulse::ui;

fn main() -> eframe::Result<()> {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("warn,kernelpulse=info"),
    )
    .init();

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("KernelPulse")
            .with_inner_size([1360.0, 860.0])
            .with_min_inner_size([900.0, 560.0]),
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
