use clap::{Command, CommandFactory};

use crate::cli::Cli;

pub const GUIDE: &str = "https://docs.ironlark.net/start/cli/";
pub const REFERENCE: &str = "https://docs.ironlark.net/reference/cli/";

/// The command tree with every page's way onward: the guide on the first, the reference section on each.
pub fn command() -> Command {
    let root = Cli::command();
    let name = root.get_name().to_string();
    let root = with_reference(root, &[]);
    root.after_help(format!(
        "Get started:  {GUIDE}\n\
         Reference:    {REFERENCE}\n\
         Completion:   {name} self completion --help\n\
         Manual:       {name} self manual --help"
    ))
}

fn with_reference(mut command: Command, path: &[&str]) -> Command {
    let names: Vec<String> = command
        .get_subcommands()
        .map(|sub| sub.get_name().to_string())
        .collect();
    for sub in &names {
        let mut deeper = path.to_vec();
        deeper.push(sub);
        command = command.mut_subcommand(sub, |sub| with_reference(sub, &deeper));
    }
    if path.is_empty() {
        return command;
    }
    let link = if names.is_empty() {
        format!("Reference: {REFERENCE}#{}", path.join("-"))
    } else {
        format!("Reference: {REFERENCE}")
    };
    let footer = match command.get_after_help() {
        Some(own) => format!("{own}\n\n{link}"),
        None => link,
    };
    command.after_help(footer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaves(command: &Command, path: &mut Vec<String>, found: &mut Vec<(String, String)>) {
        let mut subs = command.get_subcommands().peekable();
        if subs.peek().is_none() {
            let footer = command.get_after_help().map(ToString::to_string);
            found.push((path.join("-"), footer.unwrap_or_default()));
        }
        for sub in subs {
            path.push(sub.get_name().to_string());
            leaves(sub, path, found);
            path.pop();
        }
    }

    #[test]
    fn every_command_points_at_its_reference_section() {
        let mut found = Vec::new();
        leaves(&command(), &mut Vec::new(), &mut found);
        assert!(found.len() >= 6);
        for (anchor, footer) in found {
            assert!(
                footer.ends_with(&format!("Reference: {REFERENCE}#{anchor}")),
                "{anchor}: {footer}"
            );
        }
    }

    #[test]
    fn the_first_page_names_the_guide() {
        let footer = command().get_after_help().map(ToString::to_string);
        assert!(footer.unwrap_or_default().contains(GUIDE));
    }
}
