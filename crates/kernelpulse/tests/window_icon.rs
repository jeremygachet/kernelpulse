//! The logo that the window and the taskbar show (H13).

use kernelpulse::window_icon;

/// Pixel `(x, y)` of an icon as `[r, g, b, a]`.
fn pixel(icon: &eframe::egui::IconData, x: u32, y: u32) -> [u8; 4] {
    let at = 4 * (y * icon.width + x) as usize;
    icon.rgba[at..at + 4].try_into().expect("four bytes")
}

#[test]
fn the_embedded_logo_is_a_256_px_rgba_image() {
    let icon = window_icon::window_icon().expect("the embedded PNG decodes");
    assert_eq!((icon.width, icon.height), (256, 256));
    assert_eq!(icon.rgba.len(), 256 * 256 * 4);
}

#[test]
fn the_logo_is_a_rounded_ink_square_crossed_by_the_pulse_line() {
    let icon = window_icon::window_icon().expect("the embedded PNG decodes");
    // The rounded corner is transparent, the middle of the top edge is Ink (#0F1419).
    assert_eq!(pixel(&icon, 0, 0)[3], 0);
    assert_eq!(pixel(&icon, 128, 6), [0x0F, 0x14, 0x19, 0xFF]);
    // The flat part of the trace, left of the first spike, is Pulse (#2DD4BF).
    assert_eq!(pixel(&icon, 40, 143), [0x2D, 0xD4, 0xBF, 0xFF]);
    let distinct: std::collections::HashSet<[u8; 4]> = icon
        .rgba
        .chunks_exact(4)
        .map(|p| p.try_into().unwrap())
        .collect();
    assert!(distinct.len() > 2, "antialiased edges, not a flat image");
}

#[test]
fn a_file_that_is_not_a_png_gives_no_icon_instead_of_an_error() {
    assert!(window_icon::decode(b"not a png").is_none());
    assert!(window_icon::decode(&[]).is_none());
}
