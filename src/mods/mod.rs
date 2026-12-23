mod folder;
mod id;
mod name;
mod realm;
mod root;
mod version;

pub use folder::ModFolder;
pub use id::ModId;
pub use name::Name;
pub use realm::{Realm, Realms};
pub use root::ModRoot;
pub use version::ModVersion;

pub const INITIAL_VERSION: &str = "0.1.0";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ModError {
    #[error("'{text}' is not a usable name: {reason}")]
    MalformedName { text: String, reason: &'static str },

    #[error("'{text}' is not a mod id: write `<author>:<name>`, or `<name>` on its own")]
    MalformedId { text: String },

    #[error("'{text}' is not a mod version: write `<author>:<name>@<version>`")]
    MalformedVersion { text: String },

    #[error(
        "no `mod.toml` here or in any directory above {}: run this inside a mod, name one with `--path`, or create one with `ironlark-cli mod create`",
        from.display()
    )]
    NoManifest { from: std::path::PathBuf },

    #[error("a mod sits at `<author>/<name>/`, and {} does not", dir.display())]
    Unplaced { dir: std::path::PathBuf },

    #[error("no author: write `<author>:<name>`, or set `author` in the configuration")]
    MissingAuthor,

    #[error("'{text}' is not a set of realms: write `server`, `client` or `server,client`")]
    UnknownRealms { text: String },
}

impl ModError {
    pub fn short(&self) -> String {
        match self {
            Self::MalformedName { reason, .. } => (*reason).to_string(),
            other => other.to_string(),
        }
    }
}
