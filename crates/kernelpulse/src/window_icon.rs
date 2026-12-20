//! The logo shown by the title bar and the taskbar (H13). The executable's own icon is a
//! Windows resource, see `build.rs`.

use eframe::egui::IconData;

/// 256 px logo, drawn by `scripts/generate-icons.py`.
static LOGO_PNG: &[u8] = include_bytes!("../assets/icon-256.png");

/// The embedded logo, decoded. `None` when it cannot be: the window then keeps the system's
/// icon, which is no reason to refuse to start.
pub fn window_icon() -> Option<IconData> {
    decode(LOGO_PNG)
}

/// Decodes a PNG into an egui icon; `None` (logged) when it is not a PNG.
pub fn decode(png: &[u8]) -> Option<IconData> {
    match image::load_from_memory_with_format(png, image::ImageFormat::Png) {
        Ok(image) => {
            let rgba = image.into_rgba8();
            let (width, height) = rgba.dimensions();
            Some(IconData {
                rgba: rgba.into_raw(),
                width,
                height,
            })
        }
        Err(error) => {
            log::debug!("the window icon cannot be decoded: {error}");
            None
        }
    }
}
