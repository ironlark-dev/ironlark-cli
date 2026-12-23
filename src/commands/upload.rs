use clap::Args;

use super::caller::Caller;
use super::verdict::Act;
use crate::error::{Error, Refusal, Result};
use crate::mods::{ModFolder, ModVersion};
use crate::output::Shown;
use crate::platform::{Code, Credential, Platform, Upload};
use crate::run::Run;

#[derive(Debug, Args)]
pub struct Cancel {
    /// The version to cancel; defaults to the mod in this folder at its `mod.toml` version.
    #[arg(value_name = "MOD_ID@VERSION")]
    mod_version: Option<ModVersion>,
}

impl Cancel {
    /// The readme repeats this line exactly.
    pub const EXAMPLE: &str = "ironlark-cli upload cancel mirren:echo@0.1.2";

    pub fn help() -> String {
        format!(
            "An upload being checked answers `retry <mod_id>@<version>`: run it again once the checks end.\n\nExample:\n  {}\n\nOnce the version is known: {}",
            Self::EXAMPLE,
            Act::outcomes(
                "<mod_id>@<version>",
                "cancelled <mod_id>@<version>, or nothing to cancel for <mod_id>@<version>",
                "refused <mod_id>@<version>"
            )
        )
    }

    /// Ends the open upload of a version: the one named, or the mod in the current folder at its manifest's version.
    pub fn run(&self, run: &Run) -> Result<()> {
        let address = run.platform_address()?;
        let caller = Caller::resolve(&address)?;
        let credential = caller.credential();
        let platform = Platform::new(&address);
        let mod_version = match &self.mod_version {
            Some(named) => named.clone(),
            None => ModFolder::here()?.mod_version(caller.author(&platform)?)?,
        };
        let subject = mod_version.to_string();
        let refused = format!("refused {subject}");
        let act = Act {
            subject: &subject,
            refused: &refused,
            find_out: &format!(
                "run `ironlark-cli upload cancel {subject}` again: `nothing to cancel for {subject}` means it happened"
            ),
        };
        act.close(Self::cancel(&platform, credential, &mod_version))
    }

    fn cancel(
        platform: &Platform<'_>,
        credential: Credential<'_>,
        mod_version: &ModVersion,
    ) -> Result<String> {
        let Some(upload) = platform
            .uploads(credential, mod_version)?
            .into_iter()
            .next()
        else {
            return Ok(format!("nothing to cancel for {mod_version}"));
        };
        match platform.cancel_upload(credential, &upload.id) {
            Ok(_) => Ok(format!("cancelled {mod_version}")),
            Err(Error::Platform(refusal)) if refusal.code() == Some(&Code::UploadStateWrong) => {
                Err(Self::not_open(platform, credential, &upload))
            }
            Err(error) => Err(error),
        }
    }

    /// An upload being checked may still end either way, so a retry may succeed; an ended one never will.
    fn not_open(platform: &Platform<'_>, credential: Credential<'_>, upload: &Upload) -> Error {
        let now = match platform.upload(credential, &upload.id) {
            Ok(now) => now,
            Err(error) => return error,
        };
        let refusal = Refusal::new(format!(
            "the upload is {}; only an open upload can be cancelled",
            Shown(now.state.as_str())
        ));
        if now.state.is_final() {
            refusal.into()
        } else {
            Error::RetryLater(refusal)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readme_shows_the_example_the_help_shows() {
        let readme = include_str!("../../README.md");
        assert!(readme.contains(&format!("\n{}\n", Cancel::EXAMPLE)));
        assert!(Cancel::help().contains(&format!("\n  {}\n", Cancel::EXAMPLE)));
    }
}
