use clap::Args;

use super::offering::OfferingCommand;
use crate::error::Result;
use crate::run::Run;

#[derive(Debug, Args)]
pub struct Offer {
    /// The version to offer again: `<author>:<name>@<version>`.
    #[arg(value_name = "MOD_ID@VERSION")]
    id: String,
}

impl Offer {
    /// The readme repeats this line exactly.
    pub const EXAMPLE: &str = "ironlark-cli mod offer mirren:echo@0.1.2";

    pub fn help() -> String {
        format!(
            "A fetch without a number may take an offered version again; standard error says which version it now takes.\n\nExample:\n  {}\n\n{}",
            Self::EXAMPLE,
            OfferingCommand::OFFER.outcomes()
        )
    }

    pub fn run(&self, run: &Run) -> Result<()> {
        OfferingCommand::OFFER.run(run, &self.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readme_shows_the_example_the_help_shows() {
        let readme = include_str!("../../README.md");
        assert!(readme.contains(&format!("\n{}\n", Offer::EXAMPLE)));
        assert!(Offer::help().contains(&format!("\n  {}\n", Offer::EXAMPLE)));
    }
}
