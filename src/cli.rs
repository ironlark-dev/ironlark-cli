use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::commands::{build, check, completion, config, create, manual, update};
use crate::error::Result;
use crate::logger::Verbosity;
use crate::run::Run;

#[derive(Debug, Parser)]
#[command(version, about = "The Ironlark command-line tool", long_about = None)]
pub struct Cli {
    /// Read this configuration file instead of the default one.
    #[arg(long, value_name = "PATH", global = true)]
    pub config: Option<PathBuf>,

    /// Never ask for a value that was not given; refuse instead.
    #[arg(long, global = true)]
    pub no_input: bool,

    #[command(flatten)]
    pub verbosity: Verbosity,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// The tool's own configuration.
    Config {
        #[command(subcommand)]
        action: ConfigCommand,
    },

    /// Mods.
    Mod {
        #[command(subcommand)]
        action: ModCommand,
    },

    /// This tool itself.
    #[command(name = "self")]
    Tool {
        #[command(subcommand)]
        action: ToolCommand,
    },
}

#[derive(Debug, Subcommand)]
pub enum ToolCommand {
    /// Replace this copy with the newest release, once its BLAKE3 checksum matches.
    #[command(after_help = update::PLACE_HELP)]
    Update,

    /// Print the script a shell runs to complete commands, options and values.
    #[command(after_help = completion::setup_help())]
    Completion {
        #[arg(value_name = "SHELL")]
        shell: clap_complete::Shell,
    },

    /// Write a manual page for every command into a directory, for `man`.
    #[command(after_help = manual::SETUP_HELP)]
    Manual {
        /// The directory to write the pages into; created when missing.
        #[arg(value_name = "DIR", value_hint = clap::ValueHint::DirPath)]
        directory: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
pub enum ConfigCommand {
    /// Print the configuration as it was resolved, and the file it came from.
    Show,
}

#[derive(Debug, Subcommand)]
pub enum ModCommand {
    Create(create::Create),

    /// Build the mod's components and its protocol, and place them where the game looks.
    Build(build::Build),

    /// Check the mod's protocol, formatting and lints without building it.
    Check(check::Check),
}

impl Command {
    pub fn run(&self, run: &Run) -> Result<()> {
        match self {
            Self::Config { action } => match action {
                ConfigCommand::Show => config::show(run),
            },
            Self::Mod { action } => match action {
                ModCommand::Create(create) => create.run(run),
                ModCommand::Build(build) => build.run(run),
                ModCommand::Check(check) => check.run(run),
            },
            Self::Tool { action } => match action {
                ToolCommand::Update => update::run(run),
                ToolCommand::Completion { shell } => completion::print(*shell),
                ToolCommand::Manual { directory } => manual::write(directory),
            },
        }
    }
}
