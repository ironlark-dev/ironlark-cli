use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

/// The exit code is a contract: 1 the caller can fix it, 2 the tool broke, 3 retry later.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Refused(Refusal),

    #[error(transparent)]
    Internal(#[from] anyhow::Error),

    #[error("{0:#}")]
    Unreachable(anyhow::Error),
}

impl Error {
    pub const fn exit_code(&self) -> u8 {
        match self {
            Self::Refused(_) => 1,
            Self::Internal(_) => 2,
            Self::Unreachable(_) => 3,
        }
    }
}

impl From<Refusal> for Error {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

#[derive(Debug)]
pub struct Refusal {
    what: String,
    at: Option<String>,
}

impl Refusal {
    pub fn new(what: impl Into<String>) -> Self {
        Self {
            what: what.into(),
            at: None,
        }
    }

    pub fn at(mut self, place: impl fmt::Display) -> Self {
        self.at = Some(place.to_string());
        self
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.what)?;
        if let Some(at) = &self.at {
            write!(f, "\n  at {at}")?;
        }
        Ok(())
    }
}

pub fn report(error: &Error) {
    match error {
        Error::Refused(refusal) => eprintln!("error: {refusal}"),
        Error::Internal(cause) => eprintln!("error: {cause:#}"),
        Error::Unreachable(cause) => eprintln!("error: {cause:#}\n  a retry may succeed"),
    }
}
