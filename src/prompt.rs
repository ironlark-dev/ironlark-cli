use std::io::{self, IsTerminal};

use dialoguer::console::{Style, Term, style};
use dialoguer::theme::ColorfulTheme;
use dialoguer::{Confirm, Input, Select};

use crate::error::{Error, Refusal, Result};

pub struct Prompt {
    term: Option<Term>,
}

impl Prompt {
    pub fn new(refused: bool) -> Self {
        let asking = !refused && io::stdin().is_terminal() && io::stderr().is_terminal();
        Self {
            term: asking.then(Term::stderr),
        }
    }

    pub const fn is_asking(&self) -> bool {
        self.term.is_some()
    }

    pub fn heading(&self, text: &str) {
        if let Some(term) = &self.term {
            let _ = term.write_line("");
            let _ = term.write_line(&format!("  {}", style(text).bold()));
            let _ = term.write_line("");
        }
    }

    pub fn note(&self, text: &str) {
        if let Some(term) = &self.term {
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

    fn term(&self) -> Result<&Term> {
        self.term
            .as_ref()
            .ok_or_else(|| Error::Internal(anyhow::anyhow!("asked a question with nobody to ask")))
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

fn from_dialoguer(error: dialoguer::Error) -> Error {
    match error {
        dialoguer::Error::IO(io) if io.kind() == io::ErrorKind::Interrupted => cancelled(),
        dialoguer::Error::IO(io) => {
            Error::Internal(anyhow::Error::new(io).context("ask a question"))
        }
    }
}
