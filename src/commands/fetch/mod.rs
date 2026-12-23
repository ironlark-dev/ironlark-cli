mod printing;

use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::time::Duration;

use clap::Args;
use ironlark_mod_fetch::{
    Cache, Calls, ContentFolder, FetchOptions, Fetcher, ItemCode, LayFile, PlaceOutcome, Stop,
    Wanted,
};

pub use self::printing::Printer;
use super::cache::CacheRoot;
use super::caller::Caller;
use crate::error::{Refusal, Result};
use crate::output::Shown;
use crate::platform::{FetchRoutes, Platform, StoreReader};
use crate::run::Run;

const FILES_AT_ONCE: NonZeroUsize = match NonZeroUsize::new(8) {
    Some(count) => count,
    None => NonZeroUsize::MIN,
};
const PROGRESS_EVERY: Duration = Duration::from_secs(1);

#[derive(Debug, Args)]
pub struct Fetch {
    /// Each mod to fetch: `<author>:<name>` for the version the platform takes, or `<author>:<name>@<version>`.
    #[arg(value_name = "ID", required = true)]
    ids: Vec<String>,

    /// The content folder to place the mods into, the one the game is started with `--content` on.
    #[arg(long, value_name = "FOLDER", value_hint = clap::ValueHint::DirPath)]
    content: PathBuf,
}

impl Fetch {
    /// The readme repeats this line exactly.
    pub const EXAMPLE: &str = "ironlark-cli mod fetch ironlark:freeroam ironlark:badgrass ironlark:std ironlark:action-adventure mirren:echo --content /srv/content";

    const OUTCOMES: &str = "The folder replaces the install's whole content: fetch every mod a session needs into it, and each need the tool names.

Standard output is one line: `<n> mods in place (<k> placed now)`, or `nothing placed`. The versions taken are in placed-mods.toml in the folder.

Exit codes:
  0  every wanted mod is in place
  1  refused: a mod is unavailable or rated above what the account allows, a folder no fetch placed, an id the tool refuses, a link in the folder, a record it cannot read
  2  the tool failed
  3  a limit was reached, the platform or the store could not be reached, failed or sent bytes that do not match their name, or a mod was left half placed or its folder is in use; run it again";

    pub fn help() -> String {
        format!("Example:\n  {}\n\n{}", Self::EXAMPLE, Self::OUTCOMES)
    }

    pub fn run(&self, run: &Run) -> Result<()> {
        let wanted = self.wanted()?;
        let address = run.platform_address()?;
        let caller = Caller::resolve(&address)?;
        let platform = Platform::new(&address);
        let printer = Printer::fetching_into(&self.content);
        let cache = Cache::open(CacheRoot::of_this_user()?.path()).map_err(Printer::told)?;
        let folder = ContentFolder::open(&self.content, &cache, &printer).map_err(Printer::told)?;
        let routes = FetchRoutes {
            platform: &platform,
            credential: caller.credential(),
        };
        let reader = StoreReader::new();
        let calls = Calls {
            platform: &routes,
            reader: &reader,
            events: &printer,
        };
        let fetcher = cache.fetcher(
            calls,
            FetchOptions {
                files_at_once: FILES_AT_ONCE,
                progress_every: PROGRESS_EVERY,
            },
        );
        let outcome = Self::fetch(&fetcher, &folder, &wanted, &printer);
        printer.verdict(&outcome)?;
        outcome.map(drop)
    }

    /// Plans for the folder, counts the wanted mods it already holds, fetches to the cache and places.
    fn fetch(
        fetcher: &Fetcher<'_>,
        folder: &ContentFolder,
        wanted: &[Wanted],
        printer: &Printer,
    ) -> Result<PlaceOutcome> {
        let plan = fetcher
            .plan_into(folder, wanted)
            .map_err(|error| printer.error_of(error))?;
        let already = plan
            .items()
            .iter()
            .filter(|item| match &item.code {
                ItemCode::Ready(ready) => folder.placed().iter().any(|placed| {
                    placed.mod_id == item.wanted.mod_id && placed.version == ready.version
                }),
                ItemCode::Unavailable
                | ItemCode::ContentKindNotAllowed { .. }
                | ItemCode::Other(_) => false,
            })
            .count();
        printer.already_in_place(already as u64);
        plan.fetch_to_cache(&Stop::new())
            .map_err(|error| printer.error_of(error))?;
        plan.place_into(folder, LayFile::Copy, &Stop::new())
            .map_err(|error| printer.error_of(error))
    }

    /// Every id read into structure before any call, each with its author; a mod asked twice is the crate's refusal.
    fn wanted(&self) -> Result<Vec<Wanted>> {
        self.ids
            .iter()
            .map(|id| {
                if !id.contains(':') {
                    return Err(Refusal::new("an id names its author: <author>:<name>")
                        .at(Shown(id))
                        .into());
                }
                Wanted::parse(id).map_err(Printer::told)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_readme_shows_the_example_the_help_shows() {
        let readme = include_str!("../../../README.md");
        assert!(readme.contains(&format!("```sh\n{}\n```", Fetch::EXAMPLE)));
        assert!(Fetch::help().contains(&format!("\n  {}\n", Fetch::EXAMPLE)));
    }
}
