use std::fmt;

use crate::PathRefusal;
use crate::windows_names::{RESERVED_CHARACTERS, RESERVED_NAMES};

const SEPARATOR: char = '/';

/// A file's place inside a mod, relative and `/`-separated, that every system writes to one file of its own.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModPath(String);

impl ModPath {
    pub const PARTS_MAX: usize = 32;
    pub const PART_BYTES_MAX: usize = 128;
    pub const PATH_BYTES_MAX: usize = 512;

    /// # Errors
    /// The first path rule the text breaks.
    pub fn parse(text: &str) -> Result<Self, PathRefusal> {
        Self::check(text)?;
        Ok(Self(text.to_string()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn parts(&self) -> impl Iterator<Item = &str> {
        self.0.split(SEPARATOR)
    }

    /// The path's text, given up without a copy.
    #[must_use]
    pub fn into_string(self) -> String {
        self.0
    }

    #[must_use]
    pub fn last_part(&self) -> &str {
        self.0
            .rsplit_once(SEPARATOR)
            .map_or(self.0.as_str(), |(_, last)| last)
    }

    fn check(text: &str) -> Result<(), PathRefusal> {
        let path = || {
            if text.len() <= Self::PATH_BYTES_MAX {
                return text.to_string();
            }
            let mut end = Self::PATH_BYTES_MAX;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            format!("{}...", text.get(..end).unwrap_or(""))
        };
        if !text.bytes().all(|byte| (b' '..=b'~').contains(&byte)) {
            return Err(PathRefusal::OutsideAscii { path: path() });
        }
        if let Some(byte) = text.bytes().find(|byte| RESERVED_CHARACTERS.contains(byte)) {
            return Err(PathRefusal::ReservedCharacter {
                path: path(),
                character: char::from(byte),
            });
        }
        if text.len() > Self::PATH_BYTES_MAX {
            return Err(PathRefusal::PathTooLong { path: path() });
        }
        for (index, part) in text.split(SEPARATOR).enumerate() {
            if index == Self::PARTS_MAX {
                return Err(PathRefusal::TooManyParts { path: path() });
            }
            if part.is_empty() {
                return Err(PathRefusal::EmptyPart { path: path() });
            }
            if part == "." || part == ".." {
                return Err(PathRefusal::DotPart { path: path() });
            }
            if part.len() > Self::PART_BYTES_MAX {
                return Err(PathRefusal::PartTooLong { path: path() });
            }
            if part.ends_with([' ', '.']) {
                return Err(PathRefusal::PartEnd { path: path() });
            }
            let name = part.split_once('.').map_or(part, |(name, _)| name);
            if RESERVED_NAMES
                .iter()
                .any(|reserved| name.eq_ignore_ascii_case(reserved))
            {
                return Err(PathRefusal::ReservedName {
                    path: path(),
                    name: name.to_string(),
                });
            }
        }
        Ok(())
    }
}

impl TryFrom<String> for ModPath {
    type Error = PathRefusal;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::check(&text)?;
        Ok(Self(text))
    }
}

impl fmt::Display for ModPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(feature = "serde")]
mod wire {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::ModPath;

    impl Serialize for ModPath {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.serialize_str(self.as_str())
        }
    }

    impl<'de> Deserialize<'de> for ModPath {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            let text = String::deserialize(deserializer)?;
            Self::try_from(text).map_err(serde::de::Error::custom)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(text: &str) -> PathRefusal {
        match ModPath::parse(text) {
            Ok(path) => panic!("{path} was accepted"),
            Err(refusal) => refusal,
        }
    }

    fn accepted(text: &str) -> ModPath {
        match ModPath::parse(text) {
            Ok(path) => path,
            Err(refusal) => panic!("{refusal}"),
        }
    }

    #[test]
    fn a_relative_printable_path_is_accepted() {
        for text in [
            "mod.toml",
            "models/door.glb",
            "a b/c d.wav",
            ".hidden/file",
            "~tilde",
            "nulled.txt",
            "com10",
        ] {
            assert_eq!(accepted(text).as_str(), text);
        }
    }

    #[test]
    fn parts_are_split_at_the_separator() {
        let path = accepted("models/doors/oak.glb");
        assert_eq!(
            path.parts().collect::<Vec<_>>(),
            ["models", "doors", "oak.glb"]
        );
        assert_eq!(path.last_part(), "oak.glb");
        assert_eq!(accepted("mod.toml").last_part(), "mod.toml");
    }

    #[test]
    fn an_empty_part_is_refused() {
        for text in ["", "a//b", "/a", "a/"] {
            assert!(
                matches!(refusal(text), PathRefusal::EmptyPart { .. }),
                "{text}"
            );
        }
    }

    #[test]
    fn a_dot_part_is_refused() {
        for text in ["a/./b", "../a", "a/.."] {
            assert!(
                matches!(refusal(text), PathRefusal::DotPart { .. }),
                "{text}"
            );
        }
    }

