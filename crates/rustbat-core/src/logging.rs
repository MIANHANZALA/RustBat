use std::{fs, path::Path};

use tracing_subscriber::{EnvFilter, fmt, prelude::*};

use crate::{Result, error::io_error};

/// Initialize local structured logging. Returns an error if the log sink cannot be created.
pub fn init(logs_dir: &Path) -> Result<()> {
    fs::create_dir_all(logs_dir).map_err(|e| io_error(logs_dir, e))?;
    let file_path = logs_dir.join("rustbat.log");
    let file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&file_path)
        .map_err(|e| io_error(&file_path, e))?;
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_ansi(false).with_writer(file))
        .try_init()
        .map_err(|e| crate::Error::Config(format!("logging already initialized: {e}")))
}
