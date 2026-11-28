//! One-pass `%NAME%` substitution that refuses a missing value and an unused one.

use crate::error::{Error, Result};

const DELIMITER: char = '%';

pub fn fill(text: &str, values: &[(&str, &str)]) -> Result<String> {
    let mut filled = String::with_capacity(text.len());
    let mut used = vec![false; values.len()];
    let mut rest = text;

    while let Some(opening) = rest.find(DELIMITER) {
        filled.push_str(&rest[..opening]);
        let after = &rest[opening + DELIMITER.len_utf8()..];

        // Only `%NAME%` is a placeholder; any other `%` is text.
        let Some(closing) = after
            .find(DELIMITER)
            .filter(|closing| is_name(&after[..*closing]))
        else {
            filled.push(DELIMITER);
            rest = after;
            continue;
        };

        let name = &after[..closing];
        let Some(index) = values.iter().position(|(key, _)| *key == name) else {
            return Err(Error::Internal(anyhow::anyhow!(
                "nothing to put in `{DELIMITER}{name}{DELIMITER}`"
            )));
        };
        used[index] = true;
        filled.push_str(values[index].1);
        rest = &after[closing + DELIMITER.len_utf8()..];
    }
    filled.push_str(rest);

    for (index, used) in used.iter().enumerate() {
        if !used {
            return Err(Error::Internal(anyhow::anyhow!(
                "`{DELIMITER}{}{DELIMITER}` is not in the text it was given for",
                values[index].0
            )));
        }
    }

    Ok(filled)
}

#[cfg(test)]
pub fn surviving_placeholder(text: &str) -> Option<String> {
    let mut rest = text;
    while let Some(opening) = rest.find(DELIMITER) {
        let after = &rest[opening + DELIMITER.len_utf8()..];
        match after
            .find(DELIMITER)
            .filter(|closing| is_name(&after[..*closing]))
        {
            Some(closing) => {
                return Some(format!("{DELIMITER}{}{DELIMITER}", &after[..closing]));
            }
            None => rest = after,
        }
    }
    None
}

fn is_name(text: &str) -> bool {
    !text.is_empty()
        && text.chars().all(|character| {
            character.is_ascii_uppercase() || character.is_ascii_digit() || character == '_'
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_placeholder_takes_its_value() {
        let filled = fill("%A% and %B%, and %A% again", &[("A", "one"), ("B", "two")]);
        assert_eq!(filled.as_deref().ok(), Some("one and two, and one again"));
    }

    #[test]
    fn a_placeholder_with_no_value_is_a_failure() {
        assert!(fill("%A% %MISSPELT%", &[("A", "one")]).is_err());
    }

    #[test]
    fn a_value_the_text_never_asks_for_is_a_failure() {
        assert!(fill("%A%", &[("A", "one"), ("STALE", "two")]).is_err());
    }

    #[test]
    fn a_percent_that_is_not_a_placeholder_is_left_alone() {
        assert_eq!(
            fill("100% of %A%", &[("A", "it")]).as_deref().ok(),
            Some("100% of it")
        );
    }

    #[test]
    fn a_value_is_not_substituted_into() {
        let filled = fill("%A%", &[("A", "%B%")]);
        assert_eq!(filled.as_deref().ok(), Some("%B%"));
    }

    #[test]
    fn a_surviving_placeholder_is_found_by_its_shape() {
        assert_eq!(
            surviving_placeholder("nothing here, then %LEFT_OVER% and more"),
            Some("%LEFT_OVER%".to_string())
        );
    }

    #[test]
    fn a_filled_text_has_no_surviving_placeholder() {
        assert_eq!(surviving_placeholder("100% of it, and 50% again"), None);
    }
}
