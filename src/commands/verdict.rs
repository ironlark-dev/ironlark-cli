use std::fmt;

use crate::error::{Ending, Error, Refusal, Result};
use crate::output;

/// A command that changes something, by the words of the one line that ends every run on standard output: the done
/// line, the line for an act refused, `retry <subject>` when the platform said not now, or `unfinished <subject>`.
/// The line and the exit code both follow the run's one `Ending`.
pub struct Act<'a> {
    /// What the act is on, as `unfinished` names it.
    pub subject: &'a str,
    /// The line when the act did not happen.
    pub refused: &'a str,
    /// How the person finds out whether the act happened when the tool cannot know.
    pub find_out: &'a str,
}

impl Act<'_> {
    /// The exit codes of an act on `subject`, each with its line on standard output.
    pub fn outcomes(subject: &str, done: &str, refused: &str) -> String {
        format!(
            "Every run ends with one line on standard output.

Exit codes, each with its line on standard output:
  0  {done}
  1  {refused}: refused; change what standard error names before running it again
  2  unfinished {subject}: the tool failed
  3  retry {subject}: the platform said not now (a limit, or a service it needs that did not answer) and nothing happened; run the same command again later, when standard error says if the platform said when
  3  unfinished {subject}: no answer came, or the platform failed without saying what happened; it may or may not have happened, so find out as standard error says before running it again"
        )
    }

    /// Prints the one line for `outcome`, the done line when it carries one, and gives the error on.
    pub fn close(&self, outcome: Result<String>) -> Result<()> {
        let error = match outcome {
            Ok(done) => return output::line(done),
            Err(error) => error,
        };
        match error.ending() {
            Ending::Refused => output::line(self.refused)?,
            Ending::RefusedForNow => output::line(format_args!("retry {}", self.subject))?,
            Ending::Unknown | Ending::Failed => {
                output::line(format_args!("unfinished {}", self.subject))?;
            }
        }
        Err(self.told(error))
    }

    fn told(&self, error: Error) -> Error {
        if error.ending() != Ending::Unknown {
            return error;
        }
        Error::RetryLater(Refusal::new(format!(
            "{}\n  it may or may not have happened; {}",
            Cause(&error),
            self.find_out
        )))
    }
}

/// An error's own words, without the line `report` adds.
struct Cause<'a>(&'a Error);

impl fmt::Display for Cause<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Error::Internal(cause) | Error::Unreachable(cause) => write!(formatter, "{cause:#}"),
            other => write!(formatter, "{other}"),
        }
    }
}
