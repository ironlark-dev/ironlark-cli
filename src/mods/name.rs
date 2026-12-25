use std::fmt;
use std::str::FromStr;

use ironlark_mod_files::{NamePart, NameRefusal};

use super::ModError;

/// A mod's name or an author's handle, by the game's name-part rule; uppercase is refused, not folded, so two
/// directories never become one id.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name(NamePart);

impl Name {
    pub fn parse(text: &str) -> Result<Self, ModError> {
        NamePart::parse(text).map(Self).map_err(|refusal| {
            let reason = match refusal {
                NameRefusal::Empty { .. } => "a name cannot be empty",
                NameRefusal::OutsideAscii { .. } => "a name is ASCII",
                NameRefusal::Uppercase { .. } => "a name is lowercase",
                NameRefusal::Start { .. } => "a name starts with a letter or a digit",
                NameRefusal::Character { .. } => {
                    "a name is letters, digits and `-` after the first"
                }
                NameRefusal::End { .. } => "a name cannot end with `-`",
                NameRefusal::DoubleHyphen { .. } => "a name cannot hold `--`",
            };
            ModError::MalformedName {
                text: text.to_string(),
                reason,
            }
        })
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for Name {
    type Err = ModError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_may_start_with_a_letter_or_a_digit_and_carry_hyphens() {
        for accepted in ["echo", "e", "2d-physics", "9", "a-b-c", "door-lock"] {
            assert!(Name::parse(accepted).is_ok(), "{accepted} was refused");
        }
    }

    #[test]
    fn a_name_outside_the_grammar_is_refused() {
        for malformed in [
            "",
            "Echo",        // folding it would merge two directories
            "echo_server", // `_` is not in the grammar
            "-echo",       // does not start with a letter or a digit
            "echo:server", // the identifier separator
            "echo/server", // the path separator
            "what-",
            "door--lock",
            "echo server",
            "эхо",
        ] {
            assert!(
                matches!(Name::parse(malformed), Err(ModError::MalformedName { .. })),
                "{malformed:?} was accepted"
            );
        }
    }
}
