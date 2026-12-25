use std::fmt;

use crate::NameRefusal;

/// One part of a mod's id, a handle or a mod's name, by the game's rule; lengths are each caller's own limit.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NamePart(String);

impl NamePart {
    /// # Errors
    /// The first rule of a name part the text breaks.
    pub fn parse(text: &str) -> Result<Self, NameRefusal> {
        let text_of = || text.to_string();
        let mut characters = text.chars();
        let Some(first) = characters.next() else {
            return Err(NameRefusal::Empty { text: text_of() });
        };
        if !text.is_ascii() {
            return Err(NameRefusal::OutsideAscii { text: text_of() });
        }
        if text.bytes().any(|byte| byte.is_ascii_uppercase()) {
            return Err(NameRefusal::Uppercase { text: text_of() });
        }
        if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
            return Err(NameRefusal::Start { text: text_of() });
        }
        if !characters.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
            return Err(NameRefusal::Character { text: text_of() });
        }
        if text.ends_with('-') {
            return Err(NameRefusal::End { text: text_of() });
        }
        if text.contains("--") {
            return Err(NameRefusal::DoubleHyphen { text: text_of() });
        }
        Ok(Self(text.to_string()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for NamePart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_part_follows_the_games_rule() {
        for accepted in ["echo", "e", "2d-physics", "9", "door-lock", "ironlark"] {
            assert_eq!(
                NamePart::parse(accepted).map(|part| part.to_string()),
                Ok(accepted.to_string())
            );
        }
        for (refused, rule) in [
            ("", "empty"),
            ("\u{e9}cho", "outside_ascii"),
            ("Echo", "uppercase"),
            ("-echo", "start"),
            ("echo_server", "character"),
            ("echo:server", "character"),
            ("what-", "end"),
            ("door--lock", "double_hyphen"),
        ] {
            assert_eq!(
                NamePart::parse(refused).map_err(|refusal| refusal.rule()),
                Err(rule),
                "{refused}"
            );
        }
    }
}
