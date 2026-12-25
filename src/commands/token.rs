use super::caller::Caller;
use crate::authors::{Label, Token};
use crate::error::{Refusal, Result};
use crate::output::{self, Shown};
use crate::platform::{ListedToken, Platform};
use crate::run::Run;

const HEADINGS: [&str; 5] = ["LABEL", "LAST FOUR", "MADE", "ENDS", "LAST USED"];

/// The token alone goes to standard output, so a script can capture it.
pub fn create(run: &Run, label: &str) -> Result<()> {
    let label = parse(label)?;
    let address = run.platform_address()?;
    let session = Caller::session(&address)?;
    let made = Platform::new(&address).create_token(&session, &label)?;
    let token = Token::parse(&made.token)
        .map_err(|error| anyhow::anyhow!("the platform made a token that is not one: {error}"))?;
    output::line(token.as_str())?;
    eprintln!(
        "token {} ends {}; it is shown once, so keep it now",
        Shown(&made.label),
        Shown(&made.ends_at)
    );
    Ok(())
}

pub fn list(run: &Run) -> Result<()> {
    let address = run.platform_address()?;
    let session = Caller::session(&address)?;
    let tokens = Platform::new(&address).tokens(&session)?;
    output::bytes(table(&tokens).as_bytes())?;
    if tokens.is_empty() {
        eprintln!("no live tokens");
    }
    Ok(())
}

pub fn delete(run: &Run, label: &str) -> Result<()> {
    let label = parse(label)?;
    let address = run.platform_address()?;
    let session = Caller::session(&address)?;
    Platform::new(&address).delete_token(&session, &label)?;
    output::line(format_args!("token {label} deleted"))
}

fn parse(label: &str) -> Result<Label> {
    Label::parse(label).map_err(|error| {
        Refusal::new(error.to_string())
            .at("the command line")
            .into()
    })
}

fn table(tokens: &[ListedToken]) -> String {
    let rows: Vec<[String; 5]> = tokens
        .iter()
        .map(|token| {
            [
                Shown(&token.label).to_string(),
                Shown(&token.last_four).to_string(),
                Shown(&token.created_at).to_string(),
                Shown(&token.ends_at).to_string(),
                Shown(token.last_used_on.as_deref().unwrap_or("never")).to_string(),
            ]
        })
        .collect();
    let headings = HEADINGS.map(str::to_string);
    let mut widths = HEADINGS.map(str::len);
    for row in &rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.len());
        }
    }
    let mut text = String::new();
    for row in std::iter::once(&headings).chain(&rows) {
        for (column, (cell, width)) in row.iter().zip(widths).enumerate() {
            text.push_str(cell);
            if column + 1 < row.len() {
                text.extend(std::iter::repeat_n(' ', width - cell.len() + 2));
            }
        }
        text.push('\n');
    }
    text
}
