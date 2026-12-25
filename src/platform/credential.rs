use std::fmt;

use serde::{Deserialize, Serialize};

use crate::authors::Token;

pub const TOKEN_VARIABLE: &str = "IRONLARK_AUTHOR_TOKEN";

/// What the identity service hands back for a signin; its text never reaches a message or a log.
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub struct Session {
    text: String,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Session(hidden)")
    }
}

/// The value a call presents as `Authorization: Bearer <value>`.
#[derive(Debug, Clone, Copy)]
pub enum Credential<'a> {
    Session(&'a Session),
    Token(&'a Token),
}

impl Credential<'_> {
    pub fn bearer(self) -> String {
        let value = match self {
            Self::Session(session) => session.text.as_str(),
            Self::Token(token) => token.as_str(),
        };
        format!("Bearer {value}")
    }

    /// The next step for the person once the platform no longer accepts this credential.
    pub fn when_refused(self) -> String {
        match self {
            Self::Session(_) => "sign in again with `ironlark-cli account signin`".to_string(),
            Self::Token(_) => format!("the token in {TOKEN_VARIABLE} is not accepted"),
        }
    }
}
