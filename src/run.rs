use std::path::{Path, PathBuf};

use crate::cli::Cli;
use crate::config::{self, Config};
use crate::error::Result;
use crate::logger;
use crate::prompt::Prompt;

pub struct Run {
    config: Config,
    config_source: Option<PathBuf>,
    prompt: Prompt,
}

impl Run {
    pub fn resolve(cli: &Cli) -> Result<Self> {
        let (config, config_source) = config::load(cli.config.as_deref())?;
        logger::init(cli.verbosity, config.logging.filter.as_deref())?;

        tracing::debug!(
            target: logger::target::CLI,
            version = env!("CARGO_PKG_VERSION"),
            source = ?config_source,
            config = ?config,
            "configuration resolved"
        );

        Ok(Self {
            config,
            config_source,
            prompt: Prompt::new(cli.no_input),
        })
    }

    pub const fn prompt(&self) -> &Prompt {
        &self.prompt
    }

    pub fn config_destination(&self) -> Option<PathBuf> {
        self.config_source()
            .map(Path::to_path_buf)
            .or_else(config::default_path)
    }

    pub const fn config(&self) -> &Config {
        &self.config
    }

    pub fn config_source(&self) -> Option<&Path> {
        self.config_source.as_deref()
    }

    pub fn config_place(&self, key: &str) -> String {
        self.config_destination().map_or_else(
            || format!("`{key}` in the configuration"),
            |path| format!("`{key}` in {}", path.display()),
        )
    }
}
