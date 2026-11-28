use std::time::Duration;

use anyhow::{Context as _, anyhow};

use crate::error::{Error, Refusal, Result};
use crate::output;
use crate::run::Run;
use crate::update::{self, RUNNING, Release, ReleaseFault, Swap};

const LOOKUP: Duration = Duration::from_secs(15);
const DOWNLOAD: Duration = Duration::from_secs(300);

pub fn run(run: &Run) -> Result<()> {
    let exe = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .context("find this executable")?;
    if !update::replaceable(&exe) {
        return Err(Refusal::new(
            "this copy belongs to a package manager or sits where it cannot be written; update it the way it was installed",
        )
        .at(exe.display())
        .into());
    }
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
