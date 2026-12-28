use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use std::env;

use serde::{Deserialize, Serialize};
use toml_edit::{DocumentMut, value};

use crate::error::{Refusal, Result};
use crate::files;

const ENV_AUTHOR: &str = "IRONLARK_AUTHOR";
const ENV_LOGGING_FILTER: &str = "IRONLARK_LOGGING__FILTER";

/// The platform that the tool uses when the configuration names none.
pub const BUILT_IN_PLATFORM: &str = "https://api.dev.ironlark.ywa.red";

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub author: Option<String>,

    pub platform: Option<String>,

    pub logging: Logging,

    pub update: Update,
}

impl Config {
    /// The platform address in use: `platform` from the file, else the built-in one.
    pub fn platform_in_use(&self) -> &str {
        self.platform.as_deref().unwrap_or(BUILT_IN_PLATFORM)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Update {
    pub check: bool,
}

impl Default for Update {
    fn default() -> Self {
        Self { check: true }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Logging {
    pub filter: Option<String>,
}

/// Only these two variables are read: the game shares the `IRONLARK_` prefix.
pub fn load(explicit: Option<&Path>) -> Result<(Config, Option<PathBuf>)> {
    let source = match explicit {
        Some(path) if !path.is_file() => {
            return Err(Refusal::new("no configuration file here")
                .at(path.display())
                .into());
        }
        Some(path) => Some(path.to_path_buf()),
        None => default_path().filter(|path| path.is_file()),
    };

    let mut config = match &source {
        Some(path) => read(path)?,
        None => Config::default(),
    };
    if let Some(author) = from_env(ENV_AUTHOR)? {
        config.author = Some(author);
    }
    if let Some(filter) = from_env(ENV_LOGGING_FILTER)? {
        config.logging.filter = Some(filter);
    }

    Ok((config, source))
}

fn read(path: &Path) -> Result<Config> {
    let text = fs::read_to_string(path)
        .map_err(|error| anyhow::Error::new(error).context(format!("read {}", path.display())))?;
    toml::from_str(&text).map_err(|error| {
        Refusal::new(format!("configuration is not usable: {error}"))
            .at(path.display())
            .into()
    })
}

fn from_env(variable: &str) -> Result<Option<String>> {
    match env::var(variable) {
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => {
            Err(Refusal::new("not valid UTF-8").at(variable).into())
        }
    }
}

pub fn set_author(path: &Path, author: &str) -> Result<()> {
    let existing = match fs::read_to_string(path) {
        Ok(existing) => existing,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => {
            return Err(anyhow::Error::new(error)
                .context(format!("read {}", path.display()))
                .into());
        }
    };

    let mut document = existing.parse::<DocumentMut>().map_err(|error| {
        Refusal::new(format!(
            "the configuration is not TOML, so it cannot be added to: {error}"
        ))
        .at(path.display())
    })?;
    document["author"] = value(author);

    files::write_file(path, document.to_string().as_bytes())
}

pub fn default_path() -> Option<PathBuf> {
    dirs::config_dir().map(|dir| dir.join("ironlark").join("config.toml"))
}
