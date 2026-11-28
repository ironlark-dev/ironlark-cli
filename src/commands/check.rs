use std::path::PathBuf;

use clap::Args;

use super::build::locate;
use crate::error::{Refusal, Result};
use crate::language::Language;
use crate::run::Run;
use crate::{output, protocol};

#[derive(Debug, Args)]
pub struct Check {
    /// The mod to check; defaults to the one the current directory is in.
    #[arg(long, value_name = "DIR")]
    path: Option<PathBuf>,
}

impl Check {
    pub fn run(&self, _run: &Run) -> Result<()> {
        let root = locate(self.path.as_deref())?;
        let language = Language::of(&root)?;
        language.ready(&root)?;

        let compiled = protocol::compile(&root).map_err(|error| Refusal::new(error.to_string()))?;
        let shipped = std::fs::read(protocol::artifact(&root)).ok();
        if compiled != shipped {
            return Err(Refusal::new(format!(
                "{} does not match {}: run `ironlark-cli mod build`",
                protocol::ARTIFACT,
                protocol::SOURCE
            ))
            .at(root.dir.display())
            .into());
        }

        language.check(&root)?;
        output::line(format_args!("{} is ready", root.id))?;
        Ok(())
    }
}
