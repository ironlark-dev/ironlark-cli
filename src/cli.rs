use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::commands::cache::CacheRoot;
use crate::commands::{
    account, author, build, check, completion, config, create, fetch, files, manual, offer,
    publish, stop_offering, token, update, upload,
};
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
    /// Your account on the platform: signing in and out, and who the platform sees.
    Account {
        #[command(subcommand)]
        action: AccountCommand,
    },

    /// Your author, the handle your mods are published under.
    Author {
        #[command(subcommand)]
        action: AuthorCommand,
    },

    /// Tokens that act for your author, for scripts and pipelines.
    Token {
        #[command(subcommand)]
        action: TokenCommand,
    },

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

    /// Uploads of your mods' versions to the platform.
    Upload {
        #[command(subcommand)]
        action: UploadCommand,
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
pub enum AccountCommand {
    /// Sign in to the platform with your email and password, asked at the terminal.
    #[command(after_help = account::SIGNIN_HELP)]
    Signin,

    /// End the session at the identity service, then remove it here.
    Signout,

    /// Show your account and its author, or with `IRONLARK_AUTHOR_TOKEN` set, the author and token it acts as.
    #[command(
        after_help = "From a platform that names them, two more lines say how the account's holder is known to be an adult (`age      stated` or `not stated`) and the content kinds the account allows (`allows   adult`, or `allows   no content kind`)."
    )]
    Show,

    /// Record once, on the account, that its holder is an adult, so it may allow adult content.
    #[command(after_help = account::StateAge::help())]
    StateAge(account::StateAge),

    /// Allow a content kind on the account, so a fetch with it takes versions that have the kind.
    #[command(after_help = account::AllowContentKind::help())]
    AllowContentKind(account::AllowContentKind),

    /// Block a content kind on the account, so a fetch with it does not take versions that have the kind.
    #[command(after_help = account::BlockContentKind::help())]
    BlockContentKind(account::BlockContentKind),
}

#[derive(Debug, Subcommand)]
pub enum AuthorCommand {
    /// Claim a handle as your account's author; an account holds one author.
    Create {
        /// Lowercase letters, digits and single `-` between words, 3 to 32 characters.
        #[arg(value_name = "HANDLE")]
        handle: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum TokenCommand {
    /// Make a token that acts for your author; it is printed once, alone on standard output.
    Create {
        /// The token's name among yours: lowercase letters, digits and `-`, at most 40 characters.
        #[arg(long, value_name = "TEXT")]
        label: String,
    },

    /// List your live tokens: label, last four characters, made, ends, last used.
    List,

    /// Delete a token; a call that presents it is refused from then on.
    Delete {
        /// The label the token was made with.
        #[arg(value_name = "LABEL")]
        label: String,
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

    /// Publish the mod in this folder: send its files, wait for the platform's checks, print the verdict.
    #[command(after_help = publish::Publish::help())]
    Publish(publish::Publish),

    /// Fetch published mods into a content folder: each file proven against its hash, the folder never half written.
    #[command(after_help = fetch::Fetch::help())]
    Fetch(fetch::Fetch),

    /// Show the files a publish of the mod in this folder would send, and the hash of their list; nothing is sent.
    #[command(after_help = files::Files::help())]
    Files,

    /// Offer a version again, so a fetch without a number may take it.
    #[command(after_help = offer::Offer::help())]
    Offer(offer::Offer),

    /// Stop offering a version: a fetch without a number no longer takes it; one that names it still does.
    #[command(after_help = stop_offering::StopOffering::help())]
    StopOffering(stop_offering::StopOffering),

    /// The cache of fetched mod files, shared by every content folder.
    Cache {
        #[command(subcommand)]
        action: CacheCommand,
    },
}

#[derive(Debug, Subcommand)]
pub enum CacheCommand {
    /// Print where the cache is, and how many files and bytes it holds.
    #[command(after_help = "Standard output is one line: `<root>: <n> files, <size>`.")]
    Show,

    /// Remove every cached file, once no fetch uses the cache; nothing else removes them.
    #[command(
        after_help = "Standard output is one line: `cleared <root>`. While a fetch uses the cache, standard error says it waits."
    )]
    Clear,
}

#[derive(Debug, Subcommand)]
pub enum UploadCommand {
    /// End an open upload of a version, so it can be published again with other files.
    #[command(after_help = upload::Cancel::help())]
    Cancel(upload::Cancel),
}

impl Command {
    pub fn run(&self, run: &Run) -> Result<()> {
        match self {
            Self::Account { action } => match action {
                AccountCommand::Signin => account::signin(run),
                AccountCommand::Signout => account::signout(run),
                AccountCommand::Show => account::show(run),
                AccountCommand::StateAge(state) => state.run(run),
                AccountCommand::AllowContentKind(allow) => allow.run(run),
                AccountCommand::BlockContentKind(block) => block.run(run),
            },
            Self::Author { action } => match action {
                AuthorCommand::Create { handle } => author::create(run, handle),
            },
            Self::Token { action } => match action {
                TokenCommand::Create { label } => token::create(run, label),
                TokenCommand::List => token::list(run),
                TokenCommand::Delete { label } => token::delete(run, label),
            },
            Self::Config { action } => match action {
                ConfigCommand::Show => config::show(run),
            },
            Self::Mod { action } => match action {
                ModCommand::Create(create) => create.run(run),
                ModCommand::Build(build) => build.run(run),
                ModCommand::Check(check) => check.run(run),
                ModCommand::Publish(publish) => publish.run(run),
                ModCommand::Fetch(fetch) => fetch.run(run),
                ModCommand::Files => files::Files::run(run),
                ModCommand::Offer(offer) => offer.run(run),
                ModCommand::StopOffering(stop) => stop.run(run),
                ModCommand::Cache { action } => match action {
                    CacheCommand::Show => CacheRoot::of_this_user()?.show(),
                    CacheCommand::Clear => CacheRoot::of_this_user()?.clear(),
                },
            },
            Self::Upload { action } => match action {
                UploadCommand::Cancel(cancel) => cancel.run(run),
            },
            Self::Tool { action } => match action {
                ToolCommand::Update => update::run(run),
                ToolCommand::Completion { shell } => completion::print(*shell),
                ToolCommand::Manual { directory } => manual::write(directory),
            },
        }
    }
}
