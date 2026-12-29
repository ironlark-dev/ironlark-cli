use toml_edit::{DocumentMut, Item};

use crate::config::Config;
use crate::error::Result;
use crate::output;
use crate::run::Run;

pub fn show(run: &Run) -> Result<()> {
    let config = run.config();
    let in_use = Config {
        platform: Some(config.platform_in_use().to_string()),
        ..config.clone()
    };
    let rendered = toml::to_string_pretty(&in_use)
        .map_err(|error| anyhow::Error::new(error).context("render the configuration as TOML"))?;
    let mut document = rendered.parse::<DocumentMut>().map_err(|error| {
        anyhow::Error::new(error).context("read back the configuration rendered as TOML")
    })?;
    if config.platform.is_none()
        && let Some(platform) = document.get_mut("platform").and_then(Item::as_value_mut)
    {
        platform.decor_mut().set_suffix(" # built in");
    }
    let source = run.config_source().map_or_else(
        || "# no configuration file; defaults and the environment only".to_string(),
        |path| format!("# {}", path.display()),
    );
    output::bytes(format!("{source}\n{document}").as_bytes())
}