    #[test]
    fn a_path_outside_printable_ascii_is_refused() {
        for text in ["caf\u{e9}.glb", "a\tb", "line\r", "a\u{7f}"] {
            assert!(
                matches!(refusal(text), PathRefusal::OutsideAscii { .. }),
                "{text}"
            );
        }
        assert_eq!(
            refusal("a\nb").to_string(),
            "a\\nb: outside printable ASCII"
        );
    }

    #[test]
    fn a_character_windows_reserves_is_refused() {
        for character in ['<', '>', ':', '"', '\\', '|', '?', '*'] {
            let text = format!("a{character}b");
            assert_eq!(
                refusal(&text),
                PathRefusal::ReservedCharacter {
                    path: text.clone(),
                    character
                }
            );
        }
    }

    #[test]
    fn a_part_ending_with_a_space_or_a_dot_is_refused() {
        for text in ["trailing.", "a /b", "a/b."] {
            assert!(
                matches!(refusal(text), PathRefusal::PartEnd { .. }),
                "{text}"
            );
        }
    }

    #[test]
    fn a_name_windows_reserves_is_refused_whatever_follows_it() {
        for (text, name) in [
            ("nul.txt", "nul"),
            ("aux.tar.gz", "aux"),
            ("textures/Con", "Con"),
            ("COM9.glb", "COM9"),
            ("lpt1/a", "lpt1"),
        ] {
            assert_eq!(
                refusal(text),
                PathRefusal::ReservedName {
                    path: text.to_string(),
                    name: name.to_string()
                }
            );
        }
    }

    #[test]
    fn the_sizes_are_bounded() {
        let part = "a".repeat(ModPath::PART_BYTES_MAX);
        accepted(&part);
        assert!(matches!(
            refusal(&format!("{part}a")),
            PathRefusal::PartTooLong { .. }
        ));

        let deepest = vec!["a"; ModPath::PARTS_MAX].join("/");
        accepted(&deepest);
        assert!(matches!(
            refusal(&format!("{deepest}/a")),
            PathRefusal::TooManyParts { .. }
        ));

        let longest = format!("{part}/{part}/{part}/{}", "a".repeat(125));
        assert_eq!(longest.len(), ModPath::PATH_BYTES_MAX);
        accepted(&longest);
        assert!(matches!(
            refusal(&format!("{longest}a")),
            PathRefusal::PathTooLong { .. }
        ));
    }

    #[test]
    fn an_owned_text_is_checked_as_a_borrowed_one() {
        assert_eq!(
            ModPath::try_from("mod.toml".to_string()),
            ModPath::parse("mod.toml")
        );
        assert_eq!(
            ModPath::try_from("nul.txt".to_string()),
            ModPath::parse("nul.txt")
        );
    }

    #[cfg(feature = "serde")]
    #[test]
    fn on_the_wire_a_path_is_checked_as_it_is_read() {
        assert_eq!(
            serde_json::from_str::<ModPath>(r#""models/door.glb""#)
                .map_err(|error| error.to_string()),
            Ok(accepted("models/door.glb"))
        );
        assert!(serde_json::from_str::<ModPath>(r#""models/aux.glb""#).is_err());
    }

    #[test]
    fn every_name_microsoft_reserves_is_refused_and_the_rest_are_names() {
        for name in [
            "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
            "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
        ] {
            for written in [
                name.to_string(),
                name.to_ascii_lowercase(),
                format!("{name}.txt"),
                format!("a/{name}.tar.gz"),
            ] {
                assert!(
                    matches!(refusal(&written), PathRefusal::ReservedName { .. }),
                    "{written}"
                );
            }
        }
        for superscript in [
            "COM\u{b9}",
            "COM\u{b2}",
            "COM\u{b3}",
            "LPT\u{b9}",
            "LPT\u{b2}",
            "LPT\u{b3}",
        ] {
            assert!(
                matches!(refusal(superscript), PathRefusal::OutsideAscii { .. }),
                "{superscript}"
            );
        }
        for name in ["COM0", "LPT0", "COM10", "CONSOLE", "NULL.txt", "AUXILIARY"] {
            accepted(name);
        }
    }

    #[test]
    fn a_control_byte_after_a_reserved_character_is_refused_as_outside_ascii_and_shown_escaped() {
        let refused = refusal("a<\u{1b}[2J");
        assert!(
            matches!(refused, PathRefusal::OutsideAscii { .. }),
            "{refused:?}"
        );
        assert!(!refused.to_string().contains('\u{1b}'), "{refused}");
    }

    #[test]
    fn an_overlong_path_is_kept_and_shown_to_its_bound() {
        let long = "a".repeat(1024 * 1024);
        let refused = refusal(&long);
        assert_eq!(refused.path().len(), ModPath::PATH_BYTES_MAX + 3);
        assert!(refused.to_string().len() < ModPath::PATH_BYTES_MAX + 64);
        assert!(refused.to_string().contains("..."));
    }
}
