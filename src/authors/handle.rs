use std::fmt;
use std::ops::RangeInclusive;

use super::Malformed;
use crate::mods::Name;

const LENGTH: RangeInclusive<usize> = 3..=32;

/// A mod name's rule, which is the game's rule for a name part, held to 3 to 32 characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handle {
    name: Name,
}

impl Handle {
    pub fn parse(text: &str) -> Result<Self, Malformed> {
        let malformed = |reason| Malformed::Handle {
            text: text.to_string(),
            reason,
        };
        let name = Name::parse(text).map_err(|error| malformed(error.short()))?;
        if !LENGTH.contains(&text.len()) {
            return Err(malformed(format!(
                "a handle is {} to {} characters",
                LENGTH.start(),
                LENGTH.end()
            )));
        }
        Ok(Self { name })
    }

    pub fn as_str(&self) -> &str {
        self.name.as_str()
    }
}

impl fmt::Display for Handle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_of_3_to_32_characters_is_a_handle() {
        let longest = "a".repeat(32);
        for accepted in ["username", "abc", "2d-art", "door-lock", longest.as_str()] {
            assert!(Handle::parse(accepted).is_ok(), "{accepted} was refused");
        }
    }

    #[test]
    fn a_handle_outside_the_rule_or_the_length_is_refused() {
        let too_long = "a".repeat(33);
        for malformed in [
            "",
            "ab",
            too_long.as_str(),
            "Username",
            "user_name",
            "-username",
            "username-",
            "user--name",
            "user:name",
            "user name",
            "имя",
        ] {
            assert!(
                matches!(Handle::parse(malformed), Err(Malformed::Handle { .. })),
                "{malformed:?} was accepted"
            );
        }
    }
}
