use std::fmt;

use super::{Code, Reason};
use crate::error::Ending;
use crate::output::Shown;

/// An answer of the platform that refused a call, told in its words; its code decides whether a retry may succeed.
#[derive(Debug)]
pub struct PlatformRefusal {
    status: u16,
    code: Option<Code>,
    message: String,
    hint: Option<String>,
    reasons: Vec<Reason>,
}

impl PlatformRefusal {
    pub const fn new(
        status: u16,
        code: Option<Code>,
        message: String,
        hint: Option<String>,
        reasons: Vec<Reason>,
    ) -> Self {
        Self {
            status,
            code,
            message,
            hint,
            reasons,
        }
    }

    /// The platform's own words, as it gave them.
    pub fn message(&self) -> &str {
        &self.message
    }

    pub const fn code(&self) -> Option<&Code> {
        self.code.as_ref()
    }

    /// Tells the person this next step in place of the one the refusal came with.
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// How the act this refusal answered ended: a code says the platform did not act; a 5xx without one says
    /// nothing of what happened.
    pub const fn ending(&self) -> Ending {
        match &self.code {
            Some(code) if code.retry_may_succeed() => Ending::RefusedForNow,
            None if self.status >= 500 => Ending::Unknown,
            None if self.status == 429 => Ending::RefusedForNow,
            Some(_) | None => Ending::Refused,
        }
    }
}

impl fmt::Display for PlatformRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.code.as_ref().and_then(Code::sentence) {
            Some(sentence) => write!(f, "{sentence}\n  {}", Shown(&self.message))?,
            None => write!(f, "{}", Shown(&self.message))?,
        }
        if let Some(hint) = &self.hint {
            write!(f, "\n  {hint}")?;
        }
        for reason in &self.reasons {
            write!(f, "\n  {reason}")?;
        }
        Ok(())
    }
}
