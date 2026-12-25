use std::fmt;

use super::{Handle, Malformed};

const PREFIX: &str = "ilk_author_";
const SECRET_DIGITS: usize = 64;

/// `ilk_author_<handle>_<secret>`; its text never reaches a message or a log.
pub struct Token {
    text: String,
}

impl Token {
    pub fn parse(text: &str) -> Result<Self, Malformed> {
        let malformed = |reason| Malformed::Token { reason };
        let Some(rest) = text.strip_prefix(PREFIX) else {
            return Err(malformed(format!("it does not start with `{PREFIX}`")));
        };
        let Some((handle, secret)) = rest.rsplit_once('_') else {
            return Err(malformed(
                "it has no `_` between the handle and the secret".to_string(),
            ));
        };
        if Handle::parse(handle).is_err() {
            return Err(malformed("it does not name a usable handle".to_string()));
        }
        if !is_lowercase_hex(secret, SECRET_DIGITS) {
            return Err(malformed(format!(
                "its secret is not {SECRET_DIGITS} lowercase hex digits"
            )));
        }
        Ok(Self {
            text: text.to_string(),
        })
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(hidden)")
    }
}

fn is_lowercase_hex(text: &str, digits: usize) -> bool {
    text.len() == digits
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(handle: &str, secret: &str) -> String {
        format!("{PREFIX}{handle}_{secret}")
    }

    #[test]
    fn the_prefix_a_handle_and_a_secret_are_a_token() {
        let secret = "f9".repeat(32);
        for handle in ["username", "door-lock", "2d-art"] {
            let text = token(handle, &secret);
            match Token::parse(&text) {
                Ok(parsed) => assert_eq!(parsed.as_str(), text),
                Err(error) => panic!("{handle}: refused: {error}"),
            }
        }
    }

    #[test]
    fn any_other_text_is_refused() {
        let secret = "f9".repeat(32);
        for malformed in [
            String::new(),
            format!("ilk_srv_username_{secret}"),
            format!("{PREFIX}username{secret}"),
            format!("{PREFIX}_{secret}"),
            token("ab", &secret),
            token("User", &secret),
            token("user_name", &secret),
            token("username", &secret[1..]),
            token("username", &format!("{secret}0")),
            token("username", &secret.to_uppercase()),
            token("username", &secret.replace('f', "g")),
        ] {
            assert!(
                matches!(Token::parse(&malformed), Err(Malformed::Token { .. })),
                "{malformed:?} was accepted"
            );
        }
    }

    #[test]
    fn debug_output_hides_the_text() {
        let text = token("username", &"f9".repeat(32));
        let Ok(parsed) = Token::parse(&text) else {
            panic!("refused");
        };
        assert!(!format!("{parsed:?}").contains("f9"));
    }
}
