mod authors;
mod cli;
mod codegen;
mod commands;
mod config;
mod error;
mod files;
mod help;
mod http;
mod identity;
mod language;
mod logger;
mod mods;
mod output;
mod platform;
mod prompt;
mod protocol;
mod run;
mod signin;
mod sizes;
mod update;

use std::process::ExitCode;

use clap::FromArgMatches;

use crate::cli::{Cli, Command};
use crate::run::Run;

fn main() -> ExitCode {
    commands::completion::answer_if_asked();

    let cli = match help::command()
        .try_get_matches()
        .and_then(|matches| Cli::from_arg_matches(&matches))
    {
        Ok(cli) => cli,
        Err(complaint) => return usage(&complaint),
    };

    let run = match Run::resolve(&cli) {
        Ok(run) => run,
        Err(failure) => return fail(&failure),
    };
    let notice = match cli.command {
        Command::Tool { .. } => None,
        _ => update::Notice::start(run.config().update.check),
    };
    let outcome = cli.command.run(&run);
    if let Some(notice) = notice {
        notice.show();
    }
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => fail(&failure),
    }
}

fn fail(failure: &error::Error) -> ExitCode {
    error::report(failure);
    ExitCode::from(failure.exit_code())
}

/// A rejected argument exits 1 like any refusal, not clap's 2; help and version succeed.
fn usage(complaint: &clap::Error) -> ExitCode {
    let _ = complaint.print();

    if complaint.use_stderr() {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
