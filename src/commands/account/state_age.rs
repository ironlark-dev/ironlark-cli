use clap::Args;

use crate::commands::caller::Caller;
use crate::commands::verdict::Act;
use crate::error::{Refusal, Result};
use crate::platform::Platform;
use crate::run::Run;

const STATEMENT: &str = "this records on your account that you, its holder, are an adult; the tool has no command to take it back, and it allows no content kind by itself";

/// States once, for the account, that its holder is an adult.
#[derive(Debug, Args)]
pub struct StateAge {
    /// State it without being asked, where nobody can answer.
    #[arg(long)]
    yes: bool,
}

impl StateAge {
    const COMMAND: &str = "ironlark-cli account state-age";

    /// What `unfinished` names.
    const SUBJECT: &str = "account state-age";

    /// The readme repeats this line exactly.
    pub const EXAMPLE: &str = "ironlark-cli account state-age";

    pub fn help() -> String {
        format!(
            "Standard error says what it records and asks for yes: the platform records on the account, for good, that its holder is an adult. It allows no content kind by itself; `ironlark-cli account allow-content-kind adult` needs it first. It needs a signed-in account, and `ironlark-cli account show` says what the account holds.\n\nExample:\n  {}\n\n{}",
            Self::EXAMPLE,
            Act::outcomes(Self::SUBJECT, "stated: adult", "nothing changed")
        )
    }

    pub fn run(&self, run: &Run) -> Result<()> {
        let act = Act {
            subject: Self::SUBJECT,
            refused: "nothing changed",
            find_out: super::FIND_OUT,
        };
        act.close(self.state(run))
    }

    fn state(&self, run: &Run) -> Result<String> {
        let address = run.platform_address()?;
        let session = Caller::session_for(&address, Self::COMMAND)?;
        eprintln!("{STATEMENT}");
        if !self.yes {
            let prompt = run.prompt();
            if let Some(why) = prompt.why_not() {
                return Err(Refusal::new(format!(
                    "no question can be asked here: {why}; to state it without one, run `{} --yes`",
                    Self::COMMAND
                ))
                .into());
            }
            if !prompt.confirm("Record that you are an adult?", false)? {
                return Err(Refusal::new("you answered no; nothing was recorded").into());
            }
        }
        let stated = Platform::new(&address).state_age(&session)?;
        Ok(format!("{}: adult", stated.age_basis))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readme_shows_the_example_the_help_shows() {
        let readme = include_str!("../../../README.md");
        assert!(readme.contains(&format!("\n{}\n", StateAge::EXAMPLE)));
        assert!(StateAge::help().contains(&format!("\n  {}\n", StateAge::EXAMPLE)));
    }
}
