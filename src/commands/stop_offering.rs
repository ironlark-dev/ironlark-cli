use clap::Args;

use super::offering::OfferingCommand;
use crate::error::Result;
use crate::run::Run;

#[derive(Debug, Args)]
pub struct StopOffering {
    /// The version to stop offering: `<author>:<name>@<version>`.
    #[arg(value_name = "MOD_ID@VERSION")]
    id: String,
}

impl StopOffering {
    /// The readme repeats this line exactly.
    pub const EXAMPLE: &str = "ironlark-cli mod stop-offering mirren:echo@0.1.2";

    pub fn help() -> String {
        format!(
            "A fetch without a number no longer takes the version; a fetch that names it still does. Standard error says which version a fetch without a number now takes.\n\nExample:\n  {}\n\n{}",
            Self::EXAMPLE,
            OfferingCommand::STOP_OFFERING.outcomes()
        )
    }

    pub fn run(&self, run: &Run) -> Result<()> {
        OfferingCommand::STOP_OFFERING.run(run, &self.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readme_shows_the_example_the_help_shows() {
        let readme = include_str!("../../README.md");
        assert!(readme.contains(&format!("\n{}\n", StopOffering::EXAMPLE)));
        assert!(StopOffering::help().contains(&format!("\n  {}\n", StopOffering::EXAMPLE)));
    }
}
