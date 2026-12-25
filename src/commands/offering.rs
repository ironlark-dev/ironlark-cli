use ironlark_mod_fetch::{ModId, Version, Wanted};

use super::caller::Caller;
use super::verdict::Act;
use crate::error::{Error, Refusal, Result};
use crate::output::Shown;
use crate::platform::{ChangedVersion, OfferingAct, Platform, Standing};
use crate::run::Run;

/// The offering acts as commands: their words, and the one run both share.
pub struct OfferingCommand {
    act: OfferingAct,
}

impl OfferingCommand {
    pub const OFFER: Self = Self {
        act: OfferingAct::Offer,
    };
    pub const STOP_OFFERING: Self = Self {
        act: OfferingAct::StopOffering,
    };

    const fn done(&self) -> &'static str {
        match self.act {
            OfferingAct::Offer => "offered",
            OfferingAct::StopOffering => "stopped offering",
        }
    }

    const fn command(&self) -> &'static str {
        match self.act {
            OfferingAct::Offer => "ironlark-cli mod offer",
            OfferingAct::StopOffering => "ironlark-cli mod stop-offering",
        }
    }

    /// Exit codes, each with its line on standard output.
    pub fn outcomes(&self) -> String {
        Act::outcomes(
            "<mod_id>@<version>",
            &format!("{} <mod_id>@<version>", self.done()),
            "nothing changed",
        )
    }

    /// Reads the id, needs the signed-in session, asks the platform once, and prints what a fetch now takes.
    pub fn run(&self, run: &Run, id: &str) -> Result<()> {
        let find_out = format!(
            "run `{} {id}` again: a refusal that it is already so means it happened",
            self.command()
        );
        let act = Act {
            subject: id,
            refused: "nothing changed",
            find_out: &find_out,
        };
        act.close(self.change(run, id))
    }

    fn change(&self, run: &Run, id: &str) -> Result<String> {
        let wanted = Wanted::parse(id).map_err(|_| {
            Error::from(Refusal::new(format!(
                "`{}` is not a version's id: write <author>:<name>@<version>",
                Shown(id)
            )))
        })?;
        let Some(version) = wanted.version else {
            return Err(Refusal::new("name the version: <author:name@version>")
                .at(Shown(id))
                .into());
        };
        let address = run.platform_address()?;
        let session = Caller::session_for(&address, self.command())?;
        let changed = Platform::new(&address).change_offering(
            self.act,
            &session,
            &wanted.mod_id,
            &version,
        )?;
        Self::print_taken(&wanted.mod_id, &version, &changed);
        Ok(format!("{} {}@{version}", self.done(), wanted.mod_id))
    }

    /// Says on standard error what a fetch without a number now takes, and that staff withdrew the version.
    fn print_taken(mod_id: &ModId, version: &Version, changed: &ChangedVersion) {
        match &changed.taken_without_number {
            Some(taken) => eprintln!("a fetch without a number now takes {taken}"),
            None => eprintln!("a fetch without a number now finds no version of {mod_id}"),
        }
        if changed.standing == Standing::Withdrawn {
            eprintln!(
                "{mod_id}@{version} is withdrawn by staff; nobody can fetch it, whatever its offering"
            );
        }
    }
}
