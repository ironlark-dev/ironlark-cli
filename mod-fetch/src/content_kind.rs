use std::fmt;

use serde::{Deserialize, Serialize};

/// A type of content that a mod version contains, for example `adult`. The platform keeps the list of types. Thus a
/// word that is not known here is also a type.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ContentKind {
    word: String,
}

impl ContentKind {
    /// The type that has the word `word`.
    #[must_use]
    pub fn new(word: impl Into<String>) -> Self {
        Self { word: word.into() }
    }

    /// The word of the type.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.word
    }
}

impl fmt::Display for ContentKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.word)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_is_its_word_on_the_wire() -> Result<(), serde_json::Error> {
        let kind: ContentKind = serde_json::from_str("\"violence\"")?;
        assert_eq!(
            kind,
            ContentKind {
                word: "violence".to_owned()
            }
        );
        assert_eq!(serde_json::to_string(&kind)?, "\"violence\"");
        Ok(())
    }
}
