use std::env;

use anyhow::anyhow;

use crate::authors::Token;
use crate::error::{Refusal, Result};
use crate::mods::Name;
use crate::platform::{Address, Credential, Platform, Session, TOKEN_VARIABLE};
use crate::signin::SigninFile;

const NO_AUTHOR: &str =
    "this account has no author; create one with `ironlark-cli author create <handle>`";

/// Who a call about mods presents: the token in `IRONLARK_AUTHOR_TOKEN` when it is set, else this platform's session.
pub enum Caller {
    Token(Token),
    Session(Session),
}

impl Caller {
    /// The token `IRONLARK_AUTHOR_TOKEN` holds, when it is set.
    pub fn token() -> Result<Option<Token>> {
        let Some(value) = env::var_os(TOKEN_VARIABLE) else {
            return Ok(None);
        };
        let Some(text) = value.to_str() else {
            return Err(Refusal::new("not valid UTF-8").at(TOKEN_VARIABLE).into());
        };
        Token::parse(text)
            .map(Some)
            .map_err(|error| Refusal::new(error.to_string()).at(TOKEN_VARIABLE).into())
    }

    /// The session kept for `address`; authors and tokens are managed only through one, never through a token.
    pub fn session(address: &Address) -> Result<Session> {
        Self::kept_session(address, || {
            format!(
                "{TOKEN_VARIABLE} acts for an author but cannot manage authors or tokens; sign in to {address} with `ironlark-cli account signin`"
            )
        })
    }

    /// The session kept for `address`, for `command`, which a token may not run; refused when there is none.
    pub fn session_for(address: &Address, command: &str) -> Result<Session> {
        Self::kept_session(address, || {
            format!(
                "`{command}` needs a signed-in account; a token may only publish and fetch; sign in with `ironlark-cli account signin`"
            )
        })
    }

    /// The session kept for `address`; refused with `token_refusal` when only a token is set.
    fn kept_session(address: &Address, token_refusal: impl FnOnce() -> String) -> Result<Session> {
        if let Some(session) = SigninFile::open()?.into_session(address) {
            return Ok(session);
        }
        let refusal = if env::var_os(TOKEN_VARIABLE).is_some() {
            token_refusal()
        } else {
            format!("not signed in to {address}; sign in with `ironlark-cli account signin`")
        };
        Err(Refusal::new(refusal).into())
    }

    pub fn resolve(address: &Address) -> Result<Self> {
        if let Some(token) = Self::token()? {
            return Ok(Self::Token(token));
        }
        Self::session(address).map(Self::Session)
    }

    pub const fn credential(&self) -> Credential<'_> {
        match self {
            Self::Token(token) => Credential::Token(token),
            Self::Session(session) => Credential::Session(session),
        }
    }

    /// The author this caller acts for, as `GET /v1/account` names it.
    pub fn author(&self, platform: &Platform<'_>) -> Result<Name> {
        let handle = match self {
            Self::Token(token) => platform.account_of_token(token)?.author.handle,
            Self::Session(session) => {
                platform
                    .account_of_session(session)?
                    .author
                    .ok_or_else(|| Refusal::new(NO_AUTHOR))?
                    .handle
            }
        };
        Name::parse(&handle).map_err(|error| {
            anyhow!("the platform names the author {handle:?}, which is not a name: {error}").into()
        })
    }
}
