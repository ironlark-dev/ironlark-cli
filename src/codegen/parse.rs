use toml_edit::DocumentMut;

use crate::error::{Error, Result};

pub fn toml(name: &str, seed: &str) -> Result<DocumentMut> {
    seed.parse::<DocumentMut>().map_err(|error| {
        Error::Internal(anyhow::anyhow!(
            "the {name} this tool carries is not TOML: {error}"
        ))
    })
}
