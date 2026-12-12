//! Application icons of the identified programs.
//!
//! An icon is designated by an `icon_key` of [`kernelpulse_core::identity::AppIdentity`]: the
//! path of a PNG file, or `exe:<path>` for the icon of a Windows executable (extracted by the
//! core on demand). Only PNG is decoded: it goes through the image loaders of `egui_extras`,
//! once, in the background; the texture is then kept in a cache. A program without a usable
//! icon (no icon, SVG only, unreadable file) gets the letter badge of the design guide (§6):
//! its initial on a rounded square.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use eframe::egui::load::{ImagePoll, SizeHint, SizedTexture};
use eframe::egui::{
    self, Align2, ColorImage, Context, CornerRadius, FontId, Id, Sense, TextureHandle,
    TextureOptions, Ui, Vec2,
};
use egui_extras::install_image_loaders;
use kernelpulse_core::identity::{self, IconSource};

use super::theme;

/// Prefix of an `icon_key` that designates the icon of an executable.
const EXE_PREFIX: &str = "exe:";

/// Corner radius of an application icon, relative to its size (design guide: 22 %).
const RADIUS_RATIO: f32 = 0.22;

/// What [`show`] drew.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconPaint {
    /// The icon of the program.
    Texture,
    /// The fallback: the initial of the program on a rounded square.
    LetterBadge(char),
}

enum State {
    /// Handed to the image loaders, not decoded yet.
    Pending,
    Ready(TextureHandle),
    /// Not usable (not a PNG, unreadable, undecodable): never tried again.
    Failed,
}

type Cache = Arc<Mutex<HashMap<String, State>>>;

fn cache(ctx: &Context) -> Cache {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_insert_with(Id::unique("kernelpulse.app_icons"), Cache::default)
            .clone()
    })
}

/// The texture of the icon designated by `key`, or `None` when there is none (yet).
///
/// The first calls may return `None` while the PNG is being decoded in the background; the
/// interface is repainted when it is ready. The answer, including a failure, is cached: the
/// file is read once.
pub fn texture(ctx: &Context, key: &str) -> Option<TextureHandle> {
    let cache = cache(ctx);
    let pending = match cache.lock().expect("icon cache").get(key) {
        Some(State::Ready(handle)) => return Some(handle.clone()),
        Some(State::Failed) => return None,
        Some(State::Pending) => true,
        None => false,
    };
    // The lock is not held while reading the file or asking the loaders.
    let next = if pending {
        poll(ctx, key)
    } else {
        start(ctx, key)
    };
    let result = match &next {
        State::Ready(handle) => Some(handle.clone()),
        _ => None,
    };
    cache
        .lock()
        .expect("icon cache")
        .insert(key.to_string(), next);
    result
}

fn bytes_uri(key: &str) -> String {
    format!("bytes://kernelpulse-icon/{key}")
}

/// First look at a key: executable icons are built right away, PNG files are read and handed to
/// the image loaders.
fn start(ctx: &Context, key: &str) -> State {
    let png = match key.strip_prefix(EXE_PREFIX) {
        Some(exe) => match identity::icon(Path::new(exe)) {
            Some(IconSource::Rgba { w, h, data }) if data.len() == w as usize * h as usize * 4 => {
                let image = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &data);
                return State::Ready(ctx.load_texture(key, image, TextureOptions::LINEAR));
            }
            Some(IconSource::PngFile(path)) => path,
            _ => return State::Failed,
        },
        None => Path::new(key).to_path_buf(),
    };
    let is_png = png
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"));
    if !is_png {
        return State::Failed; // SVG and the rest: letter badge
    }
    let Ok(bytes) = std::fs::read(&png) else {
        return State::Failed;
    };
    install_image_loaders(ctx);
    ctx.include_bytes(bytes_uri(key), bytes);
    poll(ctx, key)
}

/// Asks the image loaders whether the PNG is decoded.
fn poll(ctx: &Context, key: &str) -> State {
    let uri = bytes_uri(key);
    match ctx.try_load_image(&uri, SizeHint::default()) {
        Ok(ImagePoll::Ready { image }) => {
            let handle = ctx.load_texture(key, image, TextureOptions::LINEAR);
            // The texture holds the pixels now: let the loaders drop theirs.
            ctx.forget_image(&uri);
            State::Ready(handle)
        }
        Ok(ImagePoll::Pending { .. }) => State::Pending,
        Err(_) => {
            ctx.forget_image(&uri);
            State::Failed
        }
    }
}

/// The character shown in the letter badge: the first letter or digit of the name, in upper
/// case, when the bundled font has a glyph for it; `?` otherwise.
pub fn badge_letter(name: &str) -> char {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .and_then(|c| c.to_uppercase().next())
        // The bundled Inter subset covers Latin and Latin-1.
        .filter(|c| (*c as u32) <= 0xFF)
        .unwrap_or('?')
}

/// Draws the icon of a program in a `size` x `size` square: its texture if it has one, else the
/// letter badge.
pub fn show(ui: &mut Ui, key: Option<&str>, name: &str, size: f32) -> IconPaint {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let radius = CornerRadius::same((size * RADIUS_RATIO).round() as u8);
    if let Some(texture) = key.and_then(|k| texture(ui.ctx(), k)) {
        egui::Image::new(SizedTexture::new(texture.id(), Vec2::splat(size)))
            .corner_radius(radius)
            .paint_at(ui, rect);
        return IconPaint::Texture;
    }
    let tokens = theme::current(ui.ctx());
    let letter = badge_letter(name);
    ui.painter().rect_filled(rect, radius, tokens.accent);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        letter,
        FontId::new(
            (size * 0.5).max(theme::MIN_TEXT_SIZE),
            theme::semibold_family(),
        ),
        tokens.on_accent,
    );
    IconPaint::LetterBadge(letter)
}
