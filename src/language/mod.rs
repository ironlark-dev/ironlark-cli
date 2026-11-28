use std::path::PathBuf;

use crate::error::{Refusal, Result};
use crate::mods::ModRoot;

mod rust;

/// What a mod's code is written in, read from the files beside its `mod.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Rust,
}

impl Language {
    pub fn of(root: &ModRoot) -> Result<Self> {
        if root.dir.join(rust::MARKER).is_file() {
            return Ok(Self::Rust);
        }
        Err(Refusal::new(format!(
            "no code this tool can build: a Rust mod has a {} beside its mod.toml",
            rust::MARKER
        ))
        .at(root.dir.display())
        .into())
    }

    pub fn ready(self, root: &ModRoot) -> Result<()> {
        match self {
            Self::Rust => rust::ready(root),
        }
    }

    pub fn build(self, root: &ModRoot) -> Result<PathBuf> {
        match self {
            Self::Rust => rust::build(root),
        }
    }

    pub fn check(self, root: &ModRoot) -> Result<()> {
        match self {
            Self::Rust => rust::check(root),
        }
    }
}
