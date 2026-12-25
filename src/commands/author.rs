use super::caller::Caller;
use crate::authors::Handle;
use crate::error::{Refusal, Result};
use crate::output::{self, Shown};
use crate::platform::Platform;
use crate::run::Run;

pub fn create(run: &Run, handle: &str) -> Result<()> {
    let handle = Handle::parse(handle)
        .map_err(|error| Refusal::new(error.to_string()).at("the command line"))?;
    let address = run.platform_address()?;
    let session = Caller::session(&address)?;
    let author = Platform::new(&address).create_author(&session, &handle)?;
    output::line(format_args!("author {} created", Shown(&author.handle)))
}
