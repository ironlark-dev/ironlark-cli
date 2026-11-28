use std::time::Duration;

use anyhow::{Context as _, anyhow};

use crate::error::{Error, Refusal, Result};
use crate::output;
use crate::run::Run;
use crate::update::{self, Installation, RUNNING, Release, ReleaseFault, Swap};

const LOOKUP: Duration = Duration::from_secs(15);
const DOWNLOAD: Duration = Duration::from_secs(300);

pub const PLACE_HELP: &str = "It replaces only the copy at ~/.local/bin/ironlark-cli, or on Windows at %LOCALAPPDATA%\\Programs\\ironlark-cli\\ironlark-cli.exe, where the install guide puts it. Any other copy, from Homebrew, Scoop, winget, Nix, a system package or a place of your own, is left alone, and the refusal says how to update it.";

pub fn run(run: &Run) -> Result<()> {
    let exe = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .context("find this executable")?;
    match update::judge(&exe) {
        Installation::Ours => {}
        Installation::Managed(manager) => {
            return Err(Refusal::new(manager.to_string()).at(exe.display()).into());
        }
        Installation::Elsewhere => {
            let home = update::home().map_or_else(String::new, |home| home.display().to_string());
            return Err(Refusal::new(format!(
                "self update replaces only the copy at {home}, so nothing another tool installed is overwritten; move this copy there, or replace it by hand"
            ))
            .at(exe.display())
            .into());
        }
    }
    update::fit(&exe).map_err(|unfit| Refusal::new(unfit.to_string()).at(exe.display()))?;
    update::sweep(&exe);

    let release = Release::latest(LOOKUP).map_err(unreachable)?;
    if !release.is_newer_than_running() {
        output::line(format_args!("ironlark-cli {RUNNING} is the newest release"))?;
        return Ok(());
    }
    let version = release.version.to_string();

    let prompt = run.prompt();
    if prompt.is_asking() && !prompt.confirm(&format!("update {RUNNING} to {version}"), true)? {
        return Err(Refusal::new("cancelled; nothing was changed").into());
    }

    let checksums = release.fetch_checksums(LOOKUP).map_err(unreachable)?;
    if !update::lists(&checksums, &release.binary()) {
        return Err(Refusal::new(format!(
            "release {version} has no {}, so there is no build of it for this platform",
            release.binary()
        ))
        .into());
    }
    let binary = release.fetch_binary(DOWNLOAD).map_err(unreachable)?;
    update::verified(&checksums, &release.binary(), &binary).map_err(|fault| {
        Error::Internal(anyhow!(fault).context(format!("refuse {}", release.binary())))
    })?;

    Swap {
        exe: &exe,
        binary: &binary,
        version: &version,
    }
    .run()
    .map_err(|fault| Error::Internal(anyhow!(fault).context("replace this executable")))?;

    output::line(format_args!("ironlark-cli updated to {version}"))?;
    Ok(())
}

fn unreachable(fault: ReleaseFault) -> Error {
    match fault {
        ReleaseFault::Network(_) => {
            Error::Unreachable(anyhow!(fault).context("reach the releases"))
        }
        ReleaseFault::Listing(_) => Error::Internal(anyhow!(fault)),
    }
}
