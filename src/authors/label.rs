use std::fmt;

use super::Malformed;

const LONGEST: usize = 40;

/// The name a person gives a token: lowercase letters, digits and `-`, at most 40 characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    text: String,
}

impl Label {
    pub fn parse(text: &str) -> Result<Self, Malformed> {
        let malformed = |reason| Malformed::Label {
            text: text.to_string(),
            reason,
        };
        if text.is_empty() {
            return Err(malformed("a label cannot be empty".to_string()));
        }
        if text.len() > LONGEST {
            return Err(malformed(format!(
                "a label is at most {LONGEST} characters"
            )));
        }
        let allowed = |character: char| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        };
        if !text.chars().all(allowed) {
            return Err(malformed(
                "a label is lowercase letters, digits and `-`".to_string(),
            ));
        }
        Ok(Self {
            text: text.to_string(),
        })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl fmt::Display for Label {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowercase_letters_digits_and_hyphens_up_to_40_are_a_label() {
        let longest = "a".repeat(40);
        for accepted in ["ci", "a", "9", "-", "build-2", "-ci-", longest.as_str()] {
            assert!(Label::parse(accepted).is_ok(), "{accepted} was refused");
        }
    }

    #[test]
    fn any_other_label_is_refused() {
        let too_long = "a".repeat(41);
        for malformed in [
            "",
            too_long.as_str(),
            "CI",
            "c_i",
            "c i",
            "c.i",
            "ci/2",
            "сі",
        ] {
            assert!(
                matches!(Label::parse(malformed), Err(Malformed::Label { .. })),
                "{malformed:?} was accepted"
            );
        }
    }
}
