use crate::error::Result;
use crate::run::Run;

pub fn show(run: &Run) -> Result<()> {
    let rendered = toml::to_string_pretty(run.config())
        .map_err(|error| anyhow::Error::new(error).context("render the configuration as TOML"))?;

    match run.config_source() {
        Some(path) => println!("# {}", path.display()),
        None => println!("# no configuration file; defaults and the environment only"),
    }
    print!("{rendered}");

    Ok(())
}
