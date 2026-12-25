use crate::ModPath;
use crate::shown::ShownPath;

/// One broken rule of the path rules, naming the path it was found in.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PathRefusal {
    #[error("{}: a part is empty", ShownPath(path))]
    EmptyPart { path: String },

    #[error("{}: a part is `.` or `..`", ShownPath(path))]
    DotPart { path: String },

    #[error("{}: outside printable ASCII", ShownPath(path))]
    OutsideAscii { path: String },

    #[error("{}: \"{character}\" is a character Windows reserves", ShownPath(path))]
    ReservedCharacter { path: String, character: char },

    #[error("{}: a part ends with a space or a `.`", ShownPath(path))]
    PartEnd { path: String },

    #[error(
        "{}: \"{}\" is a name Windows reserves",
        ShownPath(path),
        ShownPath(name)
    )]
    ReservedName { path: String, name: String },

    #[error("{}: more than {} parts", ShownPath(path), ModPath::PARTS_MAX)]
    TooManyParts { path: String },

    #[error(
        "{}: a part is longer than {} bytes",
        ShownPath(path),
        ModPath::PART_BYTES_MAX
    )]
    PartTooLong { path: String },

    #[error("{}: longer than {} bytes", ShownPath(path), ModPath::PATH_BYTES_MAX)]
    PathTooLong { path: String },
}

impl PathRefusal {
    /// The path the rule was broken in, as it was written; one past `PATH_BYTES_MAX` bytes is cut there and ends with `...`.
    #[must_use]
    pub fn path(&self) -> &str {
        match self {
            Self::EmptyPart { path }
            | Self::DotPart { path }
            | Self::OutsideAscii { path }
            | Self::ReservedCharacter { path, .. }
            | Self::PartEnd { path }
            | Self::ReservedName { path, .. }
            | Self::TooManyParts { path }
            | Self::PartTooLong { path }
            | Self::PathTooLong { path } => path,
        }
    }

    /// The rule broken, as one word a reason can carry: `empty_part`, `reserved_name` and the like.
    #[must_use]
    pub const fn rule(&self) -> &'static str {
        match self {
            Self::EmptyPart { .. } => "empty_part",
            Self::DotPart { .. } => "dot_part",
            Self::OutsideAscii { .. } => "outside_ascii",
            Self::ReservedCharacter { .. } => "reserved_character",
            Self::PartEnd { .. } => "part_end",
            Self::ReservedName { .. } => "reserved_name",
            Self::TooManyParts { .. } => "too_many_parts",
            Self::PartTooLong { .. } => "part_too_long",
            Self::PathTooLong { .. } => "path_too_long",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_rule_has_its_word() {
        let refusal = PathRefusal::PartEnd {
            path: "a.".to_string(),
        };
        assert_eq!(refusal.rule(), "part_end");
    }

    #[test]
    fn a_refusal_names_the_path_and_the_rule_in_one_clause() {
        let refusal = PathRefusal::ReservedName {
            path: "textures/aux.png".to_string(),
            name: "aux".to_string(),
        };
        assert_eq!(
            refusal.to_string(),
            "textures/aux.png: \"aux\" is a name Windows reserves"
        );
        assert_eq!(refusal.path(), "textures/aux.png");
    }
}
