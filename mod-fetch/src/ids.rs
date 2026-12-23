use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use ironlark_mod_files::NamePart;
use semver::VersionReq;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::FetchError;

const SEPARATOR: char = ':';
const VERSION_MARK: char = '@';

/// A mod's id, `author:name`, each part a name part by the game's rule.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModId {
    author: NamePart,
    name: NamePart,
}

impl ModId {
    /// Where the mod sits under a content folder's `workshop/`: `<author>/<name>`, as the game reads it.
    #[must_use]
    pub fn folder(&self) -> PathBuf {
        PathBuf::from(self.author.as_str()).join(self.name.as_str())
    }
}

impl FromStr for ModId {
    type Err = FetchError;

    /// Reads `author:name`.
    ///
    /// # Errors
    /// `ModIdInvalid` with the whole text, for any other form.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || FetchError::ModIdInvalid {
            text: text.to_string(),
        };
        let (author, name) = text.split_once(SEPARATOR).ok_or_else(invalid)?;
        Ok(Self {
            author: NamePart::parse(author).map_err(|_| invalid())?,
            name: NamePart::parse(name).map_err(|_| invalid())?,
        })
    }
}

impl fmt::Display for ModId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{SEPARATOR}{}", self.author, self.name)
    }
}

impl Serialize for ModId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ModId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// A semantic version, as the platform names a mod's versions.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(semver::Version);

impl Version {
    /// Whether this version meets a need's range, as the game's resolver judges it.
    #[must_use]
    pub fn meets(&self, range: &VersionReq) -> bool {
        range.matches(&self.0)
    }
}

impl FromStr for Version {
    type Err = FetchError;

    /// Reads a semantic version.
    ///
    /// # Errors
    /// `VersionInvalid` with the whole text.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        semver::Version::from_str(text)
            .map(Self)
            .map_err(|_| FetchError::VersionInvalid {
                text: text.to_string(),
            })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl Serialize for Version {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Version {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// A mod a fetch asks for: a version by its number, or with none the one the platform takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    /// The mod.
    pub mod_id: ModId,
    /// The version asked by number, or none for the one the platform takes.
    pub version: Option<Version>,
}

impl Wanted {
    /// Reads `author:name` or `author:name@version`.
    ///
    /// # Errors
    /// `ModIdInvalid` with the id's text for an id of another form, `VersionInvalid` with the version's text.
    pub fn parse(text: &str) -> Result<Self, FetchError> {
        match text.split_once(VERSION_MARK) {
            Some((id, version)) => Ok(Self {
                mod_id: id.parse()?,
                version: Some(version.parse()?),
            }),
            None => Ok(Self {
                mod_id: text.parse()?,
                version: None,
            }),
        }
    }
}

impl fmt::Display for Wanted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.version {
            Some(version) => write!(f, "{}{VERSION_MARK}{version}", self.mod_id),
            None => self.mod_id.fmt(f),
        }
    }
}

/// The version a content folder already holds of a wanted mod, which a plan keeps when no number is asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacedVersion {
    /// The mod.
    pub mod_id: ModId,
    /// The version in the folder.
    pub version: Version,
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::*;

    #[test]
    fn a_mod_lies_under_its_author_and_its_name() -> Result<(), Box<dyn Error>> {
        let mod_id: ModId = "mirren:echo".parse()?;
        assert_eq!(mod_id.folder(), PathBuf::from("mirren").join("echo"));
        Ok(())
    }

    #[test]
    fn a_version_meets_a_range_by_the_rules_of_semantic_versions() -> Result<(), Box<dyn Error>> {
        let range = VersionReq::parse("^0.1")?;
        assert!("0.1.4".parse::<Version>()?.meets(&range));
        assert!(!"0.2.0".parse::<Version>()?.meets(&range));
        assert!(!"0.1.5-beta.1".parse::<Version>()?.meets(&range));
        Ok(())
    }

    #[test]
    fn an_id_and_a_version_are_read_into_structure() -> Result<(), Box<dyn Error>> {
        assert_eq!(
            Wanted::parse("mirren:echo@0.1.6")?.to_string(),
            "mirren:echo@0.1.6"
        );
        let bare = Wanted::parse("mirren:door-lock")?;
        assert_eq!(bare.mod_id.to_string(), "mirren:door-lock");
        assert_eq!(bare.version, None);
        Ok(())
    }

    #[test]
    fn an_id_of_another_form_is_refused_with_the_ids_text() {
        for (text, id) in [
            ("echo", "echo"),
            ("mirren:", "mirren:"),
            (":echo", ":echo"),
            ("Mirren:echo", "Mirren:echo"),
            ("a:b:c", "a:b:c"),
            ("mirren:echo-", "mirren:echo-"),
            ("mirren:a--b@1.0.0", "mirren:a--b"),
        ] {
            assert!(
                matches!(Wanted::parse(text), Err(FetchError::ModIdInvalid { text: refused }) if refused == id),
                "{text}"
            );
        }
    }

    #[test]
    fn a_version_that_does_not_parse_is_refused_with_the_versions_text() {
        for (text, version) in [("mirren:echo@", ""), ("mirren:echo@one", "one")] {
            assert!(
                matches!(Wanted::parse(text), Err(FetchError::VersionInvalid { text: refused }) if refused == version),
                "{text}"
            );
        }
    }

    #[test]
    fn a_range_is_met_by_the_versions_it_names() -> Result<(), Box<dyn Error>> {
        let version: Version = "0.1.4".parse()?;
        assert!(version.meets(&VersionReq::parse("^0.1")?));
        assert!(!version.meets(&VersionReq::parse("^0.2")?));
        Ok(())
    }
}
