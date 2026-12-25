use super::ContentKindList;
use crate::commands::caller::Caller;
use crate::error::Result;
use crate::output::{self, Shown};
use crate::platform::{AgeAndContentKinds, Platform, SessionAccount, TokenAccount};
use crate::run::Run;

const NO_AUTHOR: &str = "none yet; claim one with `ironlark-cli author create <handle>`";

pub fn show(run: &Run) -> Result<()> {
    let address = run.platform_address()?;
    let platform = Platform::new(&address);
    if let Some(token) = Caller::token()? {
        return show_token(&platform.account_of_token(&token)?);
    }
    let session = Caller::session(&address)?;
    show_account(&platform.account_of_session(&session)?)
}

fn show_token(answer: &TokenAccount) -> Result<()> {
    output::line(format_args!(
        "author   {}\ntoken    {}, ends {}{}",
        Shown(&answer.author.handle),
        Shown(&answer.token.label),
        Shown(&answer.token.ends_at),
        AgeLines(answer.age_and_content_kinds.as_ref())
    ))
}

fn show_account(answer: &SessionAccount) -> Result<()> {
    let author = answer
        .author
        .as_ref()
        .map_or(NO_AUTHOR, |author| author.handle.as_str());
    output::line(format_args!(
        "account  {} <{}>\nauthor   {}{}",
        Shown(&answer.account.name),
        Shown(&answer.account.email),
        Shown(author),
        AgeLines(answer.age_and_content_kinds.as_ref())
    ))
}

/// The age basis and the allowed content kinds, each on its own line, when the platform names them.
struct AgeLines<'a>(Option<&'a AgeAndContentKinds>);

impl std::fmt::Display for AgeLines<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Some(named) = self.0 else {
            return Ok(());
        };
        write!(
            f,
            "\nage      {}\nallows   {}",
            named.age_basis,
            ContentKindList {
                kinds: &named.allowed_content_kinds
            }
        )
    }
}
