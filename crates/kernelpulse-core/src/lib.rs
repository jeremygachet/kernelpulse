//! KernelPulse core: sampling, history, retention, analysis, IPC and identification.
//!
//! No GUI and no async runtime in this crate. It is the only crate that may contain `unsafe`
//! code, and only inside [`platform`].

#![deny(unsafe_code)]

pub mod access;
pub mod actions;
pub mod analyzer;
pub mod config;
pub mod diag;
pub mod gpu_usage;
pub mod history;
pub mod identity;
pub mod insights;
pub mod ipc;
pub mod jobs;
pub mod lang;
pub mod model;
#[allow(unsafe_code)]
pub mod platform;
pub mod redact;
pub mod retention;
pub mod sampler;
pub mod text;
