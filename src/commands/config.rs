use crate::error::Result;
use crate::output;
use crate::run::Run;

pub fn show(run: &Run) -> Result<()> {
    let rendered = toml::to_string_pretty(run.config())
        .map_err(|error| anyhow::Error::new(error).context("render the configuration as TOML"))?;
    let source = run.config_source().map_or_else(
        || "# no configuration file; defaults and the environment only".to_string(),
        |path| format!("# {}", path.display()),
    );
    output::bytes(format!("{source}\n{rendered}").as_bytes())
}
