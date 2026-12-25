use std::fmt;

use semver::Version;

use super::{ModError, ModId};

const SEPARATOR: char = '@';

/// One version of one mod, written `<author>:<name>@<version>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModVersion {
    mod_id: ModId,
    version: Version,
}

impl ModVersion {
    pub const fn new(mod_id: ModId, version: Version) -> Self {
        Self { mod_id, version }
    }

    pub fn parse(text: &str) -> Result<Self, ModError> {
        let malformed = || ModError::MalformedVersion {
            text: text.to_string(),
        };
        let (id, version) = text.split_once(SEPARATOR).ok_or_else(malformed)?;
        let (Some(author), name) = ModId::split(id)? else {
            return Err(malformed());
        };
        let version = Version::parse(version).map_err(|_| malformed())?;
        if !version.build.is_empty() {
            return Err(malformed());
        }
        Ok(Self::new(ModId::new(author, name), version))
    }

    pub const fn mod_id(&self) -> &ModId {
        &self.mod_id
    }

    pub const fn version(&self) -> &Version {
        &self.version
    }
}

impl std::str::FromStr for ModVersion {
    type Err = ModError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

impl fmt::Display for ModVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{SEPARATOR}{}", self.mod_id, self.version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_read_and_written_the_same() {
        let parsed = ModVersion::parse("username:echo@0.1.2-beta.1");
        assert_eq!(
            parsed.map(|version| version.to_string()),
            Ok("username:echo@0.1.2-beta.1".to_string())
        );
    }

    #[test]
    fn anything_but_author_name_and_version_is_refused() {
        for malformed in [
            "username:echo",
            "echo@0.1.0",
            "username:echo@",
            "username:echo@one",
            "username:echo@0.1.0+build",
            "username:Echo@0.1.0",
        ] {
            assert!(ModVersion::parse(malformed).is_err(), "{malformed}");
        }
    }
}
