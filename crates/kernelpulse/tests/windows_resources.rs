//! The icon files and the Windows resources that put the logo on both executables (H13).

use std::path::{Path, PathBuf};

fn crate_dir(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates folder")
        .join(name)
}

fn u16_at(bytes: &[u8], at: usize) -> usize {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap()) as usize
}

fn u32_at(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

#[test]
fn the_ico_holds_every_size_of_the_logo() {
    let ico = std::fs::read(crate_dir("kernelpulse").join("assets/kernelpulse.ico"))
        .expect("assets/kernelpulse.ico");
    assert_eq!((u16_at(&ico, 0), u16_at(&ico, 2)), (0, 1), "an icon file");
    let count = u16_at(&ico, 4);
    let mut sizes = Vec::new();
    for entry in 0..count {
        let at = 6 + 16 * entry;
        let size = if ico[at] == 0 { 256 } else { ico[at] as usize };
        let (length, offset) = (u32_at(&ico, at + 8), u32_at(&ico, at + 12));
        assert_eq!(ico[at], ico[at + 1], "square");
        assert_eq!(u16_at(&ico, at + 6), 32, "32 bits per pixel");
        let data = ico
            .get(offset..offset + length)
            .expect("the image is inside the file");
        if size >= 48 {
            assert_eq!(
                &data[..8],
                b"\x89PNG\r\n\x1a\n",
                "{size} px is PNG-compressed"
            );
            assert_eq!(
                u32::from_be_bytes(data[16..20].try_into().unwrap()) as usize,
                size
            );
        } else {
            assert_eq!(u32_at(data, 0), 40, "{size} px is a BMP with its header");
            assert_eq!(u32_at(data, 4), size);
        }
        sizes.push(size);
    }
    assert_eq!(sizes, [16, 24, 32, 48, 64, 128, 256]);
}

/// Type of each resource of a compiled `.res` (RT_ICON = 3, RT_GROUP_ICON = 14, RT_VERSION = 16).
fn resource_types(res: &[u8]) -> Vec<usize> {
    let mut types = Vec::new();
    let mut at = 0;
    while at < res.len() {
        let (data_size, header_size) = (u32_at(res, at), u32_at(res, at + 4));
        // The type is an ordinal (0xFFFF, id) for every resource of ours.
        assert_eq!(u16_at(res, at + 8), 0xFFFF, "ordinal type");
        types.push(u16_at(res, at + 10));
        at += (header_size + data_size).next_multiple_of(4);
    }
    types
}

#[test]
fn both_programs_embed_the_icon_and_the_version_of_the_workspace() {
    for (krate, res) in [
        ("kernelpulse", "kernelpulse.res"),
        ("kernelpulse-collector", "kernelpulse-collector.res"),
    ] {
        let bytes = std::fs::read(crate_dir(krate).join("assets").join(res)).expect(res);
        let types = resource_types(&bytes);
        // The empty resource that opens every .res, 7 icons, their group, the version.
        assert_eq!(types.iter().filter(|t| **t == 3).count(), 7, "{res}: icons");
        assert_eq!(
            types.iter().filter(|t| **t == 14).count(),
            1,
            "{res}: icon group"
        );
        assert_eq!(
            types.iter().filter(|t| **t == 16).count(),
            1,
            "{res}: version info"
        );
        let utf16 =
            |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        let contains = |needle: Vec<u8>| bytes.windows(needle.len()).any(|w| w == needle);
        assert!(
            contains(utf16(env!("CARGO_PKG_VERSION"))),
            "{res} carries the version, rebuild it"
        );
        assert!(contains(utf16("ProductName")) && contains(utf16("KernelPulse")));
    }
}

#[test]
fn the_build_scripts_link_the_resources_on_windows_msvc_only() {
    for (krate, res) in [
        ("kernelpulse", "kernelpulse.res"),
        ("kernelpulse-collector", "kernelpulse-collector.res"),
    ] {
        let script = std::fs::read_to_string(crate_dir(krate).join("build.rs")).expect("build.rs");
        assert!(
            script.contains(&format!("assets/{res}")),
            "{krate} names its .res"
        );
        assert!(
            script.contains("rustc-link-arg-bins"),
            "{krate} links it into the binaries"
        );
        assert!(script.contains("CARGO_CFG_TARGET_OS") && script.contains("\"windows\""));
        assert!(script.contains("CARGO_CFG_TARGET_ENV") && script.contains("\"msvc\""));
        assert!(script.contains("rerun-if-changed"));
    }
}
