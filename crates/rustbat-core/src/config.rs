use std::{collections::BTreeMap, fs, path::Path};

use serde::{Deserialize, Serialize};

use crate::{Result, error::io_error};

/// User preferences persisted as TOML. Defaults keep first launch predictable.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AppConfig {
    pub theme: ThemePreference,
    pub remember_window_size: bool,
    pub restore_last_session: bool,
    pub recent_files_limit: usize,
    pub reduce_motion: bool,
    pub default_zoom_pct: u32,
    pub autosave_interval_secs: u64,
    pub memory_budget_mb: u64,
    pub show_status_bar: bool,
    pub hardware_accel: bool,
    pub language: String,
    pub density: DensityPreference,
    pub custom_shortcuts: BTreeMap<String, String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            remember_window_size: true,
            restore_last_session: true,
            recent_files_limit: 20,
            reduce_motion: false,
            default_zoom_pct: 100,
            autosave_interval_secs: 30,
            memory_budget_mb: 512,
            show_status_bar: true,
            hardware_accel: true,
            language: "en".into(),
            density: DensityPreference::Comfortable,
            custom_shortcuts: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
    Oled,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DensityPreference {
    #[default]
    Comfortable,
    Compact,
}

impl AppConfig {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let source = fs::read_to_string(path).map_err(|e| io_error(path, e))?;
        toml::from_str(&source).map_err(|e| crate::Error::Config(e.to_string()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let text =
            toml::to_string_pretty(self).map_err(|e| crate::Error::Serialization(e.to_string()))?;
        crate::atomic_file::write_validated(path, text.as_bytes(), |temp| {
            let parsed = Self::load(temp)?;
            if parsed != *self {
                return Err(crate::Error::Config(
                    "configuration validation did not match the saved values".into(),
                ));
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_minimal_configs_load_and_round_trip_with_defaults() {
        let old_toml = "theme = 'dark'\n";
        let config = toml::from_str::<AppConfig>(old_toml).unwrap();
        let text = toml::to_string(&config).unwrap();
        assert_eq!(toml::from_str::<AppConfig>(&text).unwrap(), config);
        assert_eq!(config.default_zoom_pct, 100);
        assert_eq!(config.density, DensityPreference::Comfortable);
    }
}
