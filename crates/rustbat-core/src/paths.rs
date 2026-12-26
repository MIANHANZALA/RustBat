use std::{env, fs, path::PathBuf};

use crate::{Result, error::io_error};

/// Per-user RustBat directories, resolved without external platform services.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppPaths {
    pub root: PathBuf,
    pub config_file: PathBuf,
    pub database_file: PathBuf,
    pub logs_dir: PathBuf,
    pub cache_dir: PathBuf,
}

impl AppPaths {
    pub fn discover() -> Result<Self> {
        let root = if cfg!(windows) {
            env::var_os("APPDATA").map(PathBuf::from).or_else(|| {
                env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("AppData").join("Roaming"))
            })
        } else if cfg!(target_os = "macos") {
            env::var_os("HOME")
                .map(|p| PathBuf::from(p).join("Library").join("Application Support"))
        } else {
            env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
        }
        .ok_or_else(|| {
            crate::Error::Config("could not locate the per-user application data directory".into())
        })?
        .join("RustBat");
        Ok(Self::from_root(root))
    }

    pub fn from_root(root: PathBuf) -> Self {
        Self {
            config_file: root.join("config.toml"),
            database_file: root.join("library.redb"),
            logs_dir: root.join("logs"),
            cache_dir: root.join("cache"),
            root,
        }
    }

    pub fn create_user_dirs(&self) -> Result<()> {
        for path in [&self.root, &self.logs_dir, &self.cache_dir] {
            fs::create_dir_all(path).map_err(|e| io_error(path, e))?;
        }
        Ok(())
    }
}
