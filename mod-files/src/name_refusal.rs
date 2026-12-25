use crate::shown::ShownPath;

/// One broken rule of a name part, naming the text it was found in.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NameRefusal {
    #[error("{}: a name cannot be empty", ShownPath(text))]
    Empty { text: String },

    #[error("{}: a name must be ASCII", ShownPath(text))]
    OutsideAscii { text: String },

    #[error("{}: a name must be lowercase", ShownPath(text))]
    Uppercase { text: String },

    #[error("{}: a name must start with a letter or a digit", ShownPath(text))]
    Start { text: String },

    #[error("{}: a name may hold only letters, digits and '-'", ShownPath(text))]
    Character { text: String },

    #[error("{}: a name cannot end with '-'", ShownPath(text))]
    End { text: String },

    #[error("{}: a name cannot hold '--'", ShownPath(text))]
    DoubleHyphen { text: String },
}

impl NameRefusal {
    /// The text the rule was broken in, as it was written.
    #[must_use]
    pub fn text(&self) -> &str {
        match self {
            Self::Empty { text }
            | Self::OutsideAscii { text }
            | Self::Uppercase { text }
            | Self::Start { text }
            | Self::Character { text }
            | Self::End { text }
            | Self::DoubleHyphen { text } => text,
        }
    }

    /// The rule broken, as one word a reason can carry.
    #[must_use]
    pub const fn rule(&self) -> &'static str {
        match self {
            Self::Empty { .. } => "empty",
            Self::OutsideAscii { .. } => "outside_ascii",
            Self::Uppercase { .. } => "uppercase",
            Self::Start { .. } => "start",
            Self::Character { .. } => "character",
            Self::End { .. } => "end",
            Self::DoubleHyphen { .. } => "double_hyphen",
        }
    }
}
