use crate::{PathRefusal, TreeRefusal};

/// Why bytes or files do not form a file list.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ListRefusal {
    #[error("file list layout {0} is not known here")]
    UnknownLayout(u64),

    #[error("line {line}: {what}")]
    Malformed { line: usize, what: &'static str },

    #[error(transparent)]
    Path(PathRefusal),

    #[error(transparent)]
    Tree(TreeRefusal),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_refusal_says_what_it_is() {
        assert_eq!(
            ListRefusal::UnknownLayout(2).to_string(),
            "file list layout 2 is not known here"
        );
        assert_eq!(
            ListRefusal::Malformed {
                line: 3,
                what: "the size has a leading zero"
            }
            .to_string(),
            "line 3: the size has a leading zero"
        );
    }
}
