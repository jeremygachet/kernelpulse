//! KernelPulse: graphical process manager for Windows and Linux.
//!
//! The crate is a library plus a thin binary so that integration tests can drive the GUI.

#![forbid(unsafe_code)]

pub mod cli;
pub mod i18n;
pub mod ui;
pub mod window_icon;
