# Dependency review journal

Every entry of `[workspace.dependencies]` in the root `Cargo.toml` has one row below. `cargo xtask check` (step 9) fails when a declared dependency is missing from the table, and when `Cargo.lock` is not tracked by git.

How to read it: the version is the one locked in `Cargo.lock`; the licence is the one reported by `cargo metadata` (the exceptions allowed by `deny.toml` apply on top); the release date comes from crates.io. The `unsafe` column records what is known from the crate's documentation and reputation, it is not a line-by-line audit. `cargo deny` and `cargo audit` cover licences and advisories.

**Adding a dependency:** add its row in the same change, with a one-line justification, then run `cargo xtask check`.

| Crate | Version | Purpose | Licence | Last release | Known `unsafe` | Decision |
|---|---|---|---|---|---|---|
| kernelpulse-core | path | Core library: collection model, storage, platform layer | Apache-2.0 | internal | only in `platform` (by rule) | Internal |
| kernelpulse-ai | path | AI analysis client library | Apache-2.0 | internal | none (forbidden) | Internal |
| kernelpulse-collector | path | Background collector session | Apache-2.0 | internal | none (forbidden) | Internal |
| eframe | 0.38.0 | Application framework (window, event loop, persistence) | MIT OR Apache-2.0 | 2026-12-01 | yes (windowing and GPU glue) | Keep |
| winit | 0.30.13 | Windowing, enabled for the Linux client-side title bar | Apache-2.0 | 2026-03-02 | yes (platform FFI) | Keep |
| egui_extras | 0.38.0 | Tables and image loaders for egui | MIT OR Apache-2.0 | 2026-12-01 | none known | Keep |
| image | 0.25.10 | PNG decoding for icons | MIT OR Apache-2.0 | 2026-03-10 | limited (pixel buffers) | Keep |
| egui_plot | 0.39.0 | Charts | MIT OR Apache-2.0 | 2026-12-01 | none known | Keep |
| egui-phosphor | 0.15.0 | Icon font | MIT OR Apache-2.0 | 2026-12-03 | none known | Keep |
| phf | 0.14.0 | Compile-time perfect hash maps (static tables) | MIT | 2026-06-21 | none known | Keep |
| sys-locale | 0.3.2 | Detects the system language for the bilingual UI | MIT OR Apache-2.0 | 2024-11-01 | yes (OS API calls) | Keep |
| sysinfo | 0.40.5 | Process and system metrics collection | MIT | 2026-11-30 | yes (OS API calls) | Keep |
| rusqlite | 0.43.0 | SQLite storage (bundled library) | MIT | 2026-11-15 | yes (FFI to bundled SQLite) | Keep |
| directories | 6.0.0 | Per-user data and config directories | MIT OR Apache-2.0 | 2025-01-12 | none known | Keep |
| jiff | 1.1.0 | Local time zone and timestamp formatting (replaces the unmaintained chrono, RUSTSEC-2026-0543; already in the tree through env_logger; its Windows-only IANA database crates jiff-tzdb and jiff-tzdb-platform come with it) | Unlicense OR MIT | 2026-12-02 | limited | Keep |
| serde | 1.0.229 | Serialization framework | MIT OR Apache-2.0 | 2026-07-18 | limited | Keep |
| serde_json | 1.0.157 | JSON for settings and AI exchanges | MIT OR Apache-2.0 | 2026-12-07 | limited | Keep |
| postcard | 1.2.0 | Compact binary format for collector IPC | MIT OR Apache-2.0 | 2026-11-21 | none known | Keep |
| anyhow | 1.0.105 | Application error handling | MIT OR Apache-2.0 | 2026-11-23 | limited | Keep |
| thiserror | 2.0.21 | Typed library errors | MIT OR Apache-2.0 | 2026-09-23 | none known | Keep |
| log | 0.4.35 | Logging facade | MIT OR Apache-2.0 | 2026-10-30 | limited | Keep |
| env_logger | 0.11.12 | Logging backend | MIT OR Apache-2.0 | 2026-11-20 | none known | Keep |
| ureq | 3.6.0 | Synchronous HTTPS client for AI providers (rustls, no async runtime) | MIT OR Apache-2.0 | 2026-12-05 | limited | Keep |
| keyring | 4.2.0 | API keys in the OS secret store | MIT OR Apache-2.0 | 2026-08-29 | yes (OS store bindings) | Keep |
| interprocess | 2.4.11 | Local IPC between GUI and collector | 0BSD OR Apache-2.0 | 2026-11-30 | yes (OS IPC primitives) | Keep |
| sha2 | 0.11.3 | SHA-256 hashing (identity of binaries, release checksums) | MIT OR Apache-2.0 | 2026-11-30 | yes (CPU intrinsics) | Keep |
| notify-rust | 4.19.0 | Desktop notifications from the collector | MIT OR Apache-2.0 | 2026-11-08 | limited | Keep |
| auto-launch | 0.6.1 | Autostart at login | MIT | 2026-12-04 | limited | Keep |
| libc | 0.2.191 | Linux platform bindings | MIT OR Apache-2.0 | 2026-10-16 | yes (raw FFI declarations) | Keep |
| windows-sys | 0.61.2 | Windows platform bindings | MIT OR Apache-2.0 | 2025-10-06 | yes (raw FFI declarations) | Keep |
| walkdir | 2.5.1 | Directory traversal (xtask) | Unlicense/MIT | 2026-11-21 | none known | Keep |
| regex | 1.13.2 | Pattern matching (xtask) | MIT OR Apache-2.0 | 2026-11-18 | limited | Keep |
| egui_kittest | 0.38.0 | GUI tests and snapshots (dev only) | MIT OR Apache-2.0 | 2026-12-01 | none known | Keep |
| proptest | 1.12.0 | Property-based tests (dev only) | MIT OR Apache-2.0 | 2026-10-10 | none known | Keep |
| tempfile | 3.27.0 | Temporary directories for tests and xtask | MIT OR Apache-2.0 | 2026-03-11 | limited | Keep |
