//! Application icons of the interface (T28): PNG only, cached, letter badge as fallback.

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use eframe::egui;
use kernelpulse::ui::app_icon::{self, IconPaint};

use common::{harness, test_app};

fn write_png(path: &Path) {
    let image = image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 30, 30, 255]));
    image.save(path).expect("write the PNG fixture");
}

/// Calls `texture` until the background decoder has produced it.
fn wait_for_texture(ctx: &egui::Context, key: &str) -> egui::TextureHandle {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(texture) = app_icon::texture(ctx, key) {
            return texture;
        }
        assert!(Instant::now() < deadline, "the icon was never decoded");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn icon_texture_is_cached() {
    let h = harness(test_app(None));
    let ctx = h.ctx.clone();
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("app.png");
    write_png(&png);
    let key = png.to_str().unwrap();

    let first = wait_for_texture(&ctx, key);
    assert_eq!(first.resolution(), [8, 8]);

    // The file is gone: a second call must be served from the cache, with the same texture.
    std::fs::remove_file(&png).unwrap();
    let second = app_icon::texture(&ctx, key).expect("cached texture");
    assert_eq!(first.id(), second.id());
}

#[test]
fn broken_or_missing_png_gives_no_texture() {
    let h = harness(test_app(None));
    let ctx = h.ctx.clone();
    let dir = tempfile::tempdir().unwrap();
    let broken = dir.path().join("broken.png");
    std::fs::write(&broken, b"definitely not a PNG").unwrap();
    for key in [broken.to_str().unwrap(), "/nonexistent/icon.png"] {
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline {
            assert!(app_icon::texture(&ctx, key).is_none(), "{key}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn svg_only_icon_falls_back_to_letter_badge() {
    let h = harness(test_app(None));
    let ctx = h.ctx.clone();
    let dir = tempfile::tempdir().unwrap();
    let svg = dir.path().join("vector.svg");
    std::fs::write(&svg, "<svg xmlns='http://www.w3.org/2000/svg'/>").unwrap();
    let key = svg.to_str().unwrap();

    assert!(
        app_icon::texture(&ctx, key).is_none(),
        "SVG is never decoded"
    );

    let mut painted = None;
    ctx.run_ui(egui::RawInput::default(), |ui| {
        painted = Some(app_icon::show(ui, Some(key), "firefox", 24.0));
    })
    .drop_without_applying_deltas();
    assert_eq!(painted, Some(IconPaint::LetterBadge('F')));
}

#[test]
fn missing_icon_key_falls_back_to_letter_badge() {
    let h = harness(test_app(None));
    let ctx = h.ctx.clone();
    let mut painted = None;
    ctx.run_ui(egui::RawInput::default(), |ui| {
        painted = Some(app_icon::show(ui, None, "éditeur", 24.0));
    })
    .drop_without_applying_deltas();
    assert_eq!(painted, Some(IconPaint::LetterBadge('É')));
}

#[test]
fn badge_letter_is_a_displayable_initial() {
    assert_eq!(app_icon::badge_letter("firefox"), 'F');
    assert_eq!(app_icon::badge_letter("  7-zip"), '7');
    assert_eq!(app_icon::badge_letter("_hidden"), 'H');
    // No glyph in the bundled font: use a neutral character.
    assert_eq!(app_icon::badge_letter("日本語"), '?');
    assert_eq!(app_icon::badge_letter(""), '?');
}
