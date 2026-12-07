use crate::profiles::Profile;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeChoice {
    System,
    Dark,
    Light,
}

impl ThemeChoice {
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub default_profile: Option<Profile>,
    pub show_inspector: bool,
    pub all_ports: bool,
    pub theme: ThemeChoice,
    pub seen_version: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            default_profile: None,
            show_inspector: true,
            all_ports: false,
            theme: ThemeChoice::Dark,
            seen_version: None,
        }
    }
}

pub fn load() -> Config {
    let Some(path) = path() else {
        return Config::default();
    };
    match fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).unwrap_or_else(|err| {
            log::warn!("config {} is invalid: {err}", path.display());
            Config::default()
        }),
        Err(_) => Config::default(),
    }
}

pub fn save(config: &Config) {
    let Some(path) = path() else {
        return;
    };
    if let Some(dir) = path.parent() {
        if let Err(err) = fs::create_dir_all(dir) {
            log::warn!("cannot create {}: {err}", dir.display());
            return;
        }
    }
    match toml::to_string_pretty(config) {
        Ok(text) => {
            if let Err(err) = fs::write(&path, text) {
                log::warn!("cannot write {}: {err}", path.display());
            }
        }
        Err(err) => log::warn!("cannot serialize config: {err}"),
    }
}

fn path() -> Option<PathBuf> {
    #[cfg(windows)]
    let dir = std::env::var_os("APPDATA").map(PathBuf::from)?;
    #[cfg(not(windows))]
    let dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(dir.join("TerminalRust").join("config.toml"))
}
