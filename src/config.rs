//! The Listener's configuration: a TOML file under the XDG configuration
//! directory. It never holds the ARL, so that it can be shared safely.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::deezer::Quality;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// The stream key, for when it cannot be retrieved from Deezer's web
    /// player. Used only if it matches the expected fingerprint.
    pub decryption_key: Option<String>,
    /// The best quality to play Tracks in: `flac` (the default), `mp3_320`
    /// or `mp3_128`.
    #[serde(default)]
    pub max_quality: Quality,
}

pub struct ConfigFile {
    path: PathBuf,
}

#[derive(Debug)]
pub enum ConfigError {
    Unreadable(io::Error),
    Invalid(toml::de::Error),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(error) => write!(formatter, "it cannot be read: {error}"),
            Self::Invalid(error) => write!(formatter, "it is not valid: {error}"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl ConfigFile {
    pub fn default_location() -> io::Result<Self> {
        // The XDG specification says to ignore a relative path.
        let config_home = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "neither XDG_CONFIG_HOME nor HOME is set",
                )
            })?;
        Ok(Self::in_config_home(&config_home))
    }

    pub fn in_config_home(config_home: &Path) -> Self {
        Self {
            path: config_home.join("odn").join("config.toml"),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The configuration, or the defaults when there is no file.
    pub fn load(&self) -> Result<Config, ConfigError> {
        match std::fs::read_to_string(&self.path) {
            Ok(text) => toml::from_str(&text).map_err(ConfigError::Invalid),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Config::default()),
            Err(error) => Err(ConfigError::Unreadable(error)),
        }
    }
}
