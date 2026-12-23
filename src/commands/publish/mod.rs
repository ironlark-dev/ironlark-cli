pub(super) mod hashing;
mod printing;
mod publication;
mod send_body;
mod sending;
mod waiting;
pub(super) mod walk;

use clap::Args;

use self::publication::Publication;
use super::caller::Caller;
use super::verdict::Act;
use crate::error::Result;
use crate::mods::ModFolder;
use crate::platform::Platform;
use crate::run::Run;

#[derive(Debug, Args)]
pub struct Publish {
    /// A content kind this version has, such as `adult`; give the flag once for each kind.
    #[arg(long = "content-kind", value_name = "KIND")]
    content_kinds: Vec<String>,

    /// A content kind the newest version or an unfinished upload has and this version does not; give the flag once for each kind.
    #[arg(long = "without-content-kind", value_name = "KIND")]
    without_content_kinds: Vec<String>,
}

impl Publish {
    /// The one line a person or a pipeline types in the mod's folder; the readme repeats it exactly.
    pub const EXAMPLE: &str = "ironlark-cli mod publish";

    pub fn help() -> String {
        format!(
            "Example, in the mod's folder:\n  {}\n\nA version with adult content:\n  ironlark-cli mod publish --content-kind adult\n\nWhen the newest version, or an unfinished upload of the mod, has a content kind and this version does not, the platform refuses the publish until this version gives the kind again with `--content-kind`, or says it is gone with `--without-content-kind`.\n\n`ironlark-cli mod files` shows what a publish would send, and sends nothing.\n\nProgress and each reason go to standard error; a refusal by the platform's checks names each reason. A pipeline sets IRONLARK_AUTHOR_TOKEN to a token from `ironlark-cli token create`.\n\nOnce the mod's id and version are read: {}",
            Self::EXAMPLE,
            Act::outcomes(
                "<mod_id>@<version>",
                "accepted <mod_id>@<version>",
                "refused <mod_id>@<version>"
            )
        )
    }

    pub fn run(&self, run: &Run) -> Result<()> {
        let folder = ModFolder::here()?;
        let address = run.platform_address()?;
        let caller = Caller::resolve(&address)?;
        let platform = Platform::new(&address);
        let mod_version = folder.mod_version(caller.author(&platform)?)?;
        let publication = Publication {
            platform: &platform,
            credential: caller.credential(),
            folder: &folder,
            mod_version: &mod_version,
            content_kinds: &self.content_kinds,
            without_content_kinds: &self.without_content_kinds,
        };
        let subject = mod_version.to_string();
        let refused = format!("refused {subject}");
        let act = Act {
            subject: &subject,
            refused: &refused,
            find_out: "run the same command again: it takes up the upload where it stands, and a version already published is refused as taken",
        };
        act.close(
            publication
                .publish()
                .map(|()| format!("accepted {subject}")),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readme_shows_the_example_the_help_shows() {
        let readme = include_str!("../../../README.md");
        assert!(readme.contains(&format!("```sh\n{}\n```", Publish::EXAMPLE)));
        assert!(Publish::help().contains(&format!("\n  {}\n", Publish::EXAMPLE)));
    }
}
