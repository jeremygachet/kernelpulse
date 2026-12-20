//! Embeds the icon and the version information of kernelpulse-collector.exe.
//!
//! No crate for resources: assets/kernelpulse-collector.res is compiled by hand from the .rc next
//! to it (the command is in the .rc) and handed to the linker. Windows MSVC only: other targets
//! carry no resource.

use std::env;
use std::path::PathBuf;

fn main() {
    let manifest = env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let res = PathBuf::from(manifest).join("assets/kernelpulse-collector.res");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", res.display());
    let target = |name| env::var(name).unwrap_or_default();
    if target("CARGO_CFG_TARGET_OS") == "windows" && target("CARGO_CFG_TARGET_ENV") == "msvc" {
        println!("cargo:rustc-link-arg-bins={}", res.display());
    }
}
