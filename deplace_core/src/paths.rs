use anyhow::Result;
use std::{env::temp_dir, path::PathBuf, sync::Arc};

use crate::APP_NAME;

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq)]
pub enum PathType {
    Config,
    Settings,
    Keybinds,
    Theme,
    Structure,
    Download,
    Cache,
    Temp,
    Data,
    Log,
}

impl PathType {
    pub fn name(&self) -> &'static str {
        match self {
            PathType::Config => "Config",
            PathType::Settings => "Settings",
            PathType::Keybinds => "Keybinds",
            PathType::Theme => "Theme",
            PathType::Structure => "Structure",
            PathType::Download => "Download",
            PathType::Cache => "Cache",
            PathType::Temp => "Temp",
            PathType::Data => "Data",
            PathType::Log => "Log",
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            PathType::Config => {
                "The configuration directory, containing settings, keybinds and theme"
            }
            PathType::Settings => "The settings file",
            PathType::Keybinds => "The keybinds file",
            PathType::Theme => "The theme file",
            PathType::Structure => "The structure file",
            PathType::Download => "The download directory, where downloaded files are stored",
            PathType::Cache => {
                "The cache directory, containing downloaded files and temporary data"
            }
            PathType::Temp => "The temp directory, containing temporary data",
            PathType::Data => "The data directory, containing user data",
            PathType::Log => "The log directory, containing application logs",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ImportantPaths {
    pub config_dir: Arc<PathBuf>,
    pub settings_file: Arc<PathBuf>,
    pub keybinds_file: Arc<PathBuf>,
    pub theme_file: Arc<PathBuf>,
    pub structure_file: Arc<PathBuf>,

    pub download_dir: Arc<PathBuf>,
    pub cache_dir: Arc<PathBuf>,
    pub temp_dir: Arc<PathBuf>,
    pub data_dir: Arc<PathBuf>,
    pub log_dir: Arc<PathBuf>,
}

impl ImportantPaths {
    pub fn new() -> Result<Self> {
        let config_dir = dirs::config_dir()
            .ok_or(anyhow::anyhow!("Failed to get config dir"))?
            .join(APP_NAME);
        let download_dir =
            dirs::download_dir().ok_or(anyhow::anyhow!("Failed to get download dir"))?;
        let cache_dir = dirs::cache_dir()
            .ok_or(anyhow::anyhow!("Failed to get cache dir"))?
            .join(APP_NAME);
        let temp_dir = temp_dir();
        let data_dir = dirs::data_dir()
            .ok_or(anyhow::anyhow!("Failed to get data dir"))?
            .join(APP_NAME);
        let log_dir = data_dir.join("logs");

        for path in [&config_dir, &download_dir, &cache_dir, &data_dir, &log_dir] {
            if !path.exists() {
                std::fs::create_dir_all(path)?;
            }
        }

        let settings_file = config_dir.join("config.toml");
        let keybinds_file = config_dir.join("keybinds.toml");
        let theme_file = config_dir.join("theme.toml");
        let structure_file = config_dir.join("structure.toml");

        Ok(Self {
            config_dir: Arc::new(config_dir),
            settings_file: Arc::new(settings_file),
            keybinds_file: Arc::new(keybinds_file),
            theme_file: Arc::new(theme_file),
            structure_file: Arc::new(structure_file),

            download_dir: Arc::new(download_dir),
            cache_dir: Arc::new(cache_dir),
            temp_dir: Arc::new(temp_dir),
            data_dir: Arc::new(data_dir),
            log_dir: Arc::new(log_dir),
        })
    }
}
