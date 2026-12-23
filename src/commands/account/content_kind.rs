use std::fmt;

use clap::Args;
use ironlark_mod_fetch::ContentKind;

use crate::commands::caller::Caller;
use crate::commands::verdict::Act;
use crate::error::Result;
use crate::output::Shown;
use crate::platform::Platform;
use crate::run::Run;

/// Allows a content kind on the account, so a fetch with the account takes versions that have it.
#[derive(Debug, Args)]
pub struct AllowContentKind {
    /// A content kind the platform names, such as `adult`.
    #[arg(value_name = "KIND")]
    kind: String,
}

/// Blocks a content kind on the account, so a fetch with the account does not take versions that have it.
#[derive(Debug, Args)]
pub struct BlockContentKind {
    /// A content kind the platform names, such as `adult`.
    #[arg(value_name = "KIND")]
    kind: String,
}

impl AllowContentKind {
    /// The readme repeats this line exactly.
    pub const EXAMPLE: &str = "ironlark-cli account allow-content-kind adult";

    pub fn help() -> String {
        format!(
            "A new account allows no content kind. The kind `adult` needs `ironlark-cli account state-age` first. A kind the platform does not know is refused with the kinds it names. It needs a signed-in account.\n\nExample:\n  {}\n\n{}",
            Self::EXAMPLE,
            Act::outcomes(
                &format!("{} <kind>", Change::Allow.subject()),
                "allows <kinds>",
                "nothing changed"
            )
        )
    }

    pub fn run(&self, run: &Run) -> Result<()> {
        Change::Allow.run(run, &self.kind)
    }
}

impl BlockContentKind {
    /// The readme repeats this line exactly.
    pub const EXAMPLE: &str = "ironlark-cli account block-content-kind adult";

    pub fn help() -> String {
        format!(
            "A fetch with the account then does not take a version that has the kind. It needs a signed-in account.\n\nExample:\n  {}\n\n{}",
            Self::EXAMPLE,
            Act::outcomes(
                &format!("{} <kind>", Change::Block.subject()),
                "allows <kinds>",
                "nothing changed"
            )
        )
    }

    pub fn run(&self, run: &Run) -> Result<()> {
        Change::Block.run(run, &self.kind)
    }
}

/// Which of the two account commands changes the content kinds.
#[derive(Debug, Clone, Copy)]
enum Change {
    Allow,
    Block,
}

impl Change {
    const fn command(self) -> &'static str {
        match self {
            Self::Allow => "ironlark-cli account allow-content-kind",
            Self::Block => "ironlark-cli account block-content-kind",
        }
    }

    /// What `unfinished` names, before the kind.
    const fn subject(self) -> &'static str {
        match self {
            Self::Allow => "account allow-content-kind",
            Self::Block => "account block-content-kind",
        }
    }

    fn run(self, run: &Run, kind: &str) -> Result<()> {
        let subject = format!("{} {}", self.subject(), Shown(kind));
        let act = Act {
            subject: &subject,
            refused: "nothing changed",
            find_out: super::FIND_OUT,
        };
        act.close(self.allowed_after(run, &ContentKind::new(kind)))
    }

    fn allowed_after(self, run: &Run, kind: &ContentKind) -> Result<String> {
        let address = run.platform_address()?;
        let session = Caller::session_for(&address, self.command())?;
        let platform = Platform::new(&address);
        let changed = match self {
            Self::Allow => platform.allow_content_kind(&session, kind)?,
            Self::Block => platform.block_content_kind(&session, kind)?,
        };
        Ok(format!(
            "allows {}",
            ContentKindList {
                kinds: &changed.allowed_content_kinds
            }
        ))
    }
}

/// Content kinds as one line: each kind's word, or `no content kind`.
pub struct ContentKindList<'a> {
    pub kinds: &'a [ContentKind],
}

impl fmt::Display for ContentKindList<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some((first, rest)) = self.kinds.split_first() else {
            return f.write_str("no content kind");
        };
        write!(f, "{}", Shown(first.as_str()))?;
        for kind in rest {
            write!(f, ", {}", Shown(kind.as_str()))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readme_shows_the_examples_the_help_shows() {
        let readme = include_str!("../../../README.md");
        for (example, help) in [
            (AllowContentKind::EXAMPLE, AllowContentKind::help()),
            (BlockContentKind::EXAMPLE, BlockContentKind::help()),
        ] {
            assert!(readme.contains(&format!("\n{example}\n")), "{example}");
            assert!(help.contains(&format!("\n  {example}\n")), "{example}");
        }
    }

    #[test]
    fn kinds_read_as_one_line_and_a_kind_this_tool_does_not_know_is_its_word() {
        let kinds = [ContentKind::new("adult"), ContentKind::new("violence")];
        assert_eq!(
            ContentKindList { kinds: &kinds }.to_string(),
            "adult, violence"
        );
        assert_eq!(
            ContentKindList { kinds: &[] }.to_string(),
            "no content kind"
        );
    }
}
