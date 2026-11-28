use clap::CommandFactory;
use clap_complete::env::Shells;
use clap_complete::{CompleteEnv, Shell};

use crate::cli::Cli;
use crate::error::Result;
use crate::output;

const VARIABLE: &str = "COMPLETE";
const BIN: &str = env!("CARGO_PKG_NAME");

/// Answers the shell's request for candidates, when this run is one, and exits.
pub fn answer_if_asked() {
    CompleteEnv::with_factory(Cli::command)
        .var(VARIABLE)
        .completer(BIN)
        .complete();
}

pub fn print(shell: Shell) -> Result<()> {
    output::bytes(&registration(shell)?)
}

fn registration(shell: Shell) -> Result<Vec<u8>> {
    let name = shell.to_string();
    let shells = Shells::builtins();
    let completer = shells
        .completer(&name)
        .ok_or_else(|| anyhow::anyhow!("no completion for {name}"))?;
    let mut script = Vec::new();
    completer
        .write_registration(VARIABLE, BIN, BIN, BIN, &mut script)
        .map_err(anyhow::Error::new)?;
    Ok(script)
}

#[cfg(test)]
mod tests {
    use clap::ValueEnum;

    use super::*;

    fn candidates(line: &str) -> Vec<String> {
        let args: Vec<std::ffi::OsString> = std::iter::once(BIN)
            .chain(line.split(' '))
            .map(Into::into)
            .collect();
        let index = args.len() - 1;
        clap_complete::engine::complete(&mut Cli::command(), args, index, None)
            .map(|found| {
                found
                    .into_iter()
                    .map(|candidate| candidate.get_value().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn commands_complete_at_every_depth() {
        assert!(candidates("mo").contains(&"mod".to_string()));
        for command in ["create", "build", "check"] {
            assert!(
                candidates("mod ").contains(&command.to_string()),
                "{command}"
            );
        }
    }

    #[test]
    fn values_complete() {
        assert_eq!(
            candidates("mod create --realms "),
            ["server", "client", "server,client"]
        );
        for shell in Shell::value_variants() {
            assert!(
                candidates("self completion ").contains(&shell.to_string()),
                "{shell}"
            );
        }
    }

    #[test]
    fn every_shell_has_a_registration() {
        for shell in Shell::value_variants() {
            let script = registration(*shell).unwrap_or_default();
            assert!(String::from_utf8_lossy(&script).contains(BIN), "{shell}");
        }
    }
}
