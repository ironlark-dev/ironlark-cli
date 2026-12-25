use std::io::{self, IsTerminal};

use tracing::{Level, Metadata};
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::{
    EnvFilter, Layer as _, fmt, layer::SubscriberExt, util::SubscriberInitExt,
};

use crate::error::{Refusal, Result};

const DEFAULT_FILTER: &str = "warn";

/// At trace level these crates write requests and answers byte for byte, credentials included.
const RAW_AT_TRACE: [&str; 2] = ["ureq", "ureq_proto"];

pub mod target {
    pub const CLI: &str = "ironlark::cli";
}

#[derive(Debug, Clone, Copy, clap::Args)]
pub struct Verbosity {
    /// Say what is being done: once for each step, twice for how it resolved,
    /// three times for every item.
    #[arg(
        short,
        long,
        action = clap::ArgAction::Count,
        global = true,
        conflicts_with = "quiet"
    )]
    verbose: u8,

    /// Report failures and nothing else.
    #[arg(short, long, global = true)]
    quiet: bool,
}

impl Verbosity {
    const fn requested(self) -> Option<&'static str> {
        if self.quiet {
            return Some("error");
        }
        match self.verbose {
            0 => None,
            1 => Some("info"),
            2 => Some("debug"),
            _ => Some("trace"),
        }
    }

    const fn detailed(self) -> bool {
        self.verbose >= 2
    }
}

pub fn init(verbosity: Verbosity, configured: Option<&str>) -> Result<()> {
    let filter = match verbosity.requested() {
        Some(level) => EnvFilter::new(level),
        None => resolve_filter(configured)?,
    };

    let detailed = verbosity.detailed();

    tracing_subscriber::registry()
        .with(filter)
        .with(
            fmt::layer()
                .with_writer(io::stderr)
                .with_ansi(io::stderr().is_terminal())
                .without_time()
                .with_target(detailed)
                .with_file(detailed)
                .with_line_number(detailed)
                .with_filter(filter_fn(carries_no_secret)),
        )
        .try_init()
        .map_err(|error| anyhow::anyhow!("start the diagnostic channel: {error}").into())
}

fn carries_no_secret(metadata: &Metadata<'_>) -> bool {
    *metadata.level() <= Level::INFO
        || !RAW_AT_TRACE.iter().any(|name| {
            metadata
                .target()
                .strip_prefix(name)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
        })
}

fn resolve_filter(configured: Option<&str>) -> Result<EnvFilter> {
    if let Ok(from_env) = std::env::var("RUST_LOG") {
        return EnvFilter::try_new(&from_env).map_err(|error| {
            Refusal::new(format!("not a usable log filter: {error}"))
                .at("RUST_LOG")
                .into()
        });
    }

    configured.map_or_else(
        || Ok(EnvFilter::new(DEFAULT_FILTER)),
        |from_config| {
            EnvFilter::try_new(from_config).map_err(|error| {
                Refusal::new(format!("not a usable log filter: {error}"))
                    .at("`logging.filter` in the configuration")
                    .into()
            })
        },
    )
}
