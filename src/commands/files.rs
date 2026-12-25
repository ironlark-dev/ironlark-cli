use super::caller::Caller;
use super::publish::hashing::Hashed;
use super::publish::walk::Walked;
use crate::error::Result;
use crate::mods::ModFolder;
use crate::output;
use crate::platform::Platform;
use crate::run::Run;

/// Shows the files a publish of the mod in this folder would send, and the hash of their list.
pub struct Files;

impl Files {
    /// The readme repeats this line exactly.
    pub const EXAMPLE: &str = "ironlark-cli mod files";

    const EXIT_CODES: &str = "Exit codes:
  0  the files are shown
  1  refused for a reason you can act on, named on standard error
  2  the tool failed
  3  the platform could not be reached or failed; a retry may succeed";

    pub fn help() -> String {
        format!(
            "Standard error lists each file a publish would send, with its size and hash; standard output is the hash of the list alone, which a pipeline compares with a published version's. It asks the platform only which kinds of file it accepts, and changes nothing.\n\nExample, in the mod's folder:\n  {}\n\n{}",
            Self::EXAMPLE,
            Self::EXIT_CODES
        )
    }

    /// Reads and hashes the mod's files as a publish does, after asking the platform which kinds it accepts.
    pub fn run(run: &Run) -> Result<()> {
        let folder = ModFolder::here()?;
        let address = run.platform_address()?;
        let caller = Caller::resolve(&address)?;
        let kinds = Platform::new(&address).file_kinds(caller.credential())?;
        let walked = Walked::of(&folder.dir, &kinds)?;
        walked.refuse_oversized(&kinds)?;
        let hashed = Hashed::of(&walked.sent)?;
        hashed.print_listed();
        if let Some(line) = walked.left_out_line() {
            eprintln!("{line}");
        }
        output::line(hashed.list.hash())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readme_shows_the_example_the_help_shows() {
        let readme = include_str!("../../README.md");
        assert!(readme.contains(&format!("```sh\n{}\n```", Files::EXAMPLE)));
        assert!(Files::help().contains(&format!("\n  {}\n", Files::EXAMPLE)));
    }
}
