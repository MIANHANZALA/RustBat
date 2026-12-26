//! Shared application primitives for RustBat.
//!
//! This crate owns configuration, local paths, error reporting, operation
//! progress/cancellation, and durable file replacement. It contains no UI or
//! platform-specific application policy.

pub mod atomic_file;
pub mod config;
pub mod error;
pub mod logging;
pub mod panic;
pub mod paths;
pub mod progress;

pub use error::{Error, Result};
