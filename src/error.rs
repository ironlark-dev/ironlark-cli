use std::fmt;

use crate::platform::PlatformRefusal;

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

    #[error("{0}")]
    Platform(PlatformRefusal),

    /// Not done, for a reason that passes: a retry may succeed.
    #[error("{0}")]
    RetryLater(Refusal),
}

/// How a run that did not succeed ended; its exit code and, for a command that changes something, its last line
/// both come from this alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// Not done, for a reason the person can act on.
    Refused,
    /// Not done, for a reason that passes: a limit, or a service the platform needs that did not answer.
    RefusedForNow,
    /// No answer, or a failure that did not say what happened: the act may or may not have happened.
    Unknown,
    /// The tool itself failed.
    Failed,
}

impl Ending {
    pub const fn exit_code(self) -> u8 {
        match self {
            Self::Refused => 1,
            Self::Failed => 2,
            Self::RefusedForNow | Self::Unknown => 3,
        }
    }
}

impl Error {
    pub const fn ending(&self) -> Ending {
        match self {
            Self::Refused(_) => Ending::Refused,
            Self::RetryLater(_) => Ending::RefusedForNow,
            Self::Platform(refusal) => refusal.ending(),
            Self::Unreachable(_) => Ending::Unknown,
            Self::Internal(_) => Ending::Failed,
        }
    }

    pub const fn exit_code(&self) -> u8 {
        self.ending().exit_code()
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
    let retry = match error.ending() {
        Ending::RefusedForNow | Ending::Unknown => "\n  a retry may succeed",
        Ending::Refused | Ending::Failed => "",
    };
    match error {
        Error::Refused(refusal) | Error::RetryLater(refusal) => {
            eprintln!("error: {refusal}{retry}");
        }
        Error::Internal(cause) | Error::Unreachable(cause) => {
            eprintln!("error: {cause:#}{retry}");
        }
        Error::Platform(refusal) => eprintln!("error: {refusal}{retry}"),
    }
}
