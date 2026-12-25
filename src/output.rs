use std::fmt;
use std::io::{self, Write};

use crate::error::Result;

/// A reader that stopped early, as `| head` does, ends the output quietly.
pub fn bytes(bytes: &[u8]) -> Result<()> {
    let mut stdout = io::stdout().lock();
    match stdout.write_all(bytes).and_then(|()| stdout.flush()) {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => {
            Err(anyhow::Error::new(error).context("write the result").into())
        }
        _ => Ok(()),
    }
}

pub fn line(text: impl std::fmt::Display) -> Result<()> {
    bytes(format!("{text}\n").as_bytes())
}

/// Text that came from a path or from the platform, as the tool prints it: every control character
/// escaped, and cut after `SHOWN_MAX` characters, so no such text writes to a terminal or fills it.
pub struct Shown<'a>(pub &'a str);

impl Shown<'_> {
    pub const SHOWN_MAX: usize = 512;
}

impl fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, character) in self.0.chars().enumerate() {
            if index == Self::SHOWN_MAX {
                return f.write_str("...");
            }
            if character.is_control() {
                write!(f, "{}", character.escape_default())?;
            } else {
                fmt::Write::write_char(f, character)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_control_character_is_escaped_and_a_long_text_is_cut() {
        assert_eq!(
            Shown("ok \u{1b}[2J\nnext").to_string(),
            "ok \\u{1b}[2J\\nnext"
        );
        let long = "a".repeat(Shown::SHOWN_MAX + 10);
        assert_eq!(Shown(&long).to_string().len(), Shown::SHOWN_MAX + 3);
        assert_eq!(Shown("caf\u{e9}").to_string(), "caf\u{e9}");
    }
}
