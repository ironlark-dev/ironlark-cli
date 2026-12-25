use std::io::{self, IsTerminal};

use dialoguer::console::{Style, Term, style};
use dialoguer::theme::{ColorfulTheme, Theme as _};
use dialoguer::{Confirm, Input, Select};

use crate::error::{Error, Refusal, Result};

mod hidden;

/// Whether the person lets the tool ask questions: `--no-input` refuses them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Questions {
    Allowed,
    Refused,
}

/// Where a question goes, or why none can be asked here.
enum Asking {
    At(Term),
    Refused,
    NoTerminal,
}

pub struct Prompt {
    asking: Asking,
}

impl Prompt {
    pub fn new(questions: Questions) -> Self {
        let asking = match questions {
            Questions::Refused => Asking::Refused,
            Questions::Allowed if io::stdin().is_terminal() && io::stderr().is_terminal() => {
                Asking::At(Term::stderr())
            }
            Questions::Allowed => Asking::NoTerminal,
        };
        Self { asking }
    }

    pub const fn is_asking(&self) -> bool {
        matches!(self.asking, Asking::At(_))
    }

    /// Why no question can be asked here, in the person's words; none when one can.
    pub const fn why_not(&self) -> Option<&'static str> {
        match self.asking {
            Asking::At(_) => None,
            Asking::Refused => Some("`--no-input` was given"),
            Asking::NoTerminal => Some("there is no terminal to answer at"),
        }
    }

    pub fn heading(&self, text: &str) {
        if let Asking::At(term) = &self.asking {
            let _ = term.write_line("");
            let _ = term.write_line(&format!("  {}", style(text).bold()));
            let _ = term.write_line("");
        }
    }

    pub fn note(&self, text: &str) {
        if let Asking::At(term) = &self.asking {
            let line = if text.is_empty() {
                String::new()
            } else {
                format!("  {}", style(text).dim())
            };
            let _ = term.write_line(&line);
        }
    }

    pub fn text<V>(&self, question: &str, default: Option<&str>, rule: V) -> Result<String>
    where
        V: Fn(&str) -> std::result::Result<(), String>,
    {
        let term = self.term()?;
        let theme = theme();
        let mut input = Input::<String>::with_theme(&theme)
            .with_prompt(question)
            .validate_with(|typed: &String| rule(typed));
        if let Some(default) = default {
            input = input.default(default.to_string());
        }
        input.interact_text_on(term).map_err(from_dialoguer)
    }

    pub fn choose(&self, question: &str, options: &[String], default: usize) -> Result<usize> {
        let term = self.term()?;
        let theme = theme();
        Select::with_theme(&theme)
            .with_prompt(question)
            .items(options)
            .default(default)
            .interact_on_opt(term)
            .map_err(from_dialoguer)?
            .ok_or_else(cancelled)
    }

    pub fn confirm(&self, question: &str, default: bool) -> Result<bool> {
        let term = self.term()?;
        let theme = theme();
        Confirm::with_theme(&theme)
            .with_prompt(question)
            .default(default)
            .interact_on_opt(term)
            .map_err(from_dialoguer)?
            .ok_or_else(cancelled)
    }

    /// Nothing typed is shown; an empty answer asks again.
    pub fn secret(&self, question: &str) -> Result<String> {
        let term = self.term()?;
        let theme = theme();
        let mut asking = String::new();
        let mut answered = String::new();
        theme
            .format_input_prompt(&mut asking, question, None)
            .and_then(|()| theme.format_input_prompt_selection(&mut answered, question, "hidden"))
            .map_err(|_| Error::Internal(anyhow::anyhow!("draw the question {question:?}")))?;
        loop {
            term.write_str(&asking).map_err(from_terminal)?;
            let typed = hidden::read_line(term).map_err(from_terminal)?;
            term.clear_last_lines(1).map_err(from_terminal)?;
            if !typed.is_empty() {
                term.write_line(&answered).map_err(from_terminal)?;
                return Ok(typed);
            }
        }
    }

    fn term(&self) -> Result<&Term> {
        match &self.asking {
            Asking::At(term) => Ok(term),
            Asking::Refused | Asking::NoTerminal => Err(Error::Internal(anyhow::anyhow!(
                "asked a question with nobody to ask"
            ))),
        }
    }
}

fn theme() -> ColorfulTheme {
    ColorfulTheme {
        prompt_prefix: style("?".to_string()).for_stderr().cyan(),
        success_prefix: style("·".to_string()).for_stderr().dim(),
        prompt_style: Style::new().for_stderr(),
        values_style: Style::new().for_stderr().cyan(),
        ..ColorfulTheme::default()
    }
}

fn cancelled() -> Error {
    Refusal::new("cancelled").into()
}

fn from_terminal(error: io::Error) -> Error {
    from_dialoguer(dialoguer::Error::IO(error))
}

fn from_dialoguer(error: dialoguer::Error) -> Error {
    match error {
        dialoguer::Error::IO(io) if io.kind() == io::ErrorKind::Interrupted => cancelled(),
        dialoguer::Error::IO(io) => {
            Error::Internal(anyhow::Error::new(io).context("ask a question"))
        }
    }
}
