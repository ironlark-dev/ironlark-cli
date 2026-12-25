use std::path::{Path, PathBuf};

use anyhow::Context as _;
use clap::Command;
use clap_mangen::Man;
use roff::{Roff, roman};

use crate::error::Result;
use crate::{files, help, output};

pub const SETUP_HELP: &str = "The Linux packages and Nix install the pages already. For another copy, on Linux and macOS, `man` reads ~/.local/share/man when ~/.local/bin is on your PATH:\n  ironlark-cli self manual ~/.local/share/man/man1\n  man ironlark-cli";

pub fn write(directory: &Path) -> Result<()> {
    for (name, page) in pages()? {
        let destination = directory.join(name);
        files::write_file(&destination, &page)?;
        output::line(destination.display())?;
    }
    Ok(())
}

/// One page per command, named as `man` looks them up: `ironlark-cli-mod-build.1`.
fn pages() -> Result<Vec<(PathBuf, Vec<u8>)>> {
    let mut root = help::command().disable_help_subcommand(true);
    root.build();
    let mut pages = Vec::new();
    collect(root, &mut pages)?;
    Ok(pages)
}

fn collect(command: Command, pages: &mut Vec<(PathBuf, Vec<u8>)>) -> Result<()> {
    for sub in command.get_subcommands().filter(|sub| !sub.is_hide_set()) {
        collect(sub.clone(), pages)?;
    }
    let page = render(&command).context("render a manual page")?;
    pages.push((PathBuf::from(Man::new(command).get_filename()), page));
    Ok(())
}

/// The generator's own page, with the closing help under NOTES instead of its EXTRA.
fn render(command: &Command) -> std::io::Result<Vec<u8>> {
    let man = Man::new(command.clone())
        .source(concat!(
            env!("CARGO_PKG_NAME"),
            " ",
            env!("CARGO_PKG_VERSION")
        ))
        .manual("Ironlark");
    let mut page = Vec::new();
    man.render_title(&mut page)?;
    man.render_name_section(&mut page)?;
    man.render_synopsis_section(&mut page)?;
    man.render_description_section(&mut page)?;
    man.render_options_section(&mut page)?;
    if command.has_subcommands() {
        man.render_subcommands_section(&mut page)?;
    }
    if let Some(notes) = command.get_after_help() {
        let mut roff = Roff::default();
        roff.control("SH", ["NOTES"]);
        for line in notes.to_string().lines() {
            roff.text([roman(line)]);
        }
        roff.to_writer(&mut page)?;
    }
    if command.get_version().is_some() {
        man.render_version_section(&mut page)?;
    }
    Ok(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_a_page() {
        let names: Vec<String> = pages()
            .unwrap_or_default()
            .into_iter()
            .map(|(name, _)| name.display().to_string())
            .collect();
        for expected in [
            "ironlark-cli.1",
            "ironlark-cli-mod-create.1",
            "ironlark-cli-mod-build.1",
            "ironlark-cli-mod-check.1",
            "ironlark-cli-self-update.1",
            "ironlark-cli-self-completion.1",
            "ironlark-cli-self-manual.1",
            "ironlark-cli-config-show.1",
            "ironlark-cli-account-signin.1",
            "ironlark-cli-account-signout.1",
            "ironlark-cli-account-state-age.1",
            "ironlark-cli-account-allow-content-kind.1",
            "ironlark-cli-account-block-content-kind.1",
            "ironlark-cli-account-show.1",
            "ironlark-cli-author-create.1",
            "ironlark-cli-token-create.1",
            "ironlark-cli-token-list.1",
            "ironlark-cli-token-delete.1",
            "ironlark-cli-mod-publish.1",
            "ironlark-cli-upload-cancel.1",
            "ironlark-cli-mod-fetch.1",
            "ironlark-cli-mod-offer.1",
            "ironlark-cli-mod-stop-offering.1",
            "ironlark-cli-mod-cache-show.1",
            "ironlark-cli-mod-cache-clear.1",
        ] {
            assert!(
                names.iter().any(|name| name == expected),
                "{expected} in {names:?}"
            );
        }
    }
}
