use std::fmt;
use std::path::PathBuf;

use super::{ModError, Name};

const SEPARATOR: char = ':';

/// `<author>:<name>`; it comes from the install directory, never from the manifest.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModId {
    author: Name,
    name: Name,
}

impl ModId {
    pub const fn new(author: Name, name: Name) -> Self {
        Self { author, name }
    }

    pub fn split(text: &str) -> Result<(Option<Name>, Name), ModError> {
        let mut parts = text.split(SEPARATOR);
        let (Some(first), second, None) = (parts.next(), parts.next(), parts.next()) else {
            return Err(ModError::MalformedId {
                text: text.to_string(),
            });
        };

        second.map_or_else(
            || Ok((None, Name::parse(first)?)),
            |name| Ok((Some(Name::parse(first)?), Name::parse(name)?)),
        )
    }

    pub const fn name(&self) -> &Name {
        &self.name
    }

    pub fn directory(&self) -> PathBuf {
        PathBuf::from(self.author.as_str()).join(self.name.as_str())
    }
}

impl fmt::Display for ModId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{SEPARATOR}{}", self.author, self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(text: &str) -> Name {
        match Name::parse(text) {
            Ok(name) => name,
            Err(error) => panic!("the fixture '{text}' is not a name: {error}"),
        }
    }

    #[test]
    fn a_written_author_comes_back_as_written() {
        assert_eq!(
            ModId::split("someone:echo"),
            Ok((Some(name("someone")), name("echo")))
        );
    }

    #[test]
    fn an_author_nobody_wrote_comes_back_absent() {
        assert_eq!(ModId::split("echo"), Ok((None, name("echo"))));
    }

    #[test]
    fn more_than_two_levels_is_refused() {
        assert!(matches!(
            ModId::split("username:pack:echo"),
            Err(ModError::MalformedId { .. })
        ));
    }

    #[test]
    fn a_half_outside_the_grammar_is_refused() {
        for malformed in ["username:", ":echo", "Username:echo", "username:Echo"] {
            assert!(ModId::split(malformed).is_err(), "{malformed} was accepted");
        }
    }

    #[test]
    fn the_directory_is_the_id() {
        let mod_id = ModId::new(name("username"), name("echo"));
        assert_eq!(mod_id.directory(), PathBuf::from("username").join("echo"));
        assert_eq!(mod_id.to_string(), "username:echo");
    }
}
