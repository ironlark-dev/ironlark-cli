use std::fmt;
use std::str::FromStr;

use super::ModError;

/// Uppercase is refused, not folded, so two directories never become one id.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name(String);

impl Name {
    pub fn parse(text: &str) -> Result<Self, ModError> {
        let refuse = |reason| ModError::MalformedName {
            text: text.to_string(),
            reason,
        };

        let mut characters = text.chars();
        let Some(first) = characters.next() else {
            return Err(refuse("a name cannot be empty"));
        };
        if !text.is_ascii() {
            return Err(refuse("a name is ASCII"));
        }
        if text.chars().any(|character| character.is_ascii_uppercase()) {
            return Err(refuse("a name is lowercase"));
        }
        if !first.is_ascii_alphanumeric() {
            return Err(refuse("a name starts with a letter or a digit"));
        }
        if !characters.all(|character| character.is_ascii_alphanumeric() || character == '-') {
            return Err(refuse("a name is letters, digits and `-` after the first"));
        }
        if text.ends_with('-') {
            return Err(refuse("a name cannot end with `-`"));
        }
        if text.contains("--") {
            return Err(refuse("a name cannot hold `--`"));
        }

        Ok(Self(text.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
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
