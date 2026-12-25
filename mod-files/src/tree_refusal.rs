use crate::shown::ShownPath;

/// One broken rule of the tree a set of paths forms, naming the path it was found at.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TreeRefusal {
    #[error(
        "{}: equals {} when letter case is ignored",
        ShownPath(path),
        ShownPath(other)
    )]
    EqualsPath { path: String, other: String },

    #[error(
        "{}: equals the folder {} when letter case is ignored",
        ShownPath(path),
        ShownPath(folder)
    )]
    EqualsFolder { path: String, folder: String },
}

impl TreeRefusal {
    /// The path the rule was broken at.
    #[must_use]
    pub fn path(&self) -> &str {
        match self {
            Self::EqualsPath { path, .. } | Self::EqualsFolder { path, .. } => path,
        }
    }

    /// The rule broken, as one word a reason can carry.
    #[must_use]
    pub const fn rule(&self) -> &'static str {
        match self {
            Self::EqualsPath { .. } => "equals_path",
            Self::EqualsFolder { .. } => "equals_folder",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tree_refusal_names_the_path_and_its_rule() {
        let refusal = TreeRefusal::EqualsFolder {
            path: "a".to_string(),
            folder: "A/".to_string(),
        };
        assert_eq!(refusal.path(), "a");
        assert_eq!(refusal.rule(), "equals_folder");
        assert_eq!(
            refusal.to_string(),
            "a: equals the folder A/ when letter case is ignored"
        );
    }
}
