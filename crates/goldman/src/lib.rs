//! goldman: personal finance on a home server.
//!
//! The binary in `main.rs` is a thin shell over [`cli::run`].

pub mod cli;
pub mod client;
pub mod config;
pub mod doctor;
pub mod domain;
pub mod error;
pub mod logging;
pub mod mdns;
pub mod protocol;
pub mod secrets;
pub mod server;
pub mod services;
pub mod storage;
pub mod sync;
pub mod system;
#[cfg(feature = "ui")]
pub mod ui;

pub use error::{Error, Result};

/// The version of the HTTP API. A client refuses a server whose major version differs.
pub const API_VERSION: u32 = 2;
